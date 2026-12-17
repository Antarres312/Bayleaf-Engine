//! `cargo xtask licences`: every dependency's licence must be on the craft-contrib list
//! (`standards/licences.md`), and NOTICE must list every dependency with its licence.
//! `cargo xtask licences --write` writes NOTICE again.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, bail};
use bayleaf_core::licences::elected;
use serde_json::Value;

/// The targets the apps are built for; dependencies only other targets use (UEFI, for example)
/// are not shipped.
const SHIPPED_TARGETS: &[&str] = &["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "wasm32-unknown-unknown"];

/// Whether a package's licence passes: allowed as declared, or by a recorded choice.
fn passes(p: &Package) -> bool {
    p.licence.as_deref().is_some_and(|l| bayleaf_core::licences::passes(&p.name, l))
}

struct Package {
    name: String,
    version: String,
    licence: Option<String>,
    repository: String,
}

fn dependencies(root: &Path) -> anyhow::Result<Vec<Package>> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = std::process::Command::new(cargo)
        .args(["metadata", "--format-version", "1"])
        // Only what the shipped targets build: Windows, Linux, macOS and the web build.
        .args(SHIPPED_TARGETS.iter().flat_map(|t| ["--filter-platform", t]))
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .output()
        .context("could not run cargo metadata")?;
    if !output.status.success() {
        bail!("cargo metadata failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    let metadata: Value = serde_json::from_slice(&output.stdout).context("cargo metadata gave invalid JSON")?;
    let members: Vec<&str> = metadata["workspace_members"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut packages: BTreeMap<(String, String), Package> = BTreeMap::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let id = package["id"].as_str().unwrap_or_default();
        if members.contains(&id) {
            continue;
        }
        let name = package["name"].as_str().unwrap_or_default().to_owned();
        let version = package["version"].as_str().unwrap_or_default().to_owned();
        let licence = package["license"].as_str().map(str::to_owned);
        let repository = package["repository"].as_str().unwrap_or_default().to_owned();
        packages.insert((name.clone(), version.clone()), Package { name, version, licence, repository });
    }
    Ok(packages.into_values().collect())
}

fn notice(packages: &[Package]) -> String {
    let mut text = String::from(
        "Bayleaf Engine\nCopyright the Bayleaf Engine contributors. Licensed under MIT OR Apache-2.0.\n\n\
         This software uses the following third-party Rust crates, unmodified, under the licences shown.\n\
         Each crate's licence text and its own NOTICE, where it has one, come with its source.\n\
         Written by `cargo xtask licences --write`; do not edit by hand.\n\n",
    );
    for p in packages {
        let licence = match p.licence.as_deref() {
            Some(l) => match elected(&p.name, l) {
                Some(chosen) => format!("{l}, used under {chosen}"),
                None => l.to_owned(),
            },
            None => "(no licence field; see the crate)".to_owned(),
        };
        let source = if p.repository.is_empty() { String::new() } else { format!(" <{}>", p.repository) };
        text.push_str(&format!("{} {}: {licence}{source}\n", p.name, p.version));
    }
    text
}

pub fn check(root: &Path, write: bool) -> anyhow::Result<()> {
    let packages = dependencies(root)?;
    let refused: Vec<String> =
        packages.iter().filter(|p| !passes(p)).map(|p| format!("{} {}: {}", p.name, p.version, p.licence.as_deref().unwrap_or("no licence field"))).collect();
    let path = root.join("NOTICE");
    let wanted = notice(&packages);
    if write {
        // NOTICE lists every shipped dependency, also one whose licence still needs a decision.
        std::fs::write(&path, &wanted).with_context(|| format!("writing {}", path.display()))?;
        println!("licences: {} dependencies, NOTICE written", packages.len());
    }
    if !refused.is_empty() {
        bail!("licences not on the craft-contrib list (standards/licences.md); remove the dependency or get an RFC first:\n  {}", refused.join("\n  "));
    }
    let current = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    if current != wanted {
        bail!("NOTICE does not list the current dependencies; run: cargo xtask licences --write");
    }
    println!("licences: ok ({} dependencies)", packages.len());
    Ok(())
}
