//! Material properties: values a material graph declares (numbers, vectors, colours and images)
//! that each object and each material variant may set. `graph.property.*` declare them in the
//! material in use (visual scripts' properties go through `crate::graph_cmds`), Property nodes read
//! them, a Mesh keeps its own values in `materialValues`, and a material variant (a `.bmaterial`
//! naming its base, `bayleaf_render::material::variant`) keeps its own in `values`.
//!
//! `scene.mesh.materialProperties` lists what a mesh's material declares with the mesh's values;
//! `material.variant.get` and `material.variant.set` read and change a variant.

use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_graph::{Catalog, Graph, ModelMap, PropertyOptions, VariableType};
use bayleaf_render::material::variant::MaterialVariant;
use bayleaf_render::material::{CompiledMaterial, PROPERTY_TYPES, PropertyValues, property_item, property_item_value};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// The material node kinds that name a property by their `name` setting.
const PROPERTY_KINDS: [&str; 1] = ["property"];

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "scene.mesh.materialProperties",
            label: "Material Properties of Mesh",
            menu: "",
            shortcut: "",
            params: "{id}: the properties the object's mesh material declares (with a variant's values over its base's), each {name, type, default, value, set, fromModel?, range?, overridable?}: value is the mesh's own (mesh.materialValues) when set, else the default; and unused: the mesh's values the material does not declare, or not of their property's type, which are kept and left out when drawing. Set them with scene.component.set on mesh.materialValues ({name: value}; leave a name out for the default)",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::No,
            enabled: always,
            run: mesh_properties_cmd,
        },
        CommandSpec {
            id: "material.variant.get",
            label: "Read Material Variant",
            menu: "",
            shortcut: "",
            params: "{path}: a material variant (.bmaterial, relative to the project folder): {base, bases, values, properties}, bases being its base, that one's base and so on; properties as scene.mesh.materialProperties gives them, value being the variant's own when it sets one",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: variant_get,
        },
        CommandSpec {
            id: "material.variant.set",
            label: "Change Material Variant",
            menu: "",
            shortcut: "",
            params: "{path, base?, name?, value?}: in a material variant's file, its base (another .bmaterial: a material graph or a variant, not itself) and/or the value of property name (a number, three numbers, or an image's path, \"\" for none; null gives it the base's again); returns what material.variant.get does. Records no undo step",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: variant_set,
        },
    ]
}

/// The material in use, for an edit of its properties.
fn open_material(session: &mut Session) -> Result<(&mut Graph, &'static Catalog), CommandError> {
    let doc = session.graph.as_mut().ok_or_else(|| CommandError::Failed(crate::graph_cmds::NO_GRAPH.to_owned()))?;
    if doc.graph.domain != bayleaf_render::material::CATALOG.domain {
        return Err(CommandError::Said(crate::msg!("the graph in use is not a material")));
    }
    Ok((&mut doc.graph, bayleaf_render::material::catalog()))
}

fn failed(error: bayleaf_graph::GraphError) -> CommandError {
    CommandError::Failed(error.to_string())
}

/// A material property's type: a number, vector, colour or image.
fn check_type(ty: VariableType) -> Result<(), CommandError> {
    if PROPERTY_TYPES.contains(&ty) {
        Ok(())
    } else {
        Err(CommandError::BadParams(format!("a material's properties are numbers, vectors, colours or images, not {}", ty.label())))
    }
}

/// How the Inspector may show a material property: a label, a hint, and for a number a range
/// (a slider, and whether typed values may go past it).
fn check_options(ty: VariableType, options: &PropertyOptions) -> Result<(), CommandError> {
    let allowed = PropertyOptions {
        label: options.label.clone(),
        hint: options.hint.clone(),
        range: options.range,
        slider: options.slider,
        overridable: options.overridable,
        ..PropertyOptions::default()
    };
    if allowed != *options {
        return Err(CommandError::BadParams("a material property's inspector takes only label, hint, range, slider and overridable".to_owned()));
    }
    if (options.range.is_some() || options.slider || options.overridable) && ty != VariableType::Number {
        return Err(CommandError::BadParams("only a number property has a range".to_owned()));
    }
    if let Some([low, high]) = options.range
        && !(low.is_finite() && high.is_finite() && low < high)
    {
        return Err(CommandError::BadParams("a range is two finite numbers, the low one first".to_owned()));
    }
    if (options.slider || options.overridable) && options.range.is_none() {
        return Err(CommandError::BadParams("a slider and overridable need a range".to_owned()));
    }
    if options.label.chars().count() > 64 || options.hint.chars().count() > 256 {
        return Err(CommandError::BadParams("a label has at most 64 characters, a hint 256".to_owned()));
    }
    Ok(())
}

