//! Plugins built into this program: an editor built with them (`project.plugins.buildEditor`) or a
//! game's player, whose `main` registers each before anything else runs. Their components are then
//! stored as their own types in every scene, and their systems reach the ECS world directly.
//!
//! An editor started safely (`--safe-start`) registers none of them, so a plugin that breaks the
//! editor cannot keep anyone out; the project then says which did not run and why.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use bayleaf_plugin_api::Plugin;
use bayleaf_plugin_api::manifest::{Claims, Manifest};
use bayleaf_scene::registry::{intern, register_claimed, register_native};

/// A plugin built into this program, with its manifest.
pub struct Builtin {
    pub plugin: Plugin,
    pub manifest: Manifest,
}

static BUILTIN: RwLock<Vec<&'static Builtin>> = RwLock::new(Vec::new());
static SAFE_START: AtomicBool = AtomicBool::new(false);

/// A plugin the engine ships as one of its own modules, and what it may keep of the names it had as
/// a module ([`Claims`]): only such a plugin, built in, may claim keys and command ids outside its
/// id, and the module's entry in a project's `modules` turns it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shipped {
    /// The plugin's id.
    pub id: String,
    /// What it may claim; its module is one of the engine's ([`crate::modules::MODULES`]).
    pub claims: Claims,
}

/// The plugins the engine ships as modules. Terrain is the first to move onto the plugin API
/// (`docs/plugins.md`, "Terrain on the API"); until it does, none is compiled in.
fn shipped_by_engine() -> Vec<Shipped> {
    let names = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    vec![Shipped {
        id: "bayleaf.terrain".to_owned(),
        claims: Claims { module: "terrain".to_owned(), components: names(&["terrain", "scatter"]), commands: names(&["terrain", "scatter"]) },
    }]
}

/// The plugins a program named as shipped beside the engine's own ([`name_shipped`]).
static NAMED: RwLock<Vec<Shipped>> = RwLock::new(Vec::new());

/// Names a plugin this program ships as one of its modules, before registering it: what a program
/// that compiles in a module of its own does (a test among them). Its module must be one of the
/// engine's. Never from a manifest or a project: what data says cannot make a plugin shipped.
pub fn name_shipped(shipped: Shipped) -> Result<(), String> {
    if crate::modules::module(&shipped.claims.module).is_none() {
        return Err(format!("{} is not one of the engine's modules", shipped.claims.module));
    }
    let mut named = NAMED.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    named.retain(|s| s.id != shipped.id);
    named.push(shipped);
    Ok(())
}

/// What the engine lets the plugin `id` claim, if it ships it.
pub fn shipped(id: &str) -> Option<Shipped> {
    let named = NAMED.read().map(|n| n.clone()).unwrap_or_default();
    named.into_iter().chain(shipped_by_engine()).find(|s| s.id == id)
}

/// Checks what the plugin `manifest` claims: allowed by the engine for it, its module one the
/// engine knows, and no key or command prefix the engine's own parts or another plugin built in
/// already have.
fn check_claims(manifest: &Manifest) -> Result<(), String> {
    let claims = &manifest.claims;
    if claims.is_empty() {
        return Ok(());
    }
    let allowed = shipped(&manifest.id)
        .ok_or_else(|| format!("{} claims keys or command ids outside its id, which only a plugin the engine ships as one of its modules may", manifest.id))?;
    if !claims.within(&allowed.claims) {
        return Err(format!("{} claims more than the engine allows it ({})", manifest.id, serde_json::to_string(&allowed.claims).unwrap_or_default()));
    }
    let own = bayleaf_scene::registry::ComponentRegistry::without_native();
    let others: Vec<&'static Builtin> = registered().into_iter().filter(|b| b.manifest.id != manifest.id).collect();
    for key in &claims.components {
        if own.find(key).is_some() || others.iter().any(|b| b.manifest.component(key).is_some()) {
            return Err(format!("{} claims the key {key}, which the engine or another plugin has already", manifest.id));
        }
    }
    let engine = crate::CommandRegistry::with_builtins();
    for prefix in &claims.commands {
        let start = format!("{prefix}.");
        if engine.commands.iter().any(|c| c.id.starts_with(&start)) || others.iter().any(|b| b.manifest.claims.commands.contains(prefix)) {
            return Err(format!("{} claims the command prefix {prefix}, which the engine's commands or another plugin use", manifest.id));
        }
    }
    Ok(())
}

