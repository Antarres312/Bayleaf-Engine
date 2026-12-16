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
