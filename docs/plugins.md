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
   - *An exported desktop game always builds the plugin in*: export builds the player from source
     with every plugin the project turns on compiled into it, natively. A desktop game never pays
     for the sandbox, and games with plugins do not use the prebuilt desktop players.
   - *A web game runs each plugin as the editor does* (changed 2026-12-17): an isolated plugin's
     WebAssembly goes in the game's pack and runs in the same sandbox in the browser, with the
     prebuilt web player and no build; built-in plugins are compiled into a web player of the
     game's own (the whole player is WebAssembly there). A project that wants full speed on the web
     runs its plugins built in.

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
modules' sets at start. The Splines module's nodes are the first to come this way. Every domain has
a compile hook for added kinds: visual scripts (`bayleaf_script::visual::KindStep`, WebAssembly
text), materials (`bayleaf_render::material::KindStep`, WGSL expressions), animation states
(`bayleaf_animation::states::KindStep`, motions and conditions) and behaviour trees
(`bayleaf_behaviour::KindStep`, tasks and values), each through its domain's `KindCompiler`.
Plugins' kinds come through the plugin API (see "Making a plugin"), with the plugin's id as owner.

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
  "format": "bayleaf.plugin", "manifest": 2,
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
  (reading the project's files), `writeProjectFiles` (writing them), `network` (web requests,
  with the `hosts` it asks for, if it names them; see "The network"), `components` (other
  modules' components by key, read and changed).
- Manifest version 2 added `nodes`, `importers` and `writeProjectFiles`, version 3 a tool's
  `surface`, version 4 a node kind's `upgrades` and the network's `hosts`, version 5 `claims`
  (below), version 6 the `list`, `pair` and `numbers` field types, version 7 a file field's
  `files`; older manifests still read.
- Each component's `fields` describe its values: `type` is `number`, `whole`, `bool`, `text`,
  `choice` (with `choices`), `vector` (three numbers), `color` (four, 0 to 1), `object` (an
  object's id) or `file` (a path in the project); `min` and `max` clamp numbers. The editor shows,
  checks, saves and undoes the component from these alone, so its values must match the crate's
  type field by field.
- Three more types hold what a terrain's components do (manifest version 6): `pair` is two
  numbers (`ordered`: the first never more than the second, as a smallest and largest size);
  `list` is records, each a map of the list's own `fields` (which hold no lists), with `fewest`
  and `most` records (at most 256); `numbers` is a long list of numbers, or with `width` of
  entries that many numbers each (`[layer, x, y, z, turn, scale]` is 6), at most `most` entries
  and 2,000,000 numbers in all. A value outside the counts, or with an entry of the wrong width,
  is refused with the reason, not cut; numbers are clamped to `min` and `max` as a number field's
  are, and a record saved before a field was added reads with that field's default. The
  Inspector edits each record's fields, with Add Record and Remove, and shows a `numbers` field
  by its count: tools and commands change it. `plugins/spinner`'s Spin Plan has one of each.
- A `file` field's `files` names the kinds of file it takes, by extension without the dot
  (`["heights"]`, `["png", "jpg"]`; manifest version 7): the Inspector picks it from the project's
  files of those kinds (a field without them offers every file), and a file of another kind is
  refused with the reason. A field of graphs only (`bmaterial`, `bscript`, `banim`, `bbehaviour`)
  has Edit at the end of its row, which opens the chosen one in the graph editor (in a card that
  shows the component's fields; a field row of a card the plugin describes in `ui` has no Edit
  yet).
  `plugins/ground`'s patch takes a `.heights` map and a `.bmaterial` to be drawn with.

**Graph nodes.** The manifest's `nodes` describe the plugin's node kinds as data, so graphs open,
keep and edit them without its code: each has a `domain` (`material`, `script`, `animation`,
`behaviour`), a `name` (its kind in graph files is the plugin's id, a dot and the name:
`example.spinner.pulse`), `label`, `category`, `description`, `inputs` and `outputs` (`name`,
`label`, `type`, an input's `default`), `settings` (`name`, `label`, `type`: `number`, `color`,
`vector`, `text`, `name` or `choice`; `default`, `min` and `max`, `unit`, `choices`, `files`),
`search` words, a `version` and its `upgrades`. How each compiles is the plugin's code: `.node("pulse",
Compile::material().value("value", "..."))`. A compile step is the domain's own code with places
for the node's inputs and settings, which the engine fills in when it compiles a graph:

- materials: a WGSL expression for each output, `{in:pin}` (`{in:pin.x}` for one part of a vector),
  `{setting:name}` and `{time}`; one expression, without statements, braces or comments;
- visual scripts: WebAssembly text for each output (a vector's as three pieces) and, for an action
  (a `run` flow input and a `then` flow output), its instructions; `{in:pin}` (a vector by its
  parts), `{setting:name}` (a choice as its place in the list); instructions only, no declarations;
- animation states: the motion (`{"clip", "speed", "looping"}`, `{"mix": [[motion, at]], "by"}`,
  `{"layer": {...}}` or `"{in:pin}"`) or condition (`{"compare": [amount, test, amount]}`, `and`,
  `or`, `not`, `true`, `"{in:pin}"`; an amount is a number, `seconds`, `runs`, `{in:pin}` or
  `{setting:name}`) it gives;
- behaviour trees: a task (`wait`, `moveTo`, `lookAt`, `setValue`, `sendEvent`) for a kind with a
  `parent` input, or a value (`distance`, `compare`, `and`, `or`, `not`, `positionOf`,
  `thisObject`, nested as needed) for one with outputs named as the value gives them.

The engine checks each step against its kind when the plugin loads (every output given, places
naming its inputs and settings, code that stays inside the node) and refuses a plugin whose steps do
not fit. Steps are data the plugin's code gives when loaded, not code run while a graph compiles: a
plugin's nodes compile the same isolated and built in, without the sandbox in the middle of a
compile. Every plugin the project lists registers its kinds, on or not, so graphs with them open;
the kinds of one that does not run are kept, reported and listed as off, and not added (as a
module's). A graph holding kinds of a plugin the project does not list does not open.

**Changing a node kind.** A kind's `version` (from 1) is kept on its nodes, and nodes of a newer
version than the plugin's are refused. When a kind changes, its `upgrades` say how a node made at an
older version is brought up to date, one step for each version that needs one, as data like the
rest of the description, so a graph is upgraded when it is read (opened, compiled, drawn), whether
the plugin runs or not, the same isolated and built in:

```json
{ "domain": "material", "name": "pulse", "version": 2, "...": "...",
  "upgrades": [{ "to": 2, "rename": { "floor": "low", "peak": "high" }, "scale": { "low": 0.01, "high": 0.01 } }] }
```

A step changes the node's values (its settings and the values of inputs without a link), in this
order: `rename` (old name to new), `remove` (names), `replace` (a text or choice's old text to the
new, by name), `scale` (a number, or each part of a vector or colour, multiplied), `fill` (a value
where the node keeps none, so older nodes keep working as they did when a new setting's default
would change them) and `set` (a value whatever the node kept). A node at version 1 of a kind at
version 3 takes the step to 2, then the step to 3. When the manifest is read, the engine checks
that the steps go up in order, from 2 to the kind's version, that each makes 1 to 64 changes, and
that what the last one gives is a setting or an input of the kind as it is now; the graph then
checks the values as it checks any node's. Links keep their pins: a kind keeps its pins' names
across versions (add a pin rather than rename one), and a step does not run code.

**Importers.** The manifest's `importers` describe the plugin's importers: `name`, `label`,
`extensions` (lower case, without the dot), `description` and `settings` (fields, as a
component's). The code gives each with `.importer("spins", import_spins)`, a
`fn(&mut Ctx, &Import) -> Result<Value, String>`. `asset.import` (and dropping files on the editor or
the Project panel) brings a file of such an extension in: it is copied in as other files are, its
import settings are kept beside it (`<file>.bimport`, in its `plugin` section with the files the
import made), and the importer reads it (`Import::source`, always readable to it) and writes what it
makes with `Ctx::write_file`. `asset.importSettings.get` and `.set` read and change the settings,
checked against the importer's fields; setting them imports the file again.

**Writing files.** `reach.writeProjectFiles` asks to write the project's files; once granted
(`grant: {writeProjectFiles: true}`), `Ctx::write_file(path, bytes)` writes one, from the project
folder, making its folders, for importers, commands and systems alike. Every write is checked as a
command's are (inside the project, and inside the write roots of an agent's request), never into a
hidden file or folder or over the project file, and is logged. A command that changes the scene
(an undo step, a tool's press and drag among them) keeps each file it writes as it was, the first
time it writes it, and its undo step puts them back with the scene's edits: undo writes the old
bytes again, or takes away a file the command made, and redo writes the new ones; a command that
fails puts them back at once. A file over 64 MB cannot be kept, so a command does not write over
one. Writes in play mode, by systems, importers and commands that change nothing are not undone;
the files undo put back count in the undo history's bytes, and the plugins' geometry is made again
after them, as it may be made from those files. Files are bytes both ways, so binary data (a height map, say) is read with
`read_file` and written with `write_file` as text is, up to 64 MB a file; `plugins/ground` keeps its
heights as 16-bit numbers in a file of its own.

**Files kept until saving.** `Ctx::keep_file(path, bytes)` (API 0.1.5) keeps a file in memory
instead, as Terrain keeps the height maps its brushes change: the same grant and checks as
`write_file`, but nothing is written until the scene is saved (`scene.save`, `scene.saveAs`), or
the prefab open on its own with `prefab.save`; opening a scene, a new one or the same one again,
drops what was kept unsaved, as `prefab.close` with `discard` drops what the prefab edit kept. The
plugin's reads, its geometry's and its systems' among them, see the kept bytes. Only a command that
changes the scene keeps files, outside play mode; its undo step holds each file it kept as it was
before (kept, or as on disk), so undo and redo put it back kept, and a stroke's later calls (the
editor's merged gesture, `execute_merging` with one key) add only the files they keep for the first
time, as a brush over the tiles beside each other does. A failed command's kept files go back at
once. A file kept unsaved is not also written with `write_file` until it is saved (refused, with the
reason), and plugins keep at most 1 GB unsaved at once. `plugins/ground`'s Sculpt Ground raises every
patch its points reach and keeps their maps this way. A kept file another program then writes is
listed by `edit.changedOnDisk` (kind `pluginFile`), and saving refuses to write over it unless forced
(`docs/automation.md`, "Files changed on disk"); Reload from Disk lets go of the kept copy.

**The network.** `reach.network` asks to make web requests (HTTP and HTTPS), and `reach.hosts` may
name the hosts the plugin needs. The person grants it with `grant: {network: true, hosts: [...]}`
(Project Settings > Modules > Plugins: The network (to the hosts listed), and Hosts): requests
go only to the hosts the project lists for it, as `api.example.com` (its usual port),
`api.example.com:8443` (that port) or `*.example.com` (its subdomains), and only to those the
manifest names when it names any; none listed, every request is refused, saying so. The code asks
with `ctx.fetch(&net::Request::get(url).header("accept", "application/json"))` (or `post`,
`method`, `body`) and gets a `net::Response` (`status`, `headers`, `body`, `text()`), or why not:
not granted, a host the project does not list, an address that is not `http://` or `https://`
(no user name or password in it, no IPv6 address yet), a header the client sets itself (`Host`,
`Content-Length` and such), a body over 16 MB or an answer over 32 MB. The engine checks it all
the same way isolated and built in, as the call goes through the API; a built-in plugin's own
crates could still reach the network, which is why built in asks for trust. Redirects are not
followed (the answer comes back with its `location`), so a request never ends at a host the
project does not list; a request takes at most 30 seconds. Each request is noted in the plugin's
log by its method and address without the query, so what a query carries (a key, say) does not go
into the log; keys belong in the project's settings or the person's own files, never in the
plugin's code.

Commands and importers reach the network; systems and geometry do not, as a frame would wait for
the answer, and a game (desktop or web) has no part that can wait for it, so a game's plugins do not
reach the network: exporting a game with a plugin granted the network says so. The requests are
made by the engine's `network` feature (ureq over rustls with the Mozilla roots, no system TLS
library),
which the editor and the command line have; `project.plugins` says in `network` whether this
program can make them.