/// Registers a plugin built into this program: what its crate's `bayleaf_plugin()` gives (the
/// plugin and its manifest's text). Its components become types every scene stores. Refuses a
/// plugin whose manifest does not read, is for another API, does not match its code, or claims
/// what the engine does not allow it ([`Shipped`]).
pub fn register((plugin, manifest): (Plugin, &str)) -> Result<(), String> {
    let manifest = Manifest::parse(manifest)?;
    if manifest.id != plugin.id {
        return Err(format!("the plugin's code says it is {}, its manifest {}", plugin.id, manifest.id));
    }
    if !manifest.takes_api(bayleaf_plugin_api::API_VERSION) {
        return Err(format!("{} is for bayleaf-plugin-api {}; this program has {}", manifest.id, manifest.api.join(", "), bayleaf_plugin_api::API_VERSION));
    }
    super::matches(&manifest, &plugin.describe())?;
    check_claims(&manifest)?;
    let plugin = plugin.with_claimed_keys(&manifest.claims.components);
    // Registered again (under other keys, say): its types leave their old keys first, as one type
    // under two keys would be both in every scene.
    if let Some(before) = find(&manifest.id) {
        for component in &before.manifest.components {
            bayleaf_scene::registry::unregister_native(&before.manifest.key(&component.name));
        }
    }
    for kind in plugin.components() {
        let Some(desc) = manifest.components.iter().find(|c| c.name == kind.name) else { continue };
        let scene_kind = kind.scene_kind(intern(&manifest.key(kind.name)), intern(&desc.label), intern(&desc.menu));
        // Claims were checked above against what the engine allows this plugin.
        if manifest.claims.components.iter().any(|c| c == kind.name) { register_claimed(scene_kind) } else { register_native(scene_kind) }?;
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

/// One plugin compiled into this editor, as it was when the editor was built: what
/// `crate::plugins::rebuild` compares with what the project uses now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub id: String,
    pub version: String,
    /// The fingerprint of its source when the editor was built (`rebuild::fingerprint`).
    pub fingerprint: String,
}

static COMPILED: RwLock<Vec<Stamp>> = RwLock::new(Vec::new());
static CRASHED: AtomicBool = AtomicBool::new(false);
/// The file that says this editor is starting, while it is (beside its program).
static MARKER: RwLock<Option<std::path::PathBuf>> = RwLock::new(None);

/// What an editor built with plugins does first, before its plugins' code runs: notes which
/// plugins it has compiled in (each `(id, version, fingerprint)`), and that it is starting. When
/// its last start did not get as far as [`started`] (a built-in plugin broke it), this start is
/// a safe one, and the editor offers to start as usual. `--safe-start` asks for a safe start too.
pub fn starting(compiled: &[(&str, &str, &str)]) {
    let stamps = compiled.iter().map(|(id, version, fingerprint)| Stamp {
        id: (*id).to_owned(),
        version: (*version).to_owned(),
        fingerprint: (*fingerprint).to_owned(),
    });
    *COMPILED.write().unwrap_or_else(std::sync::PoisonError::into_inner) = stamps.collect();
    if std::env::args().any(|a| a == "--safe-start") {
        start_safely();
    }
    let Some(marker) = std::env::current_exe().ok().map(|exe| marker_of(&exe)) else { return };
    if marker.is_file() && !safe_start() {
        CRASHED.store(true, Ordering::Relaxed);
        start_safely();
        eprintln!("bayleaf: the last start of this editor did not finish; this one starts safely, without its built-in plugins");
    }
    // Not written, the editor only cannot tell a broken start next time.
    let _ = std::fs::write(&marker, b"starting");
    *MARKER.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(marker);
}

/// Says the editor started well (its window has run a while) or is ending cleanly: its next
/// start is not taken for a broken one.
pub fn started() {
    if let Some(marker) = MARKER.write().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
        let _ = std::fs::remove_file(marker);
    }
}

/// The file that says the editor `program` is starting, while it is.
pub fn marker_of(program: &std::path::Path) -> std::path::PathBuf {
    let mut name = program.as_os_str().to_owned();
    name.push(".starting");
    std::path::PathBuf::from(name)
}

/// The plugins compiled into this editor, also when it started safely; none in the editor
/// without plugins and in a game's player.
pub fn compiled() -> Vec<Stamp> {
    COMPILED.read().map(|all| all.clone()).unwrap_or_default()
}

/// Whether this editor started safely because its last start did not finish.
pub fn crashed_last_start() -> bool {
    CRASHED.load(Ordering::Relaxed)
}

/// What a program built with plugins does before anything else: registers each, unless it was
/// started with `--safe-start`, and says on the console which could not be. The generated `main`
/// of an editor or player with plugins calls it.
pub fn start(plugins: Vec<(Plugin, &'static str)>) {
    if safe_start() || std::env::args().any(|a| a == "--safe-start") {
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
