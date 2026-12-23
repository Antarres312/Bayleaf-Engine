//! Data files and their shapes (`crates/scene/src/data.rs`): `data.shape.get`/`data.shape.set` read
//! and write a shape (`.bshape`), `data.get`/`data.set` a data file (`.bdata`), and `data.field.set`
//! one value of a data file. `asset.create` makes new ones (kinds `dataShape`, `dataFile`). Play mode
//! reads every data file of the project as it was saved when play starts and never writes them;
//! see [`load_all`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use bayleaf_scene::components::PropertyValue;
use bayleaf_scene::data::{DATA_EXTENSION, DataFile, DataShape, SHAPE_EXTENSION};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled: always, run };
    vec![
        spec(
            "data.shape.get",
            "Read Data Shape",
            "{path}: a data shape (.bshape, relative to the project folder or absolute); returns {shape: {fields: [{name, type, default, label?, hint?, range?, slider?, overridable?, group?}]}}. type is as scripts declare property types: number, whole, bool, vector, color, text, object, prefab, sound, material, data, or list:<type>, map:<type> (text keys), map:<key type>:<type>",
            shape_get,
        ),
        spec(
            "data.shape.set",
            "Change Data Shape",
            "{path, shape}: writes a data shape (all of it, as data.shape.get returns it; a list's or map's default may also be a plain array or object, as in a script's description); every data file that names it reads its fields from then on: a value that no longer fits reads as the field's default and is reported by data.get",
            shape_set,
        ),
        spec(
            "data.shape.menus",
            "List Data Shape Menus",
            "none; the project's data shapes that name a Create menu path (`menu`, as data.shape.set writes it): {shapes: [{path, menu, description}], complete} by menu path (description empty when the shape gives none); asset.create with kind dataFile and that shape makes a data file of it. complete is false when only the first 1024 shapes were read",
            shape_menus,
        ),
        spec(
            "data.get",
            "Read Data File",
            "{path}: a data file (.bdata); returns {data: {shape, values}, fields: [{name, type, value, set}] (every field of its shape as it reads, set when the file gives the value), problems: [text]}",
            data_get,
        ),
        spec(
            "data.set",
            "Change Data File",
            "{path, data: {shape, values}}: writes a data file (all of it): the shape it names (.bshape, relative to the project folder; empty for none) and the values that differ from the shape's defaults, by field name, as data.get shows them (a list or map of a field of the shape may also be a plain array or object). Text is at most 65536 bytes; a value that is none says why",
            data_set,
        ),
        spec(
            "data.field.set",
            "Change Data Field",
            "{path, name, value}: sets one field of a data file to a value that fits the field in its shape (as data.get shows values; a list or map may also be a plain array or object; text at most 65536 bytes); value null returns it to the shape's default. Refuses names the shape lacks, and a value that does not fit, saying why",
            field_set,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

/// A data shape's or data file's path (by `extension`), relative to the project folder or absolute,
/// checked for `access`.
fn path_of(session: &Session, path: &Path, extension: &str, access: Access) -> Result<PathBuf, CommandError> {
    if !path.to_string_lossy().to_ascii_lowercase().ends_with(&format!(".{extension}")) {
        return Err(CommandError::BadParams(format!("give a .{extension} file")));
    }
    session.allowed(&session.script_dir().join(path), access)
}

fn shape_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let shape = DataShape::load(&path_of(session, &p.path, SHAPE_EXTENSION, Access::Read)?)?;
    Ok(json!({ "shape": shape }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShapeSetParams {
    path: PathBuf,
    shape: DataShape,
}

fn shape_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ShapeSetParams = parse(params)?;
    p.shape.validate().map_err(CommandError::BadParams)?;
    let path = path_of(session, &p.path, SHAPE_EXTENSION, Access::Write)?;
    p.shape.save(&path)?;
    Ok(json!({ "path": path }))
}

/// The shape a data file names, read as `session` may read it; `Err` says why it cannot be.
pub(crate) fn shape_of(session: &Session, data: &DataFile) -> Result<DataShape, String> {
    if data.shape.is_empty() {
        return Err("no shape is chosen".to_owned());
    }
    let path = path_of(session, Path::new(&data.shape), SHAPE_EXTENSION, Access::Read).map_err(|e| e.to_string())?;
    DataShape::load(&path).map_err(|e| format!("its shape {} does not read: {e}", data.shape))
}

fn data_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let data = DataFile::load(&path_of(session, &p.path, DATA_EXTENSION, Access::Read)?)?;
    let (fields, problems) = match shape_of(session, &data) {
        Ok(shape) => {
            let read = data.resolved(&shape);
            let fields: Vec<Value> = shape
                .fields
                .iter()
                .filter_map(|f| {
                    let r = read.get(&f.name)?;
                    Some(json!({ "name": f.name, "type": f.code, "value": r.value, "set": data.values.get(&f.name) == Some(&r.value) }))
                })
                .collect();
            (fields, data.problems(&shape))
        }
        Err(why) => (Vec::new(), vec![why]),
    };
    Ok(json!({ "data": data, "fields": fields, "problems": problems }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DataSetParams {
    path: PathBuf,
    data: DataText,
}

/// A data file as `data.set` takes it: its values as plain JSON until the shape says their types.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DataText {
    #[serde(default)]
    shape: String,
    #[serde(default)]
    values: BTreeMap<String, Value>,
}

fn data_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: DataSetParams = parse(params)?;
    let path = path_of(session, &p.path, DATA_EXTENSION, Access::Write)?;
    // With its shape readable, each value of one of its fields is read as that field's type: a
    // list or map may be a plain array or object, and one that is none says why.
    let shape = Some(&p.data.shape).filter(|s| !s.is_empty()).and_then(|s| shape_of(session, &DataFile::new(s)).ok());
    let mut data = DataFile::new(&p.data.shape);
    for (name, value) in p.data.values {
        let field = shape.as_ref().and_then(|s| s.field(&name)).filter(|f| f.kind().is_some());
        let read = match field {
            // One that does not fit its field is still kept, as before (data.get reports it), when
            // it is a value at all.
            Some(field) => field.read(&value).or_else(|why| match PropertyValue::from_json(&value) {
                Ok(kept) if bayleaf_scene::data::holdable(&kept) => Ok(kept),
                _ => Err(format!("value {name} ({}): {why}", field.code)),
            }),
            None => PropertyValue::from_json(&value).map_err(|why| format!("value {name}: {why}")),
        };
        data.values.insert(name, read.map_err(CommandError::BadParams)?);
    }
    data.validate().map_err(CommandError::BadParams)?;
    data.save(&path)?;
    Ok(json!({ "path": path }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldSetParams {
    path: PathBuf,
    name: String,
    value: Option<Value>,
}

fn field_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FieldSetParams = parse(params)?;
    let path = path_of(session, &p.path, DATA_EXTENSION, Access::Write)?;
    let mut data = DataFile::load(&path)?;
    let shape = shape_of(session, &data).map_err(|why| CommandError::Said(crate::msg!("cannot set a field: {why}", why = why)))?;
    let field = shape.field(&p.name).ok_or_else(|| CommandError::BadParams(format!("the shape {} has no field {}", data.shape, p.name)))?;
    match p.value {
        None => {
            data.values.remove(&p.name);
        }
        Some(value) => {
            if field.kind().is_none() {
                return Err(CommandError::Said(crate::msg!("field {name} has an unknown type", name = p.name)));
            }
            let value = field.read(&value).map_err(|why| CommandError::BadParams(format!("{} holds {}; that value is not one: {why}", p.name, field.code)))?;
            data.values.insert(p.name, value);
        }
    }
    data.save(&path)?;
    Ok(json!({ "path": path }))
}

/// Most data files play mode reads.
const MAX_DATA_FILES: usize = 4096;

/// Every data file of the project as play reads it, by its path relative to the project folder
/// (with `/`): each field of its shape with its value. Files that cannot be read, or whose shape
/// cannot, are left out and said in the problems. Folders the session may not read are skipped.
pub(crate) fn load_all(session: &Session) -> (HashMap<String, bayleaf_script::DataValues>, Vec<crate::Message>) {
    let (mut out, mut problems) = (HashMap::new(), Vec::new());
    let (files, complete) = project_files(session, DATA_EXTENSION, MAX_DATA_FILES);
    if !complete {
        problems.push(crate::msg!("Only the first {max_data_files} data files are read.", max_data_files = MAX_DATA_FILES));
    }
    for (path, relative) in files {
        let read = DataFile::load(&path).map_err(|e| e.to_string()).and_then(|data| Ok((shape_of(session, &data)?, data)));
        match read {
            Ok((shape, data)) => {
                let values = data.resolved(&shape).into_iter().map(|(k, v)| (k, (v.ty, v.shape, v.value))).collect();
                out.insert(relative, values);
            }
            Err(why) => problems.push(crate::msg!("The data file {relative} is not read: {why}.", relative = relative, why = why)),
        }
    }
    (out, problems)
}

/// The project's files with `extension`, each with its path relative to the project folder (with
/// `/`), at most `limit` of them; and whether that is all of them. Hidden and build folders, and
/// folders the session may not read, are skipped.
pub(crate) fn project_files(session: &Session, extension: &str, limit: usize) -> (Vec<(PathBuf, String)>, bool) {
    let base = session.script_dir();
    let suffix = format!(".{extension}");
    let mut out = Vec::new();
    let mut pending = vec![base.clone()];
    while let Some(dir) = pending.pop() {
        if session.allowed(&dir, Access::Read).is_err() {
            continue;
        }
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                pending.push(path);
                continue;
            }
            if !name.to_ascii_lowercase().ends_with(&suffix) {
                continue;
            }
            if out.len() >= limit {
                return (out, false);
            }
            let relative = path.strip_prefix(&base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            out.push((path, relative));
        }
    }
    (out, true)
}

/// Most data shapes `data.shape.menus` reads.
const MAX_SHAPES: usize = 1024;

/// Every data shape of the project that names a Create menu path, by that path, then its file.
fn shape_menus(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let (files, complete) = project_files(session, SHAPE_EXTENSION, MAX_SHAPES);
    let mut shapes: Vec<(String, String, String)> = files
        .into_iter()
        .filter_map(|(path, relative)| DataShape::load(&path).ok().map(|s| (s.menu, relative, s.description)))
        .filter(|(menu, ..)| !menu.is_empty())
        .collect();
    shapes.sort();
    let shapes: Vec<Value> = shapes.into_iter().map(|(menu, path, description)| json!({ "path": path, "menu": menu, "description": description })).collect();

    Ok(json!({ "shapes": shapes, "complete": complete }))
}