**The code.** Each component is a `serde` type with `Default` that implements
`bayleaf_plugin_api::Component` (`const NAME: &str = "spin"`). A system is a `fn(&mut Ctx)` run each
step of play; a command is a `fn(&mut Ctx, &Value) -> Result<Value, String>`. `Ctx` gives the
step's `delta()` and `time()`, `each::<C>` and `each_moving::<C>` (each component in place, with
its object's transform), `get`, `get_mut`, `add`, `remove`, `transform`, `set_transform`, `other`
and `set_other` (granted components), `read_file` (granted project files), `spawn`, `despawn` and
`rebuild` (below) and `log`. The crate
ends with `bayleaf_plugin_api::export!(plugin);`, where `plugin()` returns
`Plugin::new("example.spinner").component::<Spin>().system("spin", spin).command(...)`.

The same code runs both ways. Built in, `Ctx` reaches the ECS world directly. Isolated, the engine
sends the objects with the plugin's components (and their transforms and the granted components)
into the sandbox, and applies what changed. A command runs on a copy either way and its changes go
through the scene's edits, so it is one undo step; a system's changes in play mode are not recorded.
Test a plugin both ways, as `crates/engine/tests/it` does for the examples.

**Making and taking away objects.** `ctx.spawn(NewObject::named("Rock").under(parent).at(transform)
.with(rock).with_other("light", value))` makes an object with a name, a parent (or none, at the top),
a transform, the plugin's own components (checked against their fields) and granted others'
components. It answers the object's id at once, from ids the engine gives each call, so the call can
place children under it; the object is made when the call ends. `ctx.despawn(object)` takes an
object (and its children) away when the call ends; a plugin takes away only objects with one of its
components. A command's objects, made and taken away, are one undo step with the rest of its
changes; a command that says it changes nothing may do neither. At most 10,000 objects a call; names
of 200 characters at most, without control characters.