/// Which map of the model an image property takes: only images take one.
fn check_from_model(ty: VariableType, map: Option<ModelMap>) -> Result<(), CommandError> {
    if map.is_some() && ty != VariableType::Image {
        return Err(CommandError::BadParams("only an image property takes a map from the model".to_owned()));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct AddParams {
    name: String,
    #[serde(rename = "type")]
    ty: VariableType,
    /// Materials hold one value of each property: "single" only.
    #[serde(default)]
    shape: Option<bayleaf_graph::Shape>,
    #[serde(default)]
    default: Option<Value>,
    #[serde(default)]
    from_model: Option<ModelMap>,
}

pub(crate) fn property_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: AddParams = parse(params)?;
    check_type(p.ty)?;
    check_from_model(p.ty, p.from_model)?;
    if p.shape.is_some_and(|s| !s.is_single()) {
        return Err(CommandError::BadParams("a material's property holds one value, not a list or a map".to_owned()));
    }
    let (graph, _) = open_material(session)?;
    let mut trial = graph.clone();
    trial.add_property(&p.name, p.ty, p.default).map_err(failed)?;
    if let Some(property) = trial.properties.iter_mut().find(|q| q.name == p.name) {
        property.from_model = p.from_model;
    }
    *graph = trial;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SetParams {
    name: String,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default, rename = "type")]
    ty: Option<VariableType>,
    #[serde(default)]
    shape: Option<bayleaf_graph::Shape>,
    #[serde(default)]
    default: Option<Value>,
    #[serde(default)]
    inspector: Option<PropertyOptions>,
    /// A map name, or null for none; left out keeps it.
    #[serde(default, deserialize_with = "some_or_null")]
    from_model: Option<Option<ModelMap>>,
}

/// Tells a field set to `null` (`Some(None)`) from one left out (`None`).
fn some_or_null<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<ModelMap>>, D::Error> {
    Option::<ModelMap>::deserialize(deserializer).map(Some)
}

pub(crate) fn property_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    if p.shape.is_some_and(|s| !s.is_single()) {
        return Err(CommandError::BadParams("a material's property holds one value, not a list or a map".to_owned()));
    }
    let (graph, catalog) = open_material(session)?;
    let property = graph.property(&p.name).ok_or_else(|| CommandError::BadParams(format!("there is no property {}", p.name)))?.clone();
    let ty = p.ty.unwrap_or(property.ty);
    check_type(ty)?;
    let mut trial = graph.clone();
    if ty != property.ty {
        trial.retype_property(&p.name, ty, bayleaf_graph::Shape::Single, VariableType::Text).map_err(failed)?;
        // Its nodes take the new type; links that no longer fit go. A range only a number has goes.
        follow_type(&mut trial, catalog, &p.name, ty)?;
        if let Some(kept) = trial.properties.iter_mut().find(|q| q.name == p.name) {
            if ty != VariableType::Number {
                kept.inspector = PropertyOptions { label: kept.inspector.label.clone(), hint: kept.inspector.hint.clone(), ..PropertyOptions::default() };
            }
            if ty != VariableType::Image {
                kept.from_model = None;
            }
        }
    }
    if let Some(options) = &p.inspector {
        check_options(ty, options)?;
        trial.set_property_options(&p.name, options.clone()).map_err(failed)?;
    }
    if let Some(map) = p.from_model {
        check_from_model(ty, map)?;
        if let Some(kept) = trial.properties.iter_mut().find(|q| q.name == p.name) {
            kept.from_model = map;
        }
    }
    trial.set_property(&p.name, p.rename.as_deref(), p.default, &PROPERTY_KINDS).map_err(failed)?;
    *graph = trial;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameParams {
    name: String,
}

