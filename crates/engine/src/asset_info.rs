//! `asset.info`: what a project file is and holds, for the Inspector and for agents. Reads only;
//! each kind of file says what matters about it (an image its size, a scene its objects, a graph
//! its nodes and problems, a text file its first lines).

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Text shown from a text file at most.
pub const TEXT_PREVIEW_BYTES: usize = 4096;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "asset.info",
        label: "File Info",
        menu: "",
        shortcut: "",
        params: "{path}: a file or folder, relative to the project folder or absolute; returns {path, kind, bytes, rows: [[label, value]], problems, text?}",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: always,
        run: asset_info,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    path: PathBuf,
}

fn asset_info(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: Params = parse(params)?;
    let path = session.allowed(&session.script_dir().join(&p.path), Access::Read)?;
    Ok(describe(session, &path).to_json(&path))
}

/// What is known about one file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// What kind of file it is, e.g. "Image".
    pub kind: &'static str,
    pub bytes: u64,
    /// Label and value pairs, in the order to show them.
    pub rows: Vec<(String, String)>,
    /// What is wrong with the file, if anything.
    pub problems: Vec<String>,
    /// The start of a text file.
    pub text: Option<String>,
}

impl Info {
    fn row(&mut self, label: &str, value: impl ToString) {
        self.rows.push((label.to_owned(), value.to_string()));
    }

    fn to_json(&self, path: &Path) -> Value {
        json!({ "path": path, "kind": self.kind, "bytes": self.bytes, "rows": self.rows, "problems": self.problems, "text": self.text })
    }
}

/// File extensions shown as text.
const TEXT_EXTENSIONS: &[&str] = &["txt", "md", "rs", "toml", "json", "wgsl", "wat", "ron", "yaml", "yml", "csv", "gitignore"];

/// Reads `path` (already allowed) and says what it is.
pub fn describe(session: &Session, path: &Path) -> Info {
    let mut info = Info::default();
    let Ok(meta) = std::fs::metadata(path) else {
        info.kind = "Missing";
        info.problems.push(format!("{} does not exist", path.display()));
        return info;
    };
    info.bytes = meta.len();
    if meta.is_dir() {
        return folder(path);
    }
    let extension = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut result = match extension.as_str() {
        e if bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&e) => image(path),
        e if bayleaf_render::assets::MODEL_EXTENSIONS.contains(&e) => model(path),
        e if bayleaf_render::assets::font::FONT_EXTENSIONS.contains(&e) => font(session, path),
        "bscene" => scene(path),
        bayleaf_render::assets::picture::EXTENSION => picture(path),
        "bprefab" => prefab(session, path),
        "bmaterial" | "bscript" | "banim" | "bbehaviour" => graph(path, &extension),
        "wasm" => script(path),
        "bproject" => project(path),
        "binput" => input_map(session, path),
        "bui" => interface(session, path),
        "bstyle" => interface_style(path),
        "bshape" => data_shape(path),
        "bdata" => data_file(session, path),
        "benum" => enum_list(path),
        bayleaf_scene::tiles::EXTENSION => tile_set(session, path),
        e if TEXT_EXTENSIONS.contains(&e) || name.starts_with('.') => text(path, "Text"),
        _ => Info { kind: "File", ..Info::default() },
    };
    result.bytes = info.bytes;
    result
}

fn folder(path: &Path) -> Info {
    let mut info = Info { kind: "Folder", ..Info::default() };
    if path.join("Cargo.toml").is_file() {
        info = text(&path.join("Cargo.toml"), "Script Source");
        info.row("Build", "Right-click the folder in the Project panel and pick Build Script");
        return info;
    }
    match std::fs::read_dir(path) {
        Ok(entries) => {
            let (mut files, mut folders) = (0, 0);
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) { folders += 1 } else { files += 1 }
            }
            info.row("Files", files);
            info.row("Folders", folders);
        }
        Err(e) => info.problems.push(format!("cannot read the folder: {e}")),
    }
    info
}