**Geometry.** `.geometry::<Patch>(patch_geometry)` makes geometry for each object with the
component: a `fn(&mut Ctx, Object) -> Result<Geometry, String>` giving a `geometry::Mesh`
(`positions`, `normals` and `uvs`, which may be left empty, `indices`, a `material` path in the
project, `color`, `metallic`, `roughness`), which the Scene view, the Game view, `scene.render` and
games draw as they draw models (the render extract takes it through its asset source, so it stays
apart from the GPU), and a `geometry::Collider`, which physics (the 3D Physics module) uses in place
of the object's own Collider as a fixed body: `Heights` (a grid of `samples` by `samples` heights,
0 to 1, rows along Z, centred on the object, `size` across, tall and deep, with `holes` by cell),
`Triangles`, or `Uprights` (API 0.1.7): upright cylinders, each standing on its `foot` in the
object's space, `radius` wide and `height` tall, many for one object (the trunks and stones a
terrain scatters); an object may have them from one of its plugin components and ground from
another. A playing world takes 50,000 upright colliders in all, Terrains' scattered things first;
an object whose uprights do not fit in what is left has none. The engine checks what it gives
(counts, indices in range, finite numbers; at most 524,288 vertices, 1,025 samples a side and
50,000 uprights) and asks again only when the component's value changes,
the plugin is loaded again, or a call asks with `ctx.rebuild(object)` (after writing the files the
geometry is made from). It asks after each command and step of play, the same way isolated and built
in; making geometry may change nothing. A collider made for an object that joins the scene while
it plays (a scene added with `play.scene.load`, a streamed area's tiles) is used from the next step,
as those there at the start are; one made again during play for an object already there is used
from the next play. Navigation bakes the ground of plugins' colliders too (`navigation.bake`, and
an area baked for play or a path), height fields, triangles and uprights alike.
`plugins/ground`'s Ground Posts (Plant Posts, `example.ground.post`) stand on a patch as uprights.
`plugin.geometry {id?}` lists what was made for each object and why not, where it was not.

