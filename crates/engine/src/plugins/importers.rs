//! Files a plugin's importer brings in (`docs/plugins.md`): `asset.import` takes a file of a kind the
//! engine does not read itself to the importer a plugin of the project has for its extension. The
//! file is copied in as other files are, its import settings are kept beside it as other files'
//! are (`<file>.bimport`, in its `plugin` section, with what the import made), and the importer,
//! built in or isolated, reads it and writes what it makes of it as project files, which needs the
//! person's grant of writing them. `asset.importSettings.set` imports it again with new settings.

use std::path::Path;

use bayleaf_plugin_api::importers::{Import, ImporterDesc};
use bayleaf_render::assets::import::{FORMAT, ImportSettings, PluginImport, VERSION, settings_path};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, Session};

/// A plugin's importer of the open project, found for a file.
pub(crate) struct Found {
    /// The plugin's place in the project's list.
    pub index: usize,
    pub desc: ImporterDesc,
    /// Its id: the plugin's id, a dot, and its name.
    pub id: String,
}

/// The importer the project's plugins have for `file`'s extension: `None` when none has one; an
/// error saying why when the plugin that has one does not run.
pub(crate) fn find(session: &Session, file: &Path) -> Result<Option<Found>, CommandError> {
    let extension = file.extension().and_then(|e| e.to_str()).unwrap_or_default();
    if extension.is_empty() {
        return Ok(None);
    }
    for (index, plugin) in session.plugins.loaded.iter().enumerate() {
        let Ok(manifest) = &plugin.manifest else { continue };
        let Some(desc) = manifest.importer_for(extension) else { continue };
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !plugin.entry.on {
            return Err(CommandError::Said(crate::msg!(
                "{file}: .{extension} files are imported by the plugin {plugin}, which this project has turned off; turn it on in Project Settings > Modules",
                file = name,
                extension = extension.to_ascii_lowercase(),
                plugin = plugin.name()
            )));
        }
        if !plugin.running() || !plugin.parts.importers.contains(&desc.name) {
            return Err(CommandError::Said(crate::msg!(
                "{file}: .{extension} files are imported by the plugin {plugin}, which does not run: {why}",
                file = name,
                extension = extension.to_ascii_lowercase(),
                plugin = plugin.name(),
                why = plugin.failure().unwrap_or("its code has no such importer")
            )));
        }
        return Ok(Some(Found { index, id: format!("{}.{}", manifest.id, desc.name), desc: desc.clone() }));
    }
    Ok(None)
}

/// `path` from the project folder, with `/`; refused outside it.
fn in_project(session: &Session, path: &Path) -> Result<String, CommandError> {
    let project = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first: plugins import into a project")))?;
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let relative = canonical(path)
        .strip_prefix(canonical(project))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .map_err(|_| CommandError::BadParams(format!("{} is not inside the project", path.display())))?;
    Ok(relative)
}

/// Runs `found`'s import of the project file `file` with `settings` (checked), writes its settings
/// beside it with what it made, and answers `{importer, made, result}`. On failure what it wrote
/// is left out of the settings; the caller takes the files away if it must.
pub(crate) fn import(session: &mut Session, found: &Found, file: &Path, settings: &Value, made: &mut Vec<String>) -> Result<Value, CommandError> {
    let settings = found.desc.check_settings(settings).map_err(|e| CommandError::BadParams(format!("{}: {e}", found.desc.label)))?;
    let source = in_project(session, file)?;
    let folder = source.rsplit_once('/').map(|(folder, _)| folder.to_owned()).unwrap_or_default();
    let at = session.allowed(&settings_path(file), Access::Write)?;
    let import = Import { source: source.clone(), folder, settings: settings.clone() };
    let input = json!({
        "call": "import", "name": found.desc.name, "params": {}, "import": import,
        "delta": 0.0, "time": session.play_time(), "granted": [], "objects": [],
    });
    let answer = super::call(session, found.index, &input, Some(source));
    let name = session.plugins.loaded[found.index].name().to_owned();
    let answer = match answer {
        Ok(answer) => answer,
        Err(why) => {
            super::stop(session, found.index, format!("its importer {} failed: {why}", found.desc.name));
            return Err(CommandError::Failed(format!("{}: the plugin failed: {why}", found.desc.label)));
        }
    };
    super::tell(session, &name, &answer);
    made.extend(answer["written"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
    if let Some(why) = bayleaf_plugin_api::guest::failure(&answer) {
        return Err(CommandError::Failed(format!("{}: {why}", found.desc.label)));
    }
    if answer["changes"].as_array().is_some_and(|c| !c.is_empty()) {
        return Err(CommandError::Failed(format!("{}: an import does not change the scene", found.desc.label)));
    }
    made.sort();
    made.dedup();
    made.truncate(bayleaf_render::assets::import::MAX_MADE);
    let kept = ImportSettings {
        format: FORMAT.to_owned(),
        version: VERSION,
        model: None,
        image: None,
        sound: None,
        font: None,
        plugin: Some(PluginImport { importer: found.id.clone(), settings, made: made.clone() }),
    };
    std::fs::write(&at, kept.to_text()).map_err(|e| CommandError::Said(crate::msg!("cannot write {at}: {e}", at = at.display(), e = e)))?;
    Ok(json!({ "importer": found.id, "made": made, "result": answer["result"] }))
}

/// The settings `file` is imported with by `found`: those kept beside it, else the importer's
/// defaults; and whether they were kept.
pub(crate) fn settings_of(found: &Found, file: &Path) -> Result<(Value, Vec<String>, bool), CommandError> {
    let kept = ImportSettings::read_for(file).map_err(CommandError::Failed)?.and_then(|s| s.plugin).filter(|p| p.importer == found.id);
    Ok(match kept {
        Some(plugin) => {
            let settings = found.desc.check_settings(&plugin.settings).unwrap_or_else(|_| found.desc.default_settings());
            (settings, plugin.made, true)
        }
        None => (found.desc.default_settings(), Vec::new(), false),
    })
}