/// A font: its names, weight and style, glyphs, what its maker allows, and its atlas when baked.
fn font(session: &Session, path: &Path) -> Info {
    use bayleaf_render::assets::font;
    let mut info = Info { kind: "Font", ..Info::default() };
    let bytes = match font::read_font(path) {
        Ok(bytes) => bytes,
        Err(why) => {
            info.problems.push(why);
            return info;
        }
    };
    let described = match font::font_info(&bytes) {
        Ok(described) => described,
        Err(why) => {
            info.problems.push(why);
            return info;
        }
    };
    info.row("Family", &described.family);
    info.row("Style", &described.style);
    info.row("Weight", described.weight);
    info.row("Italic", if described.italic { "Yes" } else { "No" });
    info.row("Glyphs", described.glyphs);
    let allowed = match described.embedding {
        font::Embedding::Installable => "Yes, installable",
        font::Embedding::Editable => "Yes, editable",
        font::Embedding::PreviewAndPrint => "No: only for showing and printing documents",
        font::Embedding::Restricted => "No: restricted by its maker",
        font::Embedding::BitmapOnly => "No: only its bitmaps may be carried",
    };
    info.row("Games May Carry It", allowed);
    if !described.embedding.allows_games() {
        info.problems.push("its maker does not let a game carry it (its embedding permissions); ask the maker, or pick another font".to_owned());
    }
    // The atlas, when it is baked and up to date.
    let settings = bayleaf_render::assets::import::ImportSettings::read_for(path).ok().flatten().and_then(|s| s.font).unwrap_or_default();
    let key = font::atlas_key(&bytes, &settings);
    let cache = crate::font_cmds::cache_folder(session);
    let kept = font::atlas_paths(path, &session.script_dir(), Some(&cache))
        .into_iter()
        .filter_map(|(json, _)| std::fs::read_to_string(json).ok())
        .filter_map(|text| font::AtlasFile::from_text(&text).ok())
        .find(|file| file.key == key);
    match kept {
        Some(file) => {
            let kind = match file.kind {
                bayleaf_render::assets::import::AtlasKind::Distance => "distance field",
                bayleaf_render::assets::import::AtlasKind::Coverage => "coverage",
            };
            info.row("Atlas", format!("{} Ă— {} pixels, {kind}, {} glyphs at {} pixels per em", file.width, file.height, file.glyphs.len(), file.em));
        }
        None => info.row("Atlas", "Baked when text first draws with it"),
    }
    info
}

fn image(path: &Path) -> Info {
    let mut info = Info { kind: "Image", ..Info::default() };
    match bayleaf_render::assets::load_image(path) {
        Ok(image) => {
            info.row("Size", format!("{} × {} pixels", image.width, image.height));
            let opaque = image.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
            info.row("Transparency", if opaque { "None" } else { "Yes" });
            let asked = bayleaf_render::assets::import::ImportSettings::read_for(path).ok().flatten().and_then(|s| s.image).unwrap_or_default();
            if image.data {
                info.row("Pixels", "Plain numbers, read as stored");
            }
            match (&image.blocks, asked.compression) {
                (Some(blocks), _) => {
                    let name = if blocks.compression == bayleaf_render::assets::import::Compression::Bc3 { "BC3" } else { "BC1" };
                    info.row("Compression", format!("{name}, where the graphics device reads it"));
                }
                (None, bayleaf_render::assets::import::Compression::None) => {}
                (None, _) if image.light.is_some() => {
                    info.problems.push("kept uncompressed: compression would clip its light brighter than 1".to_owned());
                }
                (None, _) => info.problems.push("kept uncompressed: block compression needs sides that are multiples of 4".to_owned()),
            }
            if image.light.is_some() {
                info.row("Range", "Light brighter than 1 is kept, in half-precision floats; previews show it clipped at white");
            }
        }
        Err(e) => info.problems.push(e),
    }
    info
}

fn model(path: &Path) -> Info {
    let mut info = Info { kind: "Model", ..Info::default() };
    match bayleaf_render::assets::load_model(path) {
        Ok(mesh) => {
            info.row("Vertices", mesh.positions.len());
            info.row("Triangles", mesh.indices.len() / 3);
            let size: Vec<String> = (0..3).map(|i| format!("{:.2}", mesh.max[i] - mesh.min[i])).collect();
            info.row("Size", format!("{} m", size.join(" × ")));
            info.row("Texture coordinates", if mesh.uvs.is_empty() { "No" } else { "Yes" });
            if mesh.parts.len() > 1 {
                info.row("Parts", format!("{}, each with its own material", mesh.parts.len()));
            }
            if let Some(m) = &mesh.material {
                let image = m.image.as_ref().map_or_else(|| "no image".to_owned(), |i| format!("a {} × {} image", i.width, i.height));
                let normal = if m.normal.is_some() { ", a normal map" } else { "" };
                info.row("Material", format!("its own colour, {image}{normal}, metallic {:.2}, roughness {:.2}", m.metallic, m.roughness));
            }
            if let Some(skeleton) = &mesh.skeleton {
                let animations: Vec<String> = skeleton.animations.iter().map(|a| format!("{} ({:.2} s)", a.name, a.duration)).collect();
                if !animations.is_empty() {
                    info.row("Animations", animations.join(", "));
                }
            }
            if !mesh.morphs.is_empty() {
                let morphs: Vec<&str> = mesh.morphs.iter().map(|m| m.name.as_str()).collect();
                info.row("Morph targets", morphs.join(", "));
            }
            info.problems.extend(mesh.warnings.iter().cloned());
        }
        Err(e) => info.problems.push(e),
    }
    info
}