**Where the pointer meets the surface.** A tool with `"surface": true` gets a `surface` in its
events: the `point` where the ray meets the triangles of what is drawn (models, basic shapes,
terrains and plugins' meshes), the `normal` there and the `object`, so a brush can follow ground
and face the way it does. The editor finds it from the frame it drew; `plugin.tool.apply` and
`plugin.tool.hover` take one as `surface` or find it from the ray.

**In a project.** Project Settings > Modules > Plugins (or the commands): add the folder
(`project.plugin.add {path}`), turn it on (`project.plugin.set {id, on: true}`), grant what it asks
(`grant`), choose how it runs (`mode: isolated` or `builtin`; built in needs `trust: true` and
licences on the list games may ship). Isolated, build it with Build (`project.plugin.build`, into the
project's `.build/plugins`; needs Rust and `rustup target add wasm32-unknown-unknown`); it reloads
when built again. `project.plugins` lists them, whether each runs and why not. Its commands are
listed and run like the engine's, so the command line and agents (MCP) reach them as they are.

**Editor parts** (`"ui"` in the manifest; types in `bayleaf_plugin_api::ui`). A plugin describes
Inspector cards, panels and Scene view tools as rows; the editor draws them with its own controls,
theme and keyboard use, and shows the plugin's words as it gives them. A row is a `heading`, `help`,
a `field` (a component field's or a panel field's editor, by the field's description), a `value` or
a `list` read from the part's refresh command by a dotted path (`from: "objects"`, `"a.b.0"`), a
`button` that runs one of the plugin's commands with fixed `params`, or a `section` of rows (three
deep at most).

```json
"ui": {
  "cards": [{ "component": "spin", "refresh": "describe", "rows": [
    { "row": "field", "field": "speed", "label": "Speed" },
    { "row": "value", "label": "Turns", "from": "turns" },
    { "row": "button", "label": "Reverse", "command": "reverse" } ] }],
  "panels": [{ "name": "spinners", "title": "Spinners", "refresh": "list",
    "fields": [{ "name": "speed", "type": "number", "default": 90 }],
    "rows": [{ "row": "list", "label": "Objects", "from": "objects", "empty": "No spinners" },
             { "row": "button", "label": "Set Every Speed", "command": "setAll" }] }],
  "tools": [{ "name": "give", "label": "Give Spin", "icon": "spin", "command": "give", "hover": true,
    "options": [{ "name": "speed", "type": "number", "default": 90 }],
    "rows": [{ "row": "field", "field": "speed" }] }]
}
```

- A **card** takes the place of its component's field list in the Inspector. Its refresh command
  gets `{id}`; a button's command gets `{id}` and its `params`.
- A **panel** is listed in the Window menu by its title and docks beside the Inspector. Its own
  `fields` (kept by the editor) are sent to its refresh command and, merged into each button's
  `params`, to its buttons. A list's items are `{text, object?, detail?}`; one that names an object
  selects it.
- A **tool** is on the Scene view's palette (outside play, and only while the selected object has
  its `component`, when it names one), with an `icon` from the editor's set (`ui::ICONS`: `move`,
  `rotate`, `scale`, `bounds`, `collider`, `paint`, `erase`, `pick`, `sculpt`, `paintGround`,
  `spline`, `scatter`, `brush`, `place`, `spin`) and its `options` beside the palette. Its command
  gets a `ui::ToolEvent` (`ToolEvent::of(params)`): `phase` (`press`, `drag`, `release`, and `hover`
  for a tool that asks), the `ray` under the pointer, the `hit` (the point and object it meets
  first, by the boxes and spheres objects are picked by), the `options` and the `selected` objects.
  It changes the scene through `Ctx` as any command does; in the editor a press, its drags and its
  release are one undo step, and Enter on the focused view uses the tool in the view's middle. It
  may answer `{"draw": [...]}` with the shapes scripts draw (`ui::Draw` builds them), shown while the
  tool is in use. They are the tool's handles and cursors, so like the editor's own tools' they show
  whole where a surface covers them, never fainter or dashed. A hover must change nothing.
