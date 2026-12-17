# Plugins

Decisions on third-party plugins (2026-12-14). `docs/modules.md` (point 7) left the plugin model
open; this file settles it. Building it is planned in `docs/roadmap.md` (M17, Third-party plugins).

A plugin is a module someone else writes: it adds components, commands, systems that run each frame,
graph nodes, importers and editor parts, and a project turns it on in Project Settings > Modules
like any of the engine's own modules.

## Decisions

1. **One API, written in Rust.** A plugin is a Rust crate written against `bayleaf-plugin-api`, a
   crate of its own with its own version (Semantic Versioning, with a deprecation period before a
   breaking change). The engine's own modules move onto the same API, so a plugin can do what they
   do; rebuilding one of them (Terrain is the first candidate) only through the API is the test that
   the API is complete.

2. **Two ways to run in the editor, one way in a game.**
   - *Isolated (WebAssembly)*: the editor builds the plugin to `.wasm` and loads it in a sandbox,
     as it does Rust scripts. No rebuild of the editor and no restart; a changed plugin reloads
     while the editor runs. Calls into the engine cross a boundary, so this is slower for systems
     that touch many objects every frame.
   - *Built in*: the editor builds a version of itself with the plugin compiled in (cargo) and
     restarts with it. The plugin then has direct access to the ECS, with no boundary, at full
     speed.
   - *An exported game always builds the plugin in*: export builds the player from source with every
     plugin the project turns on compiled into it, natively (also for the web, where the whole
     player is WebAssembly). A game never pays for the sandbox. Games with plugins do not use the
     prebuilt players.

3. **The plugin suggests, the project chooses.** A plugin's manifest says which way it should run in
   the editor (`"editor": "wasm"` or `"builtin"`; systems that update many objects each frame
   suggest built in). Project Settings > Modules lets the person change it for each plugin.

4. **Same API, no cost in the built-in version.** Built natively, the API gives direct access to
   components (iterating them, references, no copies); built to WebAssembly, the same calls go
   through host functions. Today's native scripts still call through the host functions (the
   trampoline in `crates/script/src/native.rs`); plugins need the direct path.

5. **Same results either way.** A plugin behaves the same in both builds; its tests run in both,
   as script tests run in every script mode.

6. **Editor builds are cached.** Each set of built-in plugins gets its own editor build, kept (for
   example in `~/.bayleaf/editors/<hash of the set>`), so switching between projects does not
   rebuild. Opening a project opens it in the build its set needs, building it first if there is
   none, with progress shown.

7. **Rust is needed only where it is needed.** Building a plugin in (in the editor or at export)
   needs Rust (cargo), as native export does today. Without it, built in is not offered, with the
   reason, and the plugin runs isolated; a game with plugins cannot be exported without it. Players
   of a finished game need nothing.