fn scene(path: &Path) -> Info {
    let mut info = Info { kind: "Scene", ..Info::default() };
    match bayleaf_scene::Scene::load(path) {
        Ok(scene) => {
            info.row("Objects", scene.object_count());
            let roots: Vec<&str> = scene.children(None).iter().filter_map(|id| scene.name(*id)).take(8).collect();
            info.row("Top level", roots.join(", "));
        }
        Err(e) => info.problems.push(e.to_string()),
    }
    info
}

fn prefab(session: &Session, path: &Path) -> Info {
    let mut info = Info { kind: "Prefab", ..Info::default() };
    match crate::prefab_cmds::read_prefab(session, &path.to_string_lossy()) {
        Ok(objects) => {
            let root = objects.first().and_then(|o| o.components.get("name")).and_then(Value::as_str).unwrap_or("Object");
            info.row("Root", root);
            info.row("Objects", objects.len());
        }
        Err(e) => info.problems.push(e.to_string()),
    }
    info
}

fn graph(path: &Path, extension: &str) -> Info {
    let kind = match extension {
        "bmaterial" => "Material",
        "banim" => "Animation States",
        "bbehaviour" => "Behaviour Tree",
        _ => "Visual Script",
    };
    let mut info = Info { kind, ..Info::default() };
    // A material variant: its base and the values it sets.
    if extension == "bmaterial"
        && let Some(variant) = crate::material_props::read_variant_file(path)
    {
        info.kind = "Material Variant";
        match variant {
            Ok(variant) => {
                info.row("Base", &variant.base);
                info.row("Values", variant.values.len());
            }
            Err(e) => info.problems.push(e),
        }
        return info;
    }
    let Some(catalog) = crate::catalog_for_path(path) else { return info };
    let loaded = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| bayleaf_graph::Graph::from_json(&t, catalog).map_err(|e| e.to_string()));
    match loaded {
        Ok(graph) => {
            info.row("Nodes", graph.nodes.len());
            info.row("Links", graph.links.len());
            info.problems = crate::problems(&graph).into_iter().map(|p| p.message).collect();
            if extension == "bscript" {
                properties(&mut info, path);
            }
        }
        Err(e) => info.problems.push(e),
    }
    info
}

fn script(path: &Path) -> Info {
    let mut info = Info { kind: "Script", ..Info::default() };
    properties(&mut info, path);
    info
}

/// The properties a script declares, from running its describe step.
fn properties(info: &mut Info, path: &Path) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let declared = bayleaf_script::module_bytes(path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| bayleaf_script::ScriptHost::new().describe(&name, &bytes).map_err(|e| e.to_string()));
    match declared {
        Ok(list) if list.is_empty() => info.row("Properties", "None"),
        Ok(list) => info.row(
            "Properties",
            list.iter()
                .map(|p| format!("{} ({}) = {}", p.name, p.ty.code(), serde_json::to_string(&p.default).unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        Err(e) => info.problems.push(e),
    }
}

fn project(path: &Path) -> Info {
    let mut info = text(path, "Project");
    if let Ok(file) = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) {
        info.rows.push(("Name".to_owned(), file["name"].as_str().unwrap_or_default().to_owned()));
        info.rows.push(("Main scene".to_owned(), file["mainScene"].as_str().unwrap_or_default().to_owned()));
        info.text = None;
    }
    info
}

/// An Input Map: its maps, the one play starts with, and how many actions; or what is wrong.
fn input_map(session: &Session, path: &Path) -> Info {
    let mut info = Info { kind: "Input Map", ..Info::default() };
    match crate::input_cmds::read_asset(session, path).and_then(|asset| asset.maps().map(|maps| (asset, maps))) {
        Ok((asset, maps)) => {
            info.row("Maps", maps.maps().join(", "));
            info.row("Starts with", maps.start());
            info.row("Actions", asset.action_count());
        }
        Err(problem) => info.problems.push(problem),
    }
    info
}

/// A data shape: how many fields it declares, and their names.
fn data_shape(path: &Path) -> Info {
    let mut info = Info { kind: "Data Shape", ..Info::default() };
    match bayleaf_scene::data::DataShape::load(path) {
        Ok(shape) => {
            info.row("Fields", shape.fields.len());
            info.row("Names", shape.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", "));
        }
        Err(problem) => info.problems.push(problem.to_string()),
    }
    info
}