- While the plugin does not run (an isolated one not built yet, one turned off for its failure), its
  cards still edit their fields, which are the component's own data; buttons are disabled and say
  why, and values and lists say "Not available".
- A refresh command must say it changes nothing (`changes: false`); every command a part names must
  be the plugin's. Both are checked when the plugin loads, as the rows are.

The commands are the parts, so agents and the command line do everything a part does:
`plugin.parts {plugin?}` lists them, `plugin.card.show {id, component}` and
`plugin.panel.show {plugin, panel, fields?}` give their rows filled in (a button's command id and
its full params, each field's value and description; while the plugin does not run, its `failure`,
with why in `unavailable` on each button, value and list row), and `plugin.tool.apply {plugin, tool, phase,
ray, hit?, options?, selected?}` and `plugin.tool.hover` send a tool's pointer events (without a
`hit`, the engine finds it from the ray).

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

**Exported games.** Exporting a desktop game with plugins needs native mode, which builds them into
its player, and writes `NOTICE.txt` beside the program: each plugin with its licence, then the crates
it is built from with theirs.

**Web games** run each plugin as the project runs it in the editor, and write the same `NOTICE.txt`
beside `index.html`:

- *Isolated*: its manifest and WebAssembly go in `game.pack` (in `.build/plugins`), and the web
  player loads it in the same sandbox (wasmi) as the editor, with what the person granted it; its
  file reads and writes go to the game's files, which the browser keeps as it keeps saved values.
  The prebuilt web player does this, so nothing is built; the plugin must be built (Build) and
  running in the editor, else the export says why it cannot take it.
