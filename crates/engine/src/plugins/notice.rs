//! An exported game's notice of the plugins in it (`docs/plugins.md`, decision 10): each
//! plugin with its licence, then the crates it is built from with theirs, as cargo reads them. The
//! engine's own crates are left out; the engine's NOTICE names them.

use std::path::Path;
use std::process::Command;

use bayleaf_plugin_api::manifest::Manifest;

use super::build::{self, Source};

/// The notice's file in the game's folder.
pub const NOTICE_FILE: &str = "NOTICE.txt";

/// One crate a plugin is built from: name, version and licence.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Crate {
    pub name: String,
    pub version: String,
    pub licence: Option<String>,
}

/// The crates the plugin crate in `folder` is built from, besides itself and the engine's own,
/// sorted; an error says why cargo could not tell.
pub fn crates(folder: &Path) -> Result<Vec<Crate>, String> {
    let (own, _) = build::package(folder)?;
    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["metadata", "--format-version", "1", "--manifest-path"])
        .arg(folder.join("Cargo.toml"))
        .output()
        .map_err(|e| format!("Rust (cargo) does not run: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).lines().last().unwrap_or_default().to_owned());
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata did not read: {e}"))?;
    Ok(from_metadata(&metadata, &own))
}

/// The crates `cargo metadata` lists, besides `own` and the engine's.
fn from_metadata(metadata: &serde_json::Value, own: &str) -> Vec<Crate> {
    let mut out: Vec<Crate> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = p["name"].as_str()?;
            (name != own && !name.starts_with("bayleaf-")).then(|| Crate {
                name: name.to_owned(),
                version: p["version"].as_str().unwrap_or_default().to_owned(),
                licence: p["license"].as_str().map(str::to_owned),
            })
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The notice's text for `plugins`, with what [`crates`] found of each (or why it could not).
pub fn text(plugins: &[(Source, Result<Vec<Crate>, String>)]) -> String {
    let mut out = String::from(
        "Plugins in this game\n====================\n\nThis game has these plugins, compiled into its program or run in its sandbox. Each is listed with\nits licence, then the crates it is built from with theirs. The Bayleaf Engine's own crates are not\nlisted here.\n",
    );
    for (source, built_from) in plugins {
        let manifest = std::fs::read_to_string(source.folder.join("plugin.json")).ok().and_then(|text| Manifest::parse(&text).ok());
        let name = manifest.as_ref().map_or(source.id.as_str(), |m| m.name.as_str());
        let author = manifest.as_ref().map(|m| m.author.as_str()).filter(|a| !a.is_empty());
        let licence = build::package(&source.folder).ok().and_then(|(_, licence)| licence).unwrap_or_else(|| "no licence named".to_owned());
        out.push_str(&format!("\n{name} ({}) {}", source.id, source.version));
        if let Some(author) = author {
            out.push_str(&format!(", by {author}"));
        }
        out.push_str(&format!(": {licence}\n"));
        match built_from {
            Ok(list) if list.is_empty() => out.push_str("  Built from no other crates.\n"),
            Ok(list) => {
                out.push_str("  Built from:\n");
                for one in list {
                    out.push_str(&format!("    {} {}: {}\n", one.name, one.version, one.licence.as_deref().unwrap_or("no licence named")));
                }
            }
            Err(why) => out.push_str(&format!("  The crates it is built from could not be listed: {why}\n")),
        }
    }
    out
}

/// Writes the notice of `plugins` into the game's folder `out`.
pub fn write(out: &Path, plugins: &[Source]) -> Result<(), String> {
    let listed: Vec<(Source, Result<Vec<Crate>, String>)> = plugins.iter().map(|p| (p.clone(), crates(&p.folder))).collect();
    let path = out.join(NOTICE_FILE);
    std::fs::write(&path, text(&listed)).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{Crate, from_metadata, text};
    use crate::plugins::build::Source;
    use serde_json::json;

    #[test]
    fn the_notice_names_each_plugin_and_the_crates_it_is_built_from_with_their_licences() {
        let metadata = json!({"packages": [
            {"name": "example-spinner", "version": "0.1.0", "license": "MIT"},
            {"name": "bayleaf-plugin-api", "version": "0.1.0", "license": "MIT OR Apache-2.0"},
            {"name": "serde", "version": "1.0.0", "license": "MIT OR Apache-2.0"},
            {"name": "oddity", "version": "2.0.0"}
        ]});
        let found = from_metadata(&metadata, "example-spinner");
        assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["oddity", "serde"], "the plugin itself and the engine's crates are left out");
        let spinner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner");
        let source = Source { id: "example.spinner".to_owned(), folder: spinner, version: "0.1.0".to_owned() };
        let other = Source { id: "b.other".to_owned(), folder: "/nowhere".into(), version: "1.0.0".to_owned() };
        let said = text(&[(source, Ok(found)), (other, Err::<Vec<Crate>, _>("cargo does not run".to_owned()))]);
        assert!(said.contains("Spinner (example.spinner) 0.1.0") && said.contains("MIT OR Apache-2.0"), "{said}");
        assert!(said.contains("serde 1.0.0: MIT OR Apache-2.0") && said.contains("oddity 2.0.0: no licence named"), "{said}");
        assert!(said.contains("b.other") && said.contains("could not be listed: cargo does not run"), "what could not be read is said: {said}");
    }
}
