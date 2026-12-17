//! Plugins built into this program: an editor built with them (`project.plugins.buildEditor`) or a
//! game's player, whose `main` registers each before anything else runs. Their components are then
//! stored as their own types in every scene, and their systems reach the ECS world directly.
//!
//! An editor started safely (`--safe-start`) registers none of them, so a plugin that breaks the
//! editor cannot keep anyone out; the project then says which did not run and why.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use bayleaf_plugin_api::Plugin;
use bayleaf_plugin_api::manifest::Manifest;
use bayleaf_scene::registry::{intern, register_native};

/// A plugin built into this program, with its manifest.
pub struct Builtin {
    pub plugin: Plugin,
    pub manifest: Manifest,
}

static BUILTIN: RwLock<Vec<&'static Builtin>> = RwLock::new(Vec::new());
static SAFE_START: AtomicBool = AtomicBool::new(false);

/// Registers a plugin built into this program: what its crate's `bayleaf_plugin()` gives (the
/// plugin and its manifest's text). Its components become types every scene stores. Refuses a
/// plugin whose manifest does not read, is for another API, or does not match its code.
pub fn register((plugin, manifest): (Plugin, &str)) -> Result<(), String> {
    let manifest = Manifest::parse(manifest)?;
    if manifest.id != plugin.id {
        return Err(format!("the plugin's code says it is {}, its manifest {}", plugin.id, manifest.id));
    }
    if !manifest.takes_api(bayleaf_plugin_api::API_VERSION) {
        return Err(format!("{} is for bayleaf-plugin-api {}; this program has {}", manifest.id, manifest.api.join(", "), bayleaf_plugin_api::API_VERSION));
    }
    super::matches(&manifest, &plugin.describe())?;
    for kind in plugin.components() {
        let Some(desc) = manifest.components.iter().find(|c| c.name == kind.name) else { continue };
        register_native(kind.scene_kind(intern(&manifest.key(kind.name)), intern(&desc.label), intern(&desc.menu)))?;
    }
    let leaked: &'static Builtin = Box::leak(Box::new(Builtin { plugin, manifest }));
    let mut all = BUILTIN.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    all.retain(|b| b.manifest.id != leaked.manifest.id);
    all.push(leaked);
    Ok(())
}

/// The plugins built into this program.
pub fn registered() -> Vec<&'static Builtin> {
    BUILTIN.read().map(|all| all.clone()).unwrap_or_default()
}

/// The plugin `id` if it is built into this program.
pub fn find(id: &str) -> Option<&'static Builtin> {
    registered().into_iter().find(|b| b.manifest.id == id)
}

/// Says that this program started without its built-in plugins (`--safe-start`).
pub fn start_safely() {
    SAFE_START.store(true, Ordering::Relaxed);
}

/// Whether this program started without its built-in plugins.
pub fn safe_start() -> bool {
    SAFE_START.load(Ordering::Relaxed)
}

/// What a program built with plugins does before anything else: registers each, unless it was
/// started with `--safe-start`, and says on the console which could not be. The generated `main`
/// of an editor or player with plugins calls it.
pub fn start(plugins: Vec<(Plugin, &'static str)>) {
    if std::env::args().any(|a| a == "--safe-start") {
        start_safely();
        eprintln!("bayleaf: safe start; the built-in plugins are left out");
        return;
    }
    for plugin in plugins {
        let id = plugin.0.id;
        if let Err(error) = register(plugin) {
            eprintln!("bayleaf: the built-in plugin {id} is left out: {error}");
        }
    }
}