- *Built in*: the game takes a web player of its own. The export writes a small crate around the
  web player's start (`bayleaf-player`'s `wrapped` feature) that registers the plugins first,
  with `bayleaf-plugin-api`'s `builtin` feature, so `export!` gives `bayleaf_plugin()` for
  WebAssembly too, and the player features of the modules the game uses; it builds it for
  `wasm32-unknown-unknown` (release) and has wasm-bindgen (the version in the engine's
  `Cargo.lock`) write `bayleaf_player.js` and `bayleaf_player_bg.wasm`. Each set of built-in
  plugins with those modules gets its own, kept in `~/.bayleaf/editors/web/<set>` (or under
  `BAYLEAF_EDITORS_DIR`) and used again while their source is unchanged. The first build takes
  many minutes, so it never starts unasked: `project.export.check` says in `webPlayer` whether one
  is needed and why (`needed`, `reasons`, `cannotBuild`), the Export window asks (Build Now or
  Later) and shows cargo's progress with Cancel, and `project.export` refuses until `build: true`
  asks for the build. A failure says which plugin did not compile, with cargo's last lines. It needs
  Rust, `rustup target add wasm32-unknown-unknown` and `wasm-bindgen-cli` at the engine's version;
  without them the check says so, and the plugins can run isolated instead.
- A plugin granted the network goes into the game, which says that its systems do not reach the
  network there (they do not in any game; see "The network"). A built-in plugin whose crate does
  not build for WebAssembly fails the build with cargo's reason.

**Not yet** (later parts of M17): requests from systems while a game plays (an answer that
comes in a later frame), and so the network in games and in browsers, the
Inspector's editor for a plugin import's settings (the commands set them), and a licence check of
isolated plugins that go into a game (built-in ones are checked when they are turned on), and moving
Terrain onto the API (below).

**The engine's own modules as plugins.** A plugin the engine ships as one of its modules keeps
the names it had as a module, through `claims` in its manifest (API 0.1.3, manifest version 5):