pub(crate) fn property_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NameParams = parse(params)?;
    open_material(session)?.0.remove_property(&p.name).map_err(failed)?;
    Ok(json!({}))
}

/// The Property nodes naming `name` take type `ty` (their pins follow), dropping links that no longer fit.
fn follow_type(graph: &mut Graph, catalog: &Catalog, name: &str, ty: VariableType) -> Result<(), CommandError> {
    let named: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| PROPERTY_KINDS.contains(&n.kind.as_str()) && n.values.get("name").and_then(Value::as_str) == Some(name))
        .map(|n| n.id)
        .collect();
    for id in named {
        graph.set_value(catalog, id, "item", property_item_value(ty)).map_err(failed)?;
        graph.drop_unfit_links(catalog, id);
    }
    Ok(())
}

/// A Property node takes the type of the property it names (its pins follow).
pub(crate) fn follow_name(graph: &mut Graph, catalog: &Catalog, id: u32) -> Result<(), CommandError> {
    let Some(node) = graph.nodes.iter().find(|n| n.id == id && PROPERTY_KINDS.contains(&n.kind.as_str())) else { return Ok(()) };
    let Some(ty) = node.values.get("name").and_then(Value::as_str).and_then(|name| graph.property(name)).map(|p| p.ty) else { return Ok(()) };
    if property_item(node) == ty {
        return Ok(());
    }
    graph.set_value(catalog, id, "item", property_item_value(ty)).map_err(failed)?;
    graph.drop_unfit_links(catalog, id);
    Ok(())
}

/// The folder a project's files are named from: the project folder, else the scene's.
fn files_root(session: &Session) -> PathBuf {
    session.script_dir()
}

/// The compiled material at `path` (as the scene names it), with the open graphs as they are.
pub fn material_at(session: &Session, path: &str) -> Result<std::sync::Arc<CompiledMaterial>, CommandError> {
    let root = files_root(session);
    let full = session.allowed(&root.join(path), Access::Read)?;
    session.material_library().get_in(&full, &root).map_err(|e| CommandError::Said(crate::msg!("{e}", e = e)))
}

/// A material's properties with `values` over their defaults, as `scene.mesh.materialProperties` lists them.
pub fn properties_json(material: &CompiledMaterial, values: &PropertyValues) -> Value {
    let rows: Vec<Value> = material
        .properties
        .iter()
        .map(|p| {
            let own = values.get(&p.name).filter(|v| p.ty.fits(v));
            let mut row = json!({
                "name": p.name,
                "type": p.ty.code(),
                "default": p.default,
                "value": own.unwrap_or(&p.default),
                "set": own.is_some(),
            });
            if let Some(map) = p.from_model.filter(|_| !p.chosen) {
                row["fromModel"] = json!(map.code());
            }
            if let Some(range) = p.range {
                row["range"] = json!(range);
                row["overridable"] = json!(p.overridable);
            }
            row
        })
        .collect();
    let unused: Vec<&String> = values.iter().filter(|(name, value)| material.property(name).is_none_or(|p| !p.ty.fits(value))).map(|(n, _)| n).collect();
    json!({ "properties": rows, "unused": unused })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: StableId,
}

fn mesh_properties_cmd(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let mesh = session
        .scene
        .get::<bayleaf_scene::components::Mesh>(p.id)
        .cloned()
        .ok_or_else(|| CommandError::BadParams(format!("object {} has no mesh", p.id)))?;
    if mesh.material.is_empty() {
        return Ok(json!({ "material": "", "properties": [], "unused": mesh.material_values.keys().collect::<Vec<_>>() }));
    }
    let material = material_at(session, &mesh.material)?;
    let mut out = properties_json(&material, &mesh.material_values);
    out["material"] = json!(mesh.material);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

/// A variant file: where it is, and what it holds.
fn read_variant(session: &Session, path: &Path, access: Access) -> Result<(PathBuf, MaterialVariant), CommandError> {
    let full = session.allowed(&files_root(session).join(path), access)?;
    let text = bayleaf_core::files::read_to_string(&full).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = full.display(), e = e)))?;
    if !MaterialVariant::is_variant(&text) {
        return Err(CommandError::BadParams(format!("{} is a material graph, not a variant: open it with graph.open", full.display())));
    }
    let variant = MaterialVariant::from_json(&text).map_err(|e| CommandError::Said(crate::msg!("{path}: {e}", path = full.display(), e = e)))?;
    Ok((full, variant))
}

