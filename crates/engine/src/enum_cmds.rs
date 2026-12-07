//! Enums (`crates/scene/src/enums.rs`): `enum.get` and `enum.set` read and write an enum
//! (`.benum`), a named list of choices a project shares. `asset.create` makes new ones (kind `enum`).
//! A text or whole number property, data field or visual script property takes its choices from
//! one by its path (`choicesFrom`). An enum of flags (`flags`) lets a value hold several names.

use std::path::{Path, PathBuf};

use bayleaf_scene::enums::{EXTENSION, EnumList};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled: always, run };
    vec![
        spec(
            "enum.get",
            "Read Enum",
            "{path}: an enum (.benum, relative to the project folder or absolute); returns {values: [name], flags}, its names in order and whether a value holds any of them at once (a whole number adding their bits 1, 2, 4..., a text their names joined by \", \") instead of one",
            enum_get,
        ),
        spec(
            "enum.set",
            "Change Enum",
            "{path, values: [name], flags?}: writes an enum's names (all of them, in order): at most 256, each 1 to 64 characters on one line, no spaces around, no two alike. flags: true lets a value hold several names (then at most 31 names, none with a comma); left out, the file keeps what it had. Values that named a name it no longer has stay as they are",
            enum_set,
        ),
    ]
}

/// An enum's path, relative to the project folder or absolute, checked for `access`.
fn path_of(session: &Session, path: &Path, access: Access) -> Result<PathBuf, CommandError> {
    if !path.to_string_lossy().to_ascii_lowercase().ends_with(&format!(".{EXTENSION}")) {
        return Err(CommandError::BadParams(format!("give a .{EXTENSION} file")));
    }
    session.allowed(&session.script_dir().join(path), access)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

fn enum_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let list = EnumList::load(&path_of(session, &p.path, Access::Read)?)?;
    Ok(json!({ "values": list.values, "flags": list.flags }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    path: PathBuf,
    values: Vec<String>,
    flags: Option<bool>,
}

fn enum_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    let path = path_of(session, &p.path, Access::Write)?;
    // Left out, flags stays as the file has it.
    let flags = match p.flags {
        Some(flags) => flags,
        None => session.allowed(&path, Access::Read).ok().and_then(|path| EnumList::load(&path).ok()).is_some_and(|list| list.flags),
    };
    let list = EnumList { values: p.values, flags };
    list.validate().map_err(CommandError::BadParams)?;
    list.save(&path)?;
    Ok(json!({ "path": path }))
}
