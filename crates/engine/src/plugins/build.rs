//! Building plugins: an isolated plugin's WebAssembly, and an editor or a game's player with
//! plugins built in. Each runs Rust (cargo), as native mode for exported games does
//! (`crate::native_export`), with the engine's source.
//!
//! An editor with a set of plugins is built once per set, in its own folder under
//! `~/.bayleaf/editors/<set>` (`BAYLEAF_EDITORS_DIR` names another), so going back to a set built
//! before needs no build.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use toml_edit::{DocumentMut, Item, Table, value};

/// The WebAssembly target plugins are built for.
pub(crate) const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// What a licence check of a plugin found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Licence {
    /// The plugin's own licence, as its crate says it.
    pub licence: Option<String>,
    /// The crates it is built from whose licence is not on the list games may ship
    /// (`bayleaf_core::licences`), each with its licence.
    pub refused: Vec<String>,
    /// Whether every crate's licence was read (cargo ran and could resolve the plugin's crates).
    pub complete: bool,
    /// Why the check could not be finished, if it could not.
    pub note: Option<String>,
}

impl Licence {
    /// Whether nothing found stops the plugin being built in.
    pub fn passes(&self) -> bool {
        self.refused.is_empty() && self.licence.is_some()
    }
}

fn cargo() -> std::ffi::OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// The plugin crate's package name and licence.
pub fn package(folder: &Path) -> Result<(String, Option<String>), String> {
    let manifest = folder.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
    let doc: DocumentMut = text.parse().map_err(|e| format!("{} does not read: {e}", manifest.display()))?;
    let package = doc.get("package").ok_or_else(|| format!("{} has no [package]", manifest.display()))?;
    let name = package.get("name").and_then(Item::as_str).ok_or_else(|| format!("{} names no package", manifest.display()))?;
    Ok((name.to_owned(), package.get("license").and_then(Item::as_str).map(str::to_owned)))
}

/// Checks the licences of a plugin and the crates it is built from against the list games may
/// ship, as `cargo xtask licences` checks the engine's. Without cargo it checks only the plugin's
/// own and says the rest was not checked.
pub fn licences(folder: &Path) -> Result<Licence, String> {
    let (name, licence) = package(folder)?;
    let mut found = Licence { licence: licence.clone(), ..Licence::default() };
    match &licence {
        None => found.refused.push(format!("{name}: its Cargo.toml names no licence")),
        Some(l) if !bayleaf_core::licences::passes(&name, l) => found.refused.push(format!("{name}: {l}")),
        Some(_) => {}
    }
    let output = Command::new(cargo())
        .args(["metadata", "--format-version", "1", "--filter-platform", WASM_TARGET, "--manifest-path"])
        .arg(folder.join("Cargo.toml"))
        .output();
    let output = match output {
        Ok(o) if o.status.success() => o,
        Ok(o) => {
            found.note =
                Some(format!("the crates it is built from were not checked: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or_default()));
            return Ok(found);
        }
        Err(e) => {
            found.note = Some(format!("the crates it is built from were not checked: Rust (cargo) does not run: {e}"));
            return Ok(found);
        }
    };
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata did not read: {e}"))?;
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let crate_name = package["name"].as_str().unwrap_or_default();
        if crate_name == name {
            continue;
        }
        match package["license"].as_str() {
            Some(l) if bayleaf_core::licences::passes(crate_name, l) => {}
            Some(l) => found.refused.push(format!("{crate_name}: {l}")),
            None => found.refused.push(format!("{crate_name}: no licence named")),
        }
    }
    found.refused.sort();
    found.refused.dedup();
    found.complete = true;
    Ok(found)
}

/// Builds the plugin crate in `folder` to WebAssembly and writes it to `out`. The build's own
/// files go in `target` (kept, so building again is quicker).
pub fn build_wasm(folder: &Path, target: &Path, out: &Path) -> Result<(), String> {
    let (name, _) = package(folder)?;
    let output = Command::new(cargo())
        .args(["rustc", "--release", "--lib", "--crate-type", "cdylib", "--target", WASM_TARGET, "--manifest-path"])
        .arg(folder.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", target)
        // Random numbers through the web's (the engine's core has them); a plugin never asks.
        .env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", "--cfg getrandom_backend=\"wasm_js\"")
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .map_err(|e| format!("building a plugin needs Rust (cargo): {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = said.lines().collect();
        let tail = lines[lines.len().saturating_sub(30)..].join("\n");
        if said.contains("may not be installed") || said.contains("can't find crate for `core`") {
            return Err(format!("the WebAssembly target is not installed: run rustup target add {WASM_TARGET}\n{tail}"));
        }
        return Err(format!("the plugin did not build:\n{tail}"));
    }
    let built = target.join(WASM_TARGET).join("release").join(format!("{}.wasm", name.replace('-', "_")));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
    }
    std::fs::copy(&built, out).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    Ok(())
}

/// A plugin to build into a program: its id and crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub folder: PathBuf,
    /// Its manifest's version, part of what the editor built with it is kept by.
    pub version: String,
}