/// What `material.variant.get` gives for the variant at `full`.
fn variant_json(session: &Session, full: &Path, variant: &MaterialVariant) -> Result<Value, CommandError> {
    let root = files_root(session);
    let mut bases = Vec::new();
    let mut next = variant.base.clone();
    while bases.len() < bayleaf_render::material::variant::MAX_DEPTH && !bases.contains(&next) {
        bases.push(next.clone());
        let Ok(text) = bayleaf_core::files::read_to_string(&root.join(&next)) else { break };
        match MaterialVariant::from_json(&text) {
            Ok(further) if MaterialVariant::is_variant(&text) => next = further.base,
            _ => break,
        }
    }
    // The base's properties, with the variant's values as each one's own.
    let base = material_at(session, &variant.base)?;
    let mut out = properties_json(&base, &variant.values);
    // The variant itself must make a material: one made from itself is refused here.
    session.material_library().get_in(full, &root).map_err(|e| CommandError::Said(crate::msg!("{e}", e = e)))?;
    out["base"] = json!(variant.base);
    out["bases"] = json!(bases);
    out["values"] = json!(variant.values);
    Ok(out)
}

fn variant_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let (full, variant) = read_variant(session, &p.path, Access::Read)?;
    variant_json(session, &full, &variant)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariantSetParams {
    path: PathBuf,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    name: Option<String>,
    /// The value to set; null (or left out with a name) gives it the base's again.
    #[serde(default)]
    value: Option<Value>,
}

fn variant_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariantSetParams = parse(params)?;
    let (full, mut variant) = read_variant(session, &p.path, Access::Write)?;
    let root = files_root(session);
    if let Some(base) = p.base {
        let base = base.replace('\\', "/");
        session.allowed(&root.join(&base), Access::Read)?;
        variant.base = base;
    }
    if let Some(name) = &p.name {
        match p.value.filter(|v| !v.is_null()) {
            None => {
                variant.values.remove(name);
            }
            Some(value) => {
                let base = material_at(session, &variant.base)?;
                let property = base.property(name).ok_or_else(|| CommandError::BadParams(format!("the base material declares no property {name}")))?;
                if !property.ty.fits(&value) {
                    return Err(CommandError::BadParams(format!("{name} is a {} property; {value} is not one", property.ty.label())));
                }
                variant.values.insert(name.clone(), value);
            }
        }
    } else if p.value.is_some() {
        return Err(CommandError::BadParams("name the property the value is for".to_owned()));
    }
    variant.check().map_err(CommandError::BadParams)?;
    // Written to a trial first: a base that does not make a material (one made from the variant
    // itself) leaves the file as it was.
    let before = bayleaf_core::files::read_to_string(&full).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = full.display(), e = e)))?;
    let write = |text: &str| std::fs::write(&full, text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = full.display(), e = e)));
    write(&variant.to_json())?;
    match variant_json(session, &full, &variant) {
        Ok(out) => Ok(out),
        Err(e) => {
            write(&before)?;
            Err(e)
        }
    }
}

/// The material variant in the file at `full`, or `None` when the file is not one (a material
/// graph, or no file).
pub fn read_variant_file(full: &Path) -> Option<Result<MaterialVariant, String>> {
    let text = bayleaf_core::files::read_to_string(full).ok()?;
    MaterialVariant::is_variant(&text).then(|| MaterialVariant::from_json(&text))
}

/// A new material variant file's text: of `base` (relative to the project folder), setting nothing yet.
pub(crate) fn new_variant(session: &Session, base: Option<&str>) -> Result<String, CommandError> {
    let base = base.unwrap_or_default().replace('\\', "/");
    if base.is_empty() {
        return Err(CommandError::BadParams("a material variant names its base: base, the .bmaterial it is made from".to_owned()));
    }
    let variant = MaterialVariant::new(&base);
    variant.check().map_err(CommandError::BadParams)?;
    material_at(session, &base)?;
    Ok(variant.to_json())
}

#[cfg(test)]
mod tests;