8. **Trust is said out loud.** A built-in plugin runs with every right the program has. Turning it
   on shows a warning that its code runs without limits and should come only from sources the
   person trusts. An isolated plugin asks in its manifest for what it may reach beyond its own
   data (project files, through `Session::allowed`; the network; other modules' components), and
   the person grants it when turning the plugin on.

9. **A broken plugin does not lock anyone out.** The editor can start without its built-in plugins
   (a safe start), says which plugin failed and why, and offers to run it isolated or turn it off.

10. **Licences.** Turning a plugin on checks its licence and its dependencies' against the list in
    craft-contrib `standards/licences.md` (`cargo xtask licences`), and an exported game's NOTICE
    names them. Plugin code is loaded from where the project names it (a path, a git repository, a
    registry later); it is not copied into this repository.

## The manifest

A plugin's folder holds its crate and `plugin.json`: its id (with its author's prefix, so it
cannot clash with the engine's modules), name, version, the `bayleaf-plugin-api` versions it
works with, the modules it needs, the way it suggests running in the editor, and what it asks to
reach when isolated. The engine refuses a plugin built for an API it does not have, saying which.

## What a plugin adds

In the order they are built:

1. Components (described by their fields, so the Inspector, undo and scene files work without
   plugin code in the editor), systems that run each frame, and commands (so the CLI and agents can
   do what the plugin's editor parts do, AA 14).
2. Graph nodes, through the node framework below.
3. Importers for file kinds.
4. Editor parts: Inspector cards, panels and Scene view tools, described as data the editor draws,
   so they follow the theme, translations and accessibility rules; a plugin never draws with egui
   itself.

## The node framework

Today each graph domain lists its node kinds in a fixed catalog (`Catalog::nodes` in
`crates/graph`), and a node's settings are edited only on its card in the Graph panel. Plugins, and
the engine's own modules, need a framework for adding nodes:

- **Node kinds registered while running.** A domain's catalog is built at start from the engine's
  kinds and those of the modules and plugins a project turns on. A node kind of a module that is off
  is kept in the graph and reported, as components are.
- **Described as data.** A kind gives its pins (name, type, default), its settings (fields with a
  type, range, choices, file kinds, the units shown), its category and search words, and how its
  pins change with its settings (today's `variant`). Its compile step for its domain (material
  shader code, a visual script instruction, a behaviour tree task) is the plugin's code.
- **The Inspector shows the selected node.** Selecting a node in the Graph panel shows its settings
  in the Inspector, drawn from the field descriptions: the same editors as components (numbers,
  colours, choices, the project file search for files), undo, mixed values when several nodes of a
  kind are selected, and a link back to the node. The card on the canvas keeps a short form of the
  settings; the Inspector has all of them. Changes go through `graph.*` commands.
- **Versions.** A kind has a version and upgrades older nodes (today's `upgrade`), so a plugin can
  change its nodes without breaking saved graphs.
- **Tested once for all.** The every-node tests (each kind compiles, survives hostile values, saves
  and reads back) run over whatever the catalog holds, plugin kinds included.

Built in 0.6.0 (`docs/graphs.md`, "Node kinds as data"): `bayleaf_graph::register` takes a `KindSet`
(domain, owning module, kinds as `NodeDef` data, and the domain's compile hook, type-erased so each
domain gives its own); `registered` builds the catalog with every set, and the engine registers its
modules' sets at start. The Splines module's nodes are the first to come this way. Only visual
scripts have a compile hook for added kinds yet (`bayleaf_script::visual::KindStep`: a value or an
action written as WebAssembly text through `KindCompiler`); materials, animation states and behaviour
trees still compile only their own kinds, so a set for them is refused until they have one. The
plugin API will wrap `register`, with a plugin's id as the owner.

## Making a plugin

What is built so far (M17 part 1): components, systems and commands, isolated or built in. The
example is `plugins/spinner` (a Spin component, a system that turns objects by it, and commands);
`cargo xtask plugins` builds the plugins in `plugins/` to WebAssembly.

**The folder.** A plugin's folder holds `plugin.json` and its crate (`Cargo.toml`, `src/lib.rs`).
The crate is a plain library depending on `bayleaf-plugin-api`, by path to the engine's source
(`crates/plugin-api`), so a game's player built with it uses the same copy of the API.

**The manifest** (`plugin.json`):

```json
{
  "format": "bayleaf.plugin", "manifest": 1,
  "id": "example.spinner", "name": "Spinner", "version": "0.1.0",
  "api": ["0.1"], "needs": [], "editor": "wasm",
  "reach": { "projectFiles": true, "components": [] },
  "components": [
    { "name": "spin", "label": "Spin", "menu": "Motion/Spin", "fields": [
      { "name": "speed", "type": "number", "default": 90, "min": -1440, "max": 1440 },
      { "name": "axis", "type": "choice", "choices": ["x", "y", "z"], "default": "y" }
    ] }
  ]
}
```

- `id` is the author's prefix and the plugin's name (`author.plugin`, each a lowercase letter then
  letters and digits). A component's key in scene files is the id, a dot and its name
  (`example.spinner.spin`); a command's id is the id, a dot and its name (`example.spinner.count`).
- `api` lists the `bayleaf-plugin-api` versions it works with: `"0.1"` takes every 0.1.x, `"0.1.2"`
  0.1.2 and later 0.1.x, `"1"` every 1.x. A plugin for another API is refused, saying which.
- `needs` names modules (`docs/modules.md`) that must be on; `editor` is `wasm` or `builtin`, the
  way it suggests running in the editor.
- `reach` is what it asks to reach when isolated beyond its own components: `projectFiles`
  (reading the project's files), `components` (other modules' components by key, read and
  changed). `network` is accepted but nothing reaches the network yet.
- Each component's `fields` describe its values: `type` is `number`, `whole`, `bool`, `text`,
  `choice` (with `choices`), `vector` (three numbers), `color` (four, 0 to 1), `object` (an
  object's id) or `file` (a path in the project); `min` and `max` clamp numbers. The editor shows,
  checks, saves and undoes the component from these alone, so its values must match the crate's
  type field by field.

**The code.** Each component is a `serde` type with `Default` that implements
`bayleaf_plugin_api::Component` (`const NAME: &str = "spin"`). A system is a `fn(&mut Ctx)` run each
step of play; a command is a `fn(&mut Ctx, &Value) -> Result<Value, String>`. `Ctx` gives the
step's `delta()` and `time()`, `each::<C>` and `each_moving::<C>` (each component in place, with
its object's transform), `get`, `get_mut`, `add`, `remove`, `transform`, `set_transform`, `other`
and `set_other` (granted components), `read_file` (granted project files) and `log`. The crate
ends with `bayleaf_plugin_api::export!(plugin);`, where `plugin()` returns
`Plugin::new("example.spinner").component::<Spin>().system("spin", spin).command(...)`.

The same code runs both ways. Built in, `Ctx` reaches the ECS world directly. Isolated, the engine
sends the objects with the plugin's components (and their transforms and the granted components)
into the sandbox, and applies what changed. A command runs on a copy either way and its changes go
through the scene's edits, so it is one undo step; a system's changes in play mode are not recorded.
Test a plugin both ways, as `crates/engine/tests/it` does for the example.

**In a project.** Project Settings > Modules > Plugins (or the commands): add the folder
(`project.plugin.add {path}`), turn it on (`project.plugin.set {id, on: true}`), grant what it asks
(`grant`), choose how it runs (`mode: isolated` or `builtin`; built in needs `trust: true` and
licences on the list games may ship). Isolated, build it with Build (`project.plugin.build`, into the
project's `.build/plugins`; needs Rust and `rustup target add wasm32-unknown-unknown`); it reloads
when built again. `project.plugins` lists them, whether each runs and why not. Its commands are
listed and run like the engine's, so the command line and agents (MCP) reach them as they are.

**Built in: the editor rebuilds itself.** When the plugins a project runs built in need an editor
build other than the one running (the project opened in another editor, a built-in plugin turned
on or off or changed to built in, its version or source changed, a safe start), the editor says
why and asks: Rebuild Now, or Later, the plugins not running meanwhile (or running their old code,
when only their source changed). It never rebuilds unasked. A yes builds an editor with those
plugins (cargo, half the processors) in `~/.bayleaf/editors/<set>` (`BAYLEAF_EDITORS_DIR` names
another folder), where it is kept for that set and used again with no build while its plugins'
source is unchanged; a notice shows how far cargo is, with Cancel, and the editor stays in use.
Built, the editor asks to restart: it ends, asking about unsaved changes first, and starts that
build with the same scene or project open (and the same control channel for agents). A failed
build says which plugin did not compile and why, with cargo's last lines, and offers to run it
isolated or turn it off. Without Rust (cargo) built in is not offered, with the reason. An editor
whose last start did not finish starts safely by itself and offers Start as Usual; a plugin-less
editor offers to start such a build safely (`bayleaf --safe-start` does the same by hand). Agents
and the command line do the same with `project.plugins.editorStatus` (whether a rebuild or restart
is needed and why, the build's progress and result), `project.plugins.rebuild` (`wait: true` for
the command line), `project.plugins.rebuildCancel` and `project.plugins.restart`; nothing restarts
without that last command, and only the editor restarts itself. `project.plugins.buildEditor`
still writes (and with `build: true` builds) the workspace without the rest.

**Exported games.** Exporting a game with plugins needs native mode, which builds them into its
player, and writes `NOTICE.txt` beside the program: each plugin with its licence, then the crates it
is built from with theirs. Web games cannot have plugins yet: the web player is prebuilt, and
building it with plugins compiled in (for WebAssembly, then wasm-bindgen) is not done.

**Not yet** (later parts of M17): graph nodes, importers, editor parts, the network, writing project
files, and web games with plugins. What Terrain needs before it can move onto the API: its brushes and Scene view tools (editor
parts), its height maps as files a plugin writes, drawing (the render extract has no hook for a
plugin's meshes), colliders for physics, and its graph nodes.