/// The folder kept editors are built in: `BAYLEAF_EDITORS_DIR`, else `.bayleaf/editors` in the
/// home folder.
pub fn editors_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("BAYLEAF_EDITORS_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".bayleaf").join("editors"))
}

/// The name of a set of plugins: the same for the same plugins at the same versions from the same
/// folders, built with the same engine, in any order.
pub fn set_name(plugins: &[Source]) -> String {
    let mut parts: Vec<String> = plugins.iter().map(|p| format!("{}@{}@{}", p.id, p.version, p.folder.to_string_lossy().replace('\\', "/"))).collect();
    parts.sort();
    parts.push(format!("engine {} api {}", env!("CARGO_PKG_VERSION"), bayleaf_plugin_api::API_VERSION));
    // FNV-1a: stable across builds and systems, unlike the standard hasher.
    let hash = parts.join("\n").bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

/// What a program with plugins built in is: the editor or a game's player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Editor,
    Player,
}

/// The dependency lines that build `plugins` into a program, one crate each (`plugin_0`, ...).
pub fn dependency_lines(plugins: &[Source]) -> Result<String, String> {
    let mut text = String::new();
    for (i, plugin) in plugins.iter().enumerate() {
        let (name, _) = package(&plugin.folder)?;
        let path = plugin.folder.to_string_lossy().replace('\\', "/");
        text.push_str(&format!("plugin_{i} = {{ path = \"{path}\", package = \"{name}\" }}\n"));
    }
    Ok(text)
}

/// The Rust that registers `plugins` when a program starts (unless it starts safely).
pub fn registration(plugins: &[Source]) -> String {
    let list: String = plugins.iter().enumerate().map(|(i, p)| format!("        // {}\n        plugin_{i}::bayleaf_plugin(),\n", p.id)).collect();
    format!("    bayleaf_engine::plugins::builtin::start(vec![\n{list}    ]);\n")
}

/// Writes the workspace that builds the editor with `plugins` in, in `folder`: its manifest names
/// the engine's editor and the plugin crates, its `main` registers them and runs the editor.
pub fn prepare_editor(engine: &Path, plugins: &[Source], folder: &Path) -> Result<PathBuf, String> {
    let fail = |what: &Path, e: std::io::Error| format!("cannot write {}: {e}", what.display());
    std::fs::create_dir_all(folder.join("editor").join("src")).map_err(|e| fail(folder, e))?;
    write_workspace(engine, folder, "editor", "Builds the editor with a project's plugins in")?;
    let path = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let manifest = format!(
        "[package]\nname = \"bayleaf-editor-with-plugins\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[[bin]]\nname = \"bayleaf\"\npath = \"src/main.rs\"\n\n[dependencies]\nbayleaf = {{ path = \"{}\" }}\nbayleaf-engine = {{ path = \"{}\" }}\n{}",
        path(engine.join("apps").join("bayleaf")),
        path(engine.join("crates").join("engine")),
        dependency_lines(plugins)?
    );
    let editor = folder.join("editor").join("Cargo.toml");
    std::fs::write(&editor, manifest).map_err(|e| fail(&editor, e))?;
    // What it has compiled in, with each plugin's source fingerprint, noted before any plugin
    // code runs, so the editor can tell when the project needs another build and when its last
    // start broke (`super::rebuild`).
    let stamps: String = plugins.iter().map(|p| format!("        ({:?}, {:?}, {:?}),\n", p.id, p.version, super::rebuild::fingerprint(&p.folder))).collect();
    let main = format!(
        "//! The editor with a project's plugins built in. Written by Bayleaf; do not edit.\n\nfn main() -> std::process::ExitCode {{\n    bayleaf_engine::plugins::builtin::starting(&[\n{stamps}    ]);\n    if !bayleaf_engine::plugins::builtin::safe_start() {{\n    {}    }}\n    bayleaf::main()\n}}\n",
        registration(plugins)
    );
    let main_path = folder.join("editor").join("src").join("main.rs");
    std::fs::write(&main_path, main).map_err(|e| fail(&main_path, e))?;
    Ok(folder.join("target").join("release").join(format!("bayleaf{}", std::env::consts::EXE_SUFFIX)))
}