```json
"claims": { "module": "terrain", "components": ["terrain", "scatter"], "commands": ["terrain", "scatter"] }
```

- `components` are its components, by name, whose keys in scene files are their names alone
  (`terrain`, not `bayleaf.terrain.terrain`); `commands` are the prefixes its commands' ids start
  with: a command named `scatter.paint` in its code has that id, one with a plain name has the
  first prefix (`sculpt` is `terrain.sculpt`). Its editor parts name its commands as its code does.
- `module` is the engine's module it is: Project Settings > Modules (the project's `modules`, or
  `project.modules.set`) turns it on and off, not its list of plugins; `project.plugins` lists it
  with its `module`, and `project.plugin.set` and `.remove` refuse it, pointing to the modules. With
  the module off, its components are kept as written and reported, and its commands refused, as a
  module's are.
- Only the engine says who may claim what: a plugin it ships, built into the program and named by
  it (`builtin::Shipped`; `bayleaf.terrain` is named for the move, and a program that compiles in a
  module of its own names it with `builtin::name_shipped` before registering it). Registering a
  plugin whose claims the engine does not name, or that claims more, a key the scene's own types or
  another built-in plugin have, or a command prefix the engine's commands use, is refused with the
  reason. A plugin a project adds from its folder never may claim, isolated or built in: its
  manifest is refused, saying so.
- Games cannot carry such a plugin yet (see below): exporting a project with one on says so.

**Terrain on the API** (decision 1's test, not done yet). `plugins/ground` shows the pieces the API
has for it: binary height maps a plugin reads and writes (and undo puts back), meshes the views
draw, height-field and triangle colliders, a tool told where the pointer meets the surface, and
objects made and taken away. Moving `crates/terrain` and its engine and editor parts onto the API
with no change in what they do still needs these, each to be added to the API first:

- *Its own keys and ids* (done: `claims`, above). A plugin the engine ships keeps `terrain` and
  `scatter` as keys and `terrain.*` and `scatter.*` as command ids, and the project's `modules`
  (`terrain`) turns it on. Left for the move: the Terrain and Scatter types leave `bayleaf-scene`
  for the plugin, so a scene opened without the plugin (a safe start) keeps them as written
  instead of failing to read.
- *Fields* (done: `list`, `pair` and `numbers`, above). Terrain's and Scatter's `layers`, `size`, a
  layer's `scale` and `fade` and the painted things (`[layer, x, y, z, turn, scale]` each) each
  have a field type.
- *Files kept until the scene is saved* (done: `Ctx::keep_file`, above). Terrain keeps the height
  maps a brush changed in memory, saves them with the scene (and with a prefab edit, or drops them
  with one), and its stroke's later calls only add the tiles beside it they reach to the stroke's
  undo step; a plugin's kept files do the same.
- *Drawing.* Geometry comes back whole in the call's answer, and is made again whole when its
  data changes. Terrain draws chunks culled and made simpler with distance, blends its layers'
  materials by the map's weights (`render/src/splat.rs`), and draws scattered models as instances
  of their own models with far cards (`terrain/src/card.rs`), none of which a given mesh can do.
- *Physics and navigation.* Colliders for objects that join the scene during play (a streamed
  tile) reach the running physics world, and navigation bakes plugins' colliders as ground, as it
  does Terrain's, and an object's collider may be many upright cylinders, as scattered things'
  are (done: `Collider::Uprights`).
- *The editor.* The Inspector shows a plugin component's fields as they are, its records and its
  files picked from the project's files of their kinds, a material's (or another graph's) with
  Edit, which opens it in the graph editor (done: `list`, `files`); Terrain's also has a picture
  for each layer and an import. Its brushes (sculpt,
  paint, scatter) have options and a drawn circle, which plugin tools already have.
- *Games.* Prebuilt players carry Terrain as a module; a built-in plugin goes into a game only
  through a native or web build of its own, so the players would need it built in, as the editor
  would, without asking for a rebuild.

Until then Terrain stays a module of the engine, and its tests and golden files are unchanged.