/// A tile set: its image, its tiles' size, how many it has and how many are solid.
fn tile_set(session: &Session, path: &Path) -> Info {
    let mut info = Info { kind: "Tile Set", ..Info::default() };
    match bayleaf_scene::tiles::TileSet::load(path) {
        Ok(set) => {
            info.row("Image", &set.image);
            info.row("Tile size", format!("{} by {} pixels", set.tile_size[0], set.tile_size[1]));
            info.row("Tiles", format!("{} ({} across, {} down)", set.count(), set.columns, set.rows));
            info.row("Solid tiles", set.solid.len());
            if !session.script_dir().join(&set.image).is_file() {
                info.problems.push(format!("its image {} is not there", set.image));
            }
        }
        Err(problem) => info.problems.push(problem.to_string()),
    }
    info
}

/// An enum: how many names it has, the names, and whether they are flags.
/// A Camera Picture: its size; the pixels come from the camera that draws into it.
fn picture(path: &Path) -> Info {
    let mut info = Info { kind: "Camera Picture", ..Info::default() };
    match bayleaf_render::assets::picture::PictureFile::load(path) {
        Ok(picture) => {
            info.row("Size", format!("{} × {} pixels", picture.width, picture.height));
            info.row("Pixels", "Drawn by the camera whose Camera Picture names this file, while the game or the editor draws");
        }
        Err(problem) => info.problems.push(problem),
    }
    info
}

fn enum_list(path: &Path) -> Info {
    let mut info = Info { kind: "Enum", ..Info::default() };
    match bayleaf_scene::enums::EnumList::load(path) {
        Ok(list) => {
            info.row("Names", list.values.len());
            info.row("Choices", list.values.join(", "));
            if list.flags {
                info.row("Flags", "a value holds any of the names at once");
            }
        }
        Err(problem) => info.problems.push(problem.to_string()),
    }
    info
}

/// A data file: its shape, how many values it sets, and what does not read as written.
fn data_file(session: &Session, path: &Path) -> Info {
    let mut info = Info { kind: "Data File", ..Info::default() };
    match bayleaf_scene::data::DataFile::load(path) {
        Ok(data) => {
            info.row("Shape", if data.shape.is_empty() { "None".to_owned() } else { data.shape.clone() });
            info.row("Values set", data.values.len());
            match crate::data_cmds::shape_of(session, &data) {
                Ok(shape) => info.problems.extend(data.problems(&shape)),
                Err(problem) => info.problems.push(problem),
            }
        }
        Err(problem) => info.problems.push(problem.to_string()),
    }
    info
}

/// An interface layout: its elements and style files, and whether they all read.
fn interface(session: &Session, path: &Path) -> Info {
    let mut info = Info { kind: "Interface", ..Info::default() };
    match bayleaf_interface::Layout::load(path) {
        Ok(layout) => {
            info.row("Elements", layout.root.walk().len());
            info.row("Named", layout.root.walk().iter().filter(|e| !e.name.is_empty()).count());
            info.row("Style files", if layout.styles.is_empty() { "None".to_owned() } else { layout.styles.join(", ") });
            for style in &layout.styles {
                if let Err(problem) = bayleaf_interface::StyleSheet::load(&session.script_dir().join(style)) {
                    info.problems.push(problem);
                }
            }
        }
        Err(problem) => info.problems.push(problem),
    }
    info
}

/// An interface style file: how many rules it has, and whether it reads.
fn interface_style(path: &Path) -> Info {
    let mut info = Info { kind: "Interface Style", ..Info::default() };
    match bayleaf_interface::StyleSheet::load(path) {
        Ok(style) => info.row("Rules", style.rules.len()),
        Err(problem) => info.problems.push(problem),
    }
    info
}

/// The start of a text file, cut at a character boundary.
fn text(path: &Path, kind: &'static str) -> Info {
    let mut info = Info { kind, ..Info::default() };
    let read = std::fs::File::open(path).and_then(|file| {
        let mut bytes = Vec::with_capacity(TEXT_PREVIEW_BYTES);
        std::io::Read::read_to_end(&mut std::io::Read::take(file, TEXT_PREVIEW_BYTES as u64 + 1), &mut bytes)?;
        Ok(bytes)
    });
    match read {
        Ok(mut bytes) => {
            let cut = bytes.len() > TEXT_PREVIEW_BYTES;
            bytes.truncate(TEXT_PREVIEW_BYTES);
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                // A cut in the middle of a character: keep the whole characters before it.
                Err(e) if e.utf8_error().error_len().is_none() => {
                    let valid = e.utf8_error().valid_up_to();
                    String::from_utf8_lossy(&e.into_bytes()[..valid]).into_owned()
                }
                Err(_) => {
                    info.problems.push("this is not a text file".to_owned());
                    return info;
                }
            };
            info.text = Some(if cut { format!("{text}\n…") } else { text });
        }
        Err(e) => info.problems.push(format!("cannot read the file: {e}")),
    }
    info
}