/// Writes the root of a workspace in `folder` whose one member is `member`, saying what it builds
/// (`what`): the engine's patches (which cargo takes only from the workspace being built), its
/// release profile and its `Cargo.lock`, so the program builds as the engine does.
pub(crate) fn write_workspace(engine: &Path, folder: &Path, member: &str, what: &str) -> Result<(), String> {
    let fail = |what: &Path, e: std::io::Error| format!("cannot write {}: {e}", what.display());
    let engine_text = std::fs::read_to_string(engine.join("Cargo.toml")).map_err(|e| format!("cannot read the engine's Cargo.toml: {e}"))?;
    let engine_doc: DocumentMut = engine_text.parse().map_err(|e| format!("the engine's Cargo.toml does not read: {e}"))?;
    let mut doc = DocumentMut::new();
    doc.decor_mut().set_prefix(format!("# {what}. Written by Bayleaf; do not edit.\n"));
    let mut workspace = Table::new();
    workspace.insert("resolver", value("3"));
    let mut members = toml_edit::Array::new();
    members.push(member);
    workspace.insert("members", value(members));
    doc.insert("workspace", Item::Table(workspace));
    if let Some(patch) = engine_doc.get("patch") {
        doc.insert("patch", patch.clone());
    }
    if let Some(release) = engine_doc.get("profile").and_then(|p| p.get("release")) {
        let mut profile = Table::new();
        profile.set_implicit(true);
        profile.insert("release", release.clone());
        doc.insert("profile", Item::Table(profile));
    }
    let root = folder.join("Cargo.toml");
    std::fs::write(&root, doc.to_string()).map_err(|e| fail(&root, e))?;
    let lock = engine.join("Cargo.lock");
    if lock.is_file() {
        std::fs::copy(&lock, folder.join("Cargo.lock")).map_err(|e| fail(&folder.join("Cargo.lock"), e))?;
    }
    Ok(())
}

/// Builds the workspace [`prepare_editor`] wrote. Runs cargo: many minutes the first time.
pub fn build_editor(folder: &Path) -> Result<(), String> {
    let jobs = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1));
    let output = Command::new(cargo())
        .args(["build", "--release", "--manifest-path"])
        .arg(folder.join("Cargo.toml"))
        .args(["-p", "bayleaf-editor-with-plugins", "-j", &jobs.to_string()])
        .env("CARGO_TARGET_DIR", folder.join("target"))
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .map_err(|e| format!("building the editor needs Rust (cargo): {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = said.lines().collect();
    Err(format!("the editor did not build:\n{}", lines[lines.len().saturating_sub(30)..].join("\n")))
}

#[cfg(test)]
mod tests {
    use super::{Source, set_name};
    use std::path::PathBuf;

    fn source(id: &str, version: &str) -> Source {
        Source { id: id.to_owned(), folder: PathBuf::from(format!("/plugins/{id}")), version: version.to_owned() }
    }

    #[test]
    fn a_set_of_plugins_is_named_by_what_is_in_it_not_its_order() {
        let (a, b) = (source("a.one", "1.0.0"), source("b.two", "1.0.0"));
        assert_eq!(set_name(&[a.clone(), b.clone()]), set_name(&[b.clone(), a.clone()]));
        assert_ne!(set_name(std::slice::from_ref(&a)), set_name(&[a.clone(), b]));
        assert_ne!(set_name(&[a]), set_name(&[source("a.one", "1.0.1")]), "a new version is another editor");
    }
}
