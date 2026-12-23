# Automation

Every action in Bayleaf Engine is a registered command (`scene.object.create`, `scene.saveAs`,
`play.start`, …). The editor's panels, `bayleaf-cli` and AI agents all run the same commands, so an
agent can do everything a person can do in the editor. `bayleaf-cli commands` prints the full list
with each command's parameters.

There are two ways for an agent to work:

| Mode | What the agent drives | Start it with |
|---|---|---|
| Headless | a session of its own, no window | `bayleaf-cli mcp …` |
| Editor | a running editor, which you watch | `bayleaf --control <PORT> …`, then `bayleaf-cli mcp --bridge …` |

## Allowed folders

An agent may only read and write files inside the folders you name. Both kinds of folder are
required; without them the agent entry point refuses to start.

- `--automation-read-root <DIR>`: a folder the agent may read. Repeat for more.
- `--automation-write-root <DIR>`: a folder the agent may write and read. Repeat for more.

Relative paths that name the project's files (`scene.open`, `scene.saveAs`, `graph.open`,
`graph.save`, `timeline.open`, `timeline.save`, the `merge.*` files, prefabs and assets) start at
the open project's folder, or at the open scene's folder when it belongs to no project; other
relative paths (a `scene.render` picture, an export folder), and every one while neither is open,
start at the first write root. Either way they are checked as below. Paths are resolved before the check, so
`..` and symbolic links cannot reach outside. A refused command fails with a message that names the
path and the allowed folders, and nothing is written. While playing, `audio.playing` lists the sounds playing, and `audio.play` and `audio.stop` play
or stop an object's Audio Source; agents' sessions play them silently, in time. `stream.areas` lists the
Streamed Areas with their state (away, waiting, reading, here or failed), and `stream.wait` waits until none is
being read, so an agent can step play and know what is there; `pack.status` tells how the game's content packs stand (unloaded, loading, loaded or failed, how far, and what holds each) and which scene loads wait for their packs, `pack.load` and `pack.unload` load a pack ahead and let it go (refused, naming the scene, while a loaded scene uses it; a pack held by hand itself and through a pack loaded by hand that builds on it stays until both let go, `heldThrough` naming those packs), and `pack.wait` waits until packs being read have arrived and starts the scenes that waited for them; packs load only in an exported game and with `play.packsAsExported` on, where Play reads only what the packs loaded hold and the console names a file asked for from a pack not loaded with the packs holding it; `stream.split` (not while playing) cuts the
open scene into Streamed Areas and writes their scene files, which must be inside the write roots. While playing, `play.scene.load` (`{path, additive}`), `play.scene.unload` and `play.scene.list`
load scenes in place of the playing one or on top of it, as scripts can; the scene file and its
scripts must be inside the readable folders. Scripts that `play.start` would load must also
be inside a readable folder. `play.start` takes `{scripts?}`: `interpreted` (the default) or
`compiled` (machine code, in programs built with the `compiled-scripts` feature, as the player is);
a program without it interprets them and says so in the console. Its result names the `runtime` used.
Save games live in the project's `saves/slots/<name>.bsave`: `save.slot.list` lists them (at any time,
from a readable folder), `save.slot.save` (`{name, label?, picture?}`) and `save.slot.load`
(`{name, keepScene?}`) save and load the playing game, and `save.slot.delete` (`{name}`) deletes one.
Saving and deleting need `saves/slots` inside a write root; a slot name that is not 1 to 64 letters,
digits, spaces, `-`, `_` and `.` (so no `/`, `\` or `..`) is refused before any file is touched.
Players' own bindings for the project's Input Map, and for each object's own Input Map file, live in the project's `saves/input.json`:
`input.bindings` lists each action's bindings now (with readable names, the Input Map's defaults and the
actions of its map that share a binding), `input.bindings.set` (`{action, bindings}`) and
`input.bindings.reset` (`{action?}`) change them as a player would (at once while playing) and keep them (each also takes `object`, for that object's own Input Map),
which needs `saves` inside a write root; while playing, `input.bindings.listen` (`{action, slot?}` or
`{cancel: true}`) waits for the next input pressed, as a game's rebinding menu does. `play.input` takes
fingers (`touches: [{id, x, y}]`; fingers not listed lift, and the steps tell the gestures), on-screen
controls held (`screen: {name: {x, y, pressed}}`) and whether the gamepad can vibrate (`padVibrates`);
`input.state` tells the fingers, this step's gestures and the last vibration the game asked for.
While playing, `cutscene.play`, `cutscene.stop`, `cutscene.pause`, `cutscene.seek`, `cutscene.skip` and
`cutscene.status` drive a Cutscene Player; its cutscene file must be inside the readable folders, or it
does not play and the command says why. The `cutscene.track.*` and `cutscene.key.*` edits change the open
cutscene in memory; `timeline.save` writes it, inside the write roots.

The limits apply only to the agent's requests: in the editor, your own commands are not limited.

## Headless MCP server

```
bayleaf-cli mcp --automation-read-root examples/demo --automation-write-root out [--scene examples/demo/demo.bscene]
```

The server speaks the Model Context Protocol over stdio (JSON-RPC 2.0, one message per line). Each
command is one tool, named with `_` for `.` (`scene_object_create`). Commands that change nothing
are marked read-only. A failed command returns a tool result with `isError: true` and the reason.

`scene.component.set` (`{id, component, value, add?}`) sets a component the object has; with
`add: true` it adds one the object lacks first, set to `value`, in the same undo step (a value that
does not fit adds nothing). Without `add` a missing component is an error, so a set aimed at the
wrong object does not quietly give it a component. `scene.component.get` (`{id, component}`) reads
one component back as `{value}`, its fields as `scene.component.set` takes them, so an agent need not
read the whole object with `scene.object.inspect`; it fails, saying which, for an object the scene
lacks, a component type there is none of, or a component the object does not have.

A scene's path given with no project open (`--scene`, or `scene.open` before any project) may be
relative to the folder the program runs in, as `bayleaf-cli batch steps.json --scene
scenes/lab.bscene` from the project folder: the scene belongs to the nearest folder above it with a
`.bproject` file either way, and the files it names (materials, lighting, baked light) are read
from, and baked into, that project folder, as when the editor opens it. With a project open,
relative paths start at the project folder, as above.

Merging scenes and prefabs and mending their conflicts are commands too (`merge.files`,
`merge.conflicts`, `merge.resolve`; `docs/version-control.md`), so an agent can finish a merge.

### Resources

The server also offers resources, which a client can read and subscribe to:

| URI | Type | What it shows |
|---|---|---|
| `bayleaf://scene` | JSON | the open scene: every object and component (`scene.document`) |
| `bayleaf://scene/render` | PNG | the scene from its first camera, or framing every object, 640 × 360 |
| `bayleaf://graph` | JSON | the graph in use (of those open, each in a tab), its file and its problems |
| `bayleaf://play` | JSON | play mode: running or not, time, script errors |

After `resources/subscribe`, the server sends `notifications/resources/updated` when the resource
changes: after each request, and every half second while none arrives. That includes changes you
make in the editor in bridge mode. `scene.render` without a `path` returns the picture as base64 PNG
(`{png}`, at most 2048 pixels on a side); with a path it writes the file as before. The picture holds
what the Game view shows: the particles, the interfaces standing in the world and those over the screen
(painted by `bayleaf-cli` and the editor; a program without the editor's layer leaves them out and says
so in `warnings`). `time` picks the moment, in seconds: the particles are run up to it from the start
(scripts and physics do not run); while the game plays it defaults to the game's moment and its own
particles, and the images and models it reads are kept from one picture to the next as a game's view
keeps them, within the project's memory budgets (`settings.game.memory`): each picture counts as a frame,
what it draws stays, and those drawn longest ago go first; `pack.status`'s `memory` says what is kept. An orthographic camera with `pixelsPerUnit` (image pixels per scene unit, 0 for none) shows each image
pixel as a whole number of the picture's pixels and stands on whole pixels, as in the Game view and the player.
`mode` draws the shapes as the Scene view's view palette does: `lit` (the default), `unlit`,
`wireframe`, `litWireframe`, `normals` or `lighting` (only the light, on plain grey); all but the
lit ones leave post-processing out, as the palette's do. `view` draws through a Scene view camera
the scene keeps by name in place of a camera object. `width` and `height` are the game's screen, as
the Game view's Size menu sets it in the editor: the camera's view and the interfaces over the
screen lay out at that size (an interface point a pixel), so a picture at `{"width": 390, "height":
844}` shows what the menu's upright phone shows. The menu itself has no command; it is how the
editor shows the game, kept with its layout.

`overlays: true` draws, over the picture, every physics shape's lines and every point and spot
light's reach (a point light's three rings, a spot's cone), as the Scene view draws a selected
object's: where a surface covers a line, that part is drawn in the same colour at 35% of its
opacity and dashed, as in the Scene view, so a picture shows what is behind what. The result says
how many parts of the lines showed each way, `{overlays: {seen, hidden}}`. The picture's own
colours stand in for the editor's theme: green for physics shapes, orange for triggers, yellow for
lights. In the Scene view every overlay has the two looks: collider wires, camera lines, lights'
reach, area boxes, navigation, splines, skeletons, the tools' outlines and grips, script drawings
(their text excepted, so it stays readable), icons (hollow and fainter behind a surface) and the
move, turn and resize handles (the one held or under the pointer always whole, and the middle dot,
inside the object, always as seen). The view tests a line against a small picture of the depth the
GPU drew, read back a frame or so late and kept with the camera it was drawn from; a line lying on a
surface counts as seen.

What scripts draw (`docs/script-abi.md`, Drawing) is not in `scene.render`'s picture, as it is not
in the game's; `scene.drawings` (`{id?, selected?}`) gives it as numbers, as the Scene view draws it
now: `{drawings: [{object, name, script, kind, ..., color, style}]}`, each shape with its object's id and
name, the script's name, its `kind` and that kind's points and sizes in world space (`line` {from,
to}, `ray` {from, direction}, `arrow` {from, to}, `wireBox` {center, size}, `wireSphere` {center,
radius}, `wireCircle` {center, normal, radius}, `point` {at, size}, `text` {at, text}), its colour
(red, green, blue, opacity, 0 to 1) and, for every kind but `text`, which always shows whole, its line
`style`: `dashedWhenHidden`, `solid` or `dashed` (how the Scene view draws it where a surface covers
it, `docs/script-abi.md`, Drawing). It runs the drawing events, as the Scene view does each frame:
outside play the scripts with drawing events run them without starting (the headless server too,
so an agent sees them without the editor), and while playing it gives what the last step drew as
well. `id` keeps one object's shapes; `selected` lists the objects that count as selected, whose
On Draw Selected events run too. Scripts whose modules are outside the read roots are left out. It
changes nothing, records no undo step and is refused, with a reason, where drawings are off (a
game). A script past the limit, and a script that stops, are said in `engine.console` once.

The undo history: `edit.undo` and `edit.redo` go back and forward a step, and `edit.history` lists
the steps, `{undo: [...], redo: [...], bytes, budgetBytes, maxSteps}`, the oldest step to undo
first and the next to redo first, each `{command, kind, bytes}` (`kind` is `scene`, `graph`,
`timeline`, `terrain` or `file`, a project file a command wrote at once, such as a material
variant's, which undo puts back; a scene step also says how many `objects` it holds). A scene step keeps
only the objects its command touched, so its `bytes` follow the edit, not the scene's size.

Placing and saved views: `scene.object.align {ids, axis, to}` moves objects along `x`, `y` or `z`
so the boxes around their shapes (children included) share the lowest side (`min`), middle
(`center`) or highest side (`max`) of the box around them all, and `scene.object.spread {ids,
axis}` leaves equal gaps between three or more, the first and last staying; each is one undo step,
and an object inside another listed one moves with it. `scene.view.save {name, target, yaw,
pitch, distance, flat?}` keeps a Scene view camera with the scene (in its settings, so saving the
scene keeps it), replacing one of the same name; `scene.view.list` gives them in order (the
editor's Ctrl+1 to Ctrl+9 go to the first nine) and `scene.view.delete {name}` forgets one.

Hidden in Scene View: `scene.view.hide {ids: [id], hidden: true | false}` (at most 10,000) hides
objects in the Scene view, with everything under them, or shows them again, and returns `{changed,
hidden}`; `scene.view.hidden` lists the objects hidden themselves, and `scene.view.showAll` shows
them all again (`{shown}`; refused while nothing is hidden). Only the Scene view leaves them out: it
does not draw them (their shapes, lights, particles and the rest), a click or a selection rectangle
goes through them, and they get no handles, icons, outlines or tool grips; the Hierarchy still
selects them and the Inspector still edits them. It is the editor's choice for this session, not
the scene's: it is not kept in the scene file, records no undo step and leaves the scene unmodified;
the game, the Game view, the selected camera's preview, exports and `scene.render` draw everything,
and `scene.render {withoutHidden: true}` leaves the hidden objects out (and their physics shapes and
light reaches with `overlays`), as the Scene view does. Another scene, or a new one, starts with
nothing hidden (the same file read again keeps it); a prefab opened on its own starts with nothing
hidden and gives the scene's back when it closes; a deleted object is not listed, and undo brings it
back hidden.

To add it to Claude Code, put this in the project's `.mcp.json` (paths are examples):

```json
{
  "mcpServers": {
    "bayleaf": {
      "command": "target/debug/bayleaf-cli",
      "args": ["mcp", "--automation-read-root", "examples", "--automation-write-root", "out"]
    }
  }
}
```

or run `claude mcp add bayleaf -- target/debug/bayleaf-cli mcp --automation-read-root examples --automation-write-root out`.
On Windows, write the program as `target/debug/bayleaf-cli.exe`. Build it first with
`cargo build -p bayleaf-cli`.

## Files changed on disk

An agent's own session and a running editor can hold the same file open: the agent saves
`scenes/main.bscene` while the editor shows it, or the other way round. Neither writes over the
other's work without saying so.

Each open document remembers what its file held when it was opened or last saved: the scene, each
prefab open on its own (`prefab.open`; the innermost, and those it was opened from), each open graph
and the open timeline. So do the files saved with the scene: each Terrain height map the session
holds (from when it was read or last written) and each file a plugin keeps until saving (from when
it was first kept). It keeps the file's
time and size and a hash of its bytes, so a session's own saves never count as changes, and a
second write within one tick of a coarse file clock (16 ms on Windows, 2 s on FAT drives) with the
same size still does. Looking costs a time-and-size query per file; a file is read again only when
those differ or are less than 2 seconds old.

- `edit.changedOnDisk` lists the open documents whose files another program changed since:
  `{changed: [{kind, id?, depth?, path, dirty, underneath, version}]}`. `kind` is `scene`, `prefab`,
  `graph` (with its `id`), `timeline`, `terrain` (a height map) or `pluginFile` (a file a plugin
  keeps, which always has unsaved changes); `dirty` says it has unsaved changes in this session;
  `underneath` marks the scene, or a prefab (with its `depth`, 0 the first opened), waiting under
  the prefab open in front of it, which is looked at again once it is in front; `version` is the
  same for the same file contents. A file that was deleted is not listed: saving writes it again.
- `edit.reloadFromDisk` (`{kind, id?, path?, discard?}`) reads the document again in place of what
  is open and says so in the console. It refuses unsaved changes unless `discard`, and refuses the
  scene or a prefab while a prefab is open in front of it. Its undo and redo steps go: they were
  made on the old copy, so the history starts again from the reloaded document. Selection and views
  in the editor stay where their objects still are. A height map or kept file is named by the `path`
  `edit.changedOnDisk` gives: the session lets go of its copy (and a height map's sculpting undo
  steps go), so it is read from the file as it is.
- `edit.keepMine` (`{kind, id?, path?}`) keeps what is open: the file as it is now counts as seen,
  the document has unsaved changes, and the next save writes over the file.
- `scene.save`, `scene.saveAs` onto the scene's own file, `prefab.save`, `graph.save` and
  `timeline.save` refuse to write over a file that changed since it was opened or last saved, and
  say so; `force: true` writes over it. Saving the scene (or a prefab) also refuses while a height
  map or kept file with unsaved changes, which it would write, changed on disk; `force` writes over
  those too.

In an agent's own session (`bayleaf-cli mcp` without `--bridge`), each call first reads again every
open document that changed on disk and has no unsaved changes there, saying so in the console, so
the agent never edits an old copy of a file the editor saved. One with unsaved changes stays, and
its save is refused unless forced.

The editor looks about twice a second and when its window gets the focus (not while the game
plays). A document without unsaved changes is reloaded quietly; the status bar and the console say
"main.bscene changed on disk and was reloaded". One with unsaved changes is not: a question names
the file and offers **Keep Mine** (which has the keyboard; the next save writes over the file) or
**Reload from Disk** (losing the changes made in the editor). Esc puts the question off until the
file changes again. Saving over a file changed since asks **Overwrite**, **Reload from Disk** or
**Cancel** (which has the keyboard, as has Esc); a scene save refused for a height map or a kept file
asks about that file. Interface layouts, lighting and post-processing
assets, styles and the other assets the Inspector edits are written at once and read again when
their files change, so they hold no unsaved copy.

## Driving the editor

Start the editor with a control channel:

```
bayleaf examples/demo/demo.bscene --control 7878 --automation-read-root examples --automation-write-root out
```

It listens on `127.0.0.1` only and prints the address and the token file. The status bar shows
**Open to agents** with the address while the channel is open, and each agent request shows its result
there. The token file is `bayleaf-control.token` in the system temp folder unless
`--control-token-file` names another; it is created with a new random token when missing.

Then point the MCP server at it:

```
bayleaf-cli mcp --bridge 127.0.0.1:7878 --control-token-file <token file> --automation-read-root examples --automation-write-root out
```

In bridge mode the editor enforces its own allowed folders; the server's roots are still required.
Agent requests run on the editor's UI thread between frames, exactly like a menu command, so they
appear in the undo history.

### Control channel protocol

Newline-delimited JSON over TCP. Every request has an `id`, a `method` and `params`; every reply has
the same `id`, `ok`, and either `result` or `error`.

```
→ {"id":1,"method":"auth","params":{"token":"<64 hex digits>"}}
← {"id":1,"ok":true,"result":{}}
→ {"id":2,"method":"engine.execute","params":{"command":"scene.object.create","params":{"name":"Box"}}}
← {"id":2,"ok":true,"result":{"id":"…"}}
```

- `auth` must come first; any other first request, or a wrong token, closes the connection.
- `engine.commands` returns the command list; `engine.execute` runs one command.
- Limits: 1 MiB per line, 16 connections, 5 minutes idle, 60 seconds per reply. After a timeout the
  command may still run; check the scene before sending it again.

On Windows the token file's inherited access rules are removed and only your account may read it
(with the system's `icacls`); on Linux and macOS it is readable by you only (mode 600). If that
fails, the editor does not open the control channel.

## What only the editor does

Everything that changes a scene, a graph, an asset, the project or play mode is a command, so
agents can do it too; they read the console with `console.read` and list the project's files with
`asset.list`. What stays in the editor is its own view: selection, the scene camera, the panel
layout (and maximised panels), recent projects, opening files with other programs, and building a
Rust script, which `script.build` refuses for agents because it runs the crate's own build code.

Files and folders of the project move and copy in one call each, as the Project panel does with the
items selected there: `asset.move` (`{paths, folder}`) moves them into a folder, keeping their names,
and `asset.duplicate` (`{paths}`) copies each beside itself as `name 2`, `name 3`, … `asset.delete`
takes `paths` for several as well as `path` for one. Each checks every path first (inside the write
roots, inside the project, not the project folder or the project file, nothing written over) and does
nothing when one is refused; a path inside another one listed goes along with it. A moved Rust
script takes its built module and its workspace entry along; a folder its colour and badge; a file
its import settings; the open scene and graph follow their files. None of them records an undo
step, as `asset.rename` does not.

Moving or renaming mends the project's files that name what moved, in the same call: scenes,
prefabs and their variants, graphs, interfaces, timelines, data files, input maps, tile sets, the
project file and every other JSON format, each keeping its format, version and layout (only the
names change), and models naming files beside them (glTF `uri`s, OBJ and MTL lines). The result
lists them in `mended`. A model can only name files in its own folder or below, so a name that
would have to leave it is not written and is listed in `notMended` (`{file, named, why}`);
`notRead` counts files that could not be read. When a file to mend is outside the write roots, the
call is refused before anything moves. The open scene and graphs follow the new names without
becoming changed.

`asset.usages` (`{path}`) lists every project file naming a file or folder (a folder: the files in
it): `{path, usages: [{file, where, kind, named, object?, node?}], truncated}`, where `where` says
the place in words (`Crate > mesh.material`, `node 4 (texture) > image`, `settings.input`) and
`object` or `node` gives the object's or node's id. The path need not exist, so names left behind
by a deleted file are found too. `asset.unused` (`{folder?}`) lists the files of kinds a file may
name that nothing names, leaving out scripts and game text tables, and scenes when the project
does not list the game's scenes (the game then takes them all; listed ones are named by the
project file). Both read from an index kept in the session, which reads again only the
files whose size or time changed, and both need the project folder inside the read roots.

Visual scripts are debugged through commands too (`docs/graphs.md`, Debugging visual scripts).
`script.debug.watch` (`{file, object?}`; `{file: null}` stops) follows a `.bscript` of the project
on an object (in play mode, the first running it unless named). `script.debug.state` gives what that
object's script did: `{watching, objects, traced, paused, breakpoints, stopped, path, ran, links,
values}`, with each node that ran and each flow link that carried flow (`ago`: seconds of play
since), the step's nodes in order, and each linked input's last value with its type.
`script.debug.breakpoint.set` (`{file, node, on}`) keeps a breakpoint for this user in the project's
`.user/breakpoints.json` (refused when that file is outside the write roots, and the file must be
inside the read roots to be read); play then stops after the step in which the node ran, on any
object: `play.step` returns early, and `stopped` says the node, the object and its place in the
step. `script.debug.step` moves to the next node the script ran, then plays on in steps of 1/60 s to
the next one (up to 10 s), and `script.debug.continue` plays on. None of them records an undo step.

Dropping a file on a graph in the editor has its commands too (`docs/graphs.md`).
`graph.node.fileChoices` (`{path}` for a file of the project, relative to its folder, `{object}`
for an object of the scene, or `{variable}` for a list or map variable or property of the visual
script in use) lists what the graph in use can make that uses it, the likeliest first:
`{choices: [{index, label, kinds, note}]}`, where `note` says when a node does not name the file
itself (Play Keyframe Animation plays the object's own). `graph.node.fromFile` (the same, with
`position` and `choice`, the first when left out) makes that choice's nodes, already naming the file
or object and linked to each other, as one undo step, and returns `{node, nodes, label}`. Both read
the file (a script's properties and events, a data file's shape, an Input Map's actions, a model's
clips) inside the read roots, and refuse a path outside the project folder and a file no node of
the graph uses yet, saying why. A visual script's list and map nodes, but Get List and Get Map, work
only on the list or map linked into them (graph version 15), so an agent makes one from a declared
list or map with `graph.node.fromFile` and `{variable}`: Get List (or Get Map) alone is choice 0,
and each other choice is that node with a Get List (or Get Map) naming it linked in, in one undo step.
`graph.node.set` refuses `name` on them, and with nothing linked in the script does not compile.

Component types (`docs/graphs.md`) work the same way for agents: `graph.types` lists every type a
pin or value may be of (each built-in component, then each script of the project with the scripts
it derives from, read inside the read roots) with the nodes a component of it goes into, each as
the `kind` and `values` to give `graph.node.add` and the `input` to link it into; `graph.base.set`
names the script a visual script derives from, and a variable or a function's input or output of a
type takes the type's `valueType` (`component/Character`) as its `type`. `graph.functions` lists the
functions scripts let others call (of a script, of the scripts on an object, or of every script);
a Call Function calls one on a component once `graph.node.set` names its `script`, then its
`function` (which fills in its inputs, and is refused when the script declares no such function),
and a component is linked into its `component` input.

`scene.script.setProperty` takes a value of the property's type: a number, `true`/`false`, three numbers or text
(an object property's object name); `null` goes back to the script's default.

`project.export` (`{folder, platform?, mode?, player?, build?}`) writes the open project as a game into a new
folder inside `folder`, named after the game: the player program under the game's name, and `game.pack`,
its scenes, assets and scripts in one file (visual scripts compiled, and sprites' images packed into
sheets in `sheets/`, each sprite showing its part of a sheet by `sprite.region`), which the player reads into
memory; in native mode the pack is built into the program, with no module of the scripts built in,
so the folder holds the program alone. Saved values are written in a `game` folder beside it. The folder must be inside the
write roots; `player` (default: the smallest of `bayleaf-player`, `bayleaf-player-2d` and `bayleaf-player-3d`
beside the running program that holds every module the project uses; `cargo xtask players` builds
the two sets) must be readable. A player program also lists the modules built into it, and the check
refuses one that lacks a module the project uses, names the player it takes and the modules it holds,
and warns of objects whose components belong to a module the project turned off (the game leaves them
out). In native mode the player is built with only the project's modules.
`platform` is `windows`, `linux`, `mac` or `web` (default: this computer's) and `mode` how scripts
run: `interpreted`, `compiled` or `native` (default: the project's choice for the platform,
`settings.game.scriptModes`). The game takes the scenes `settings.game.scenes` lists (every scene when it is
absent) and starts with `settings.game.startScene` (default: the project's main scene), which always goes;
the export writes it as the packed project's main scene. `project.export.check` (same params, without `folder`) writes nothing
and returns `{ready, findings, scripts, files, startScene, scenes}` (each scene's `path`, whether it is `included`
and whether it is the `start`); it warns of a file that names a scene the game leaves out: each finding an `error`, `warning` or `note` with
its message and file, and how each script would run. The export refuses while the check finds an
error, and gives the check's warnings again in its result (`warnings`). A game takes only the
project's files, so the check warns of every file the game's files name outside the project folder
(a full path, or a path that climbs above the project folder): an image a material's node names, a
model, sound, font, script or prefab a scene or prefab names, a file a model names beside it. Each
warning names the file that names it and the outside path, on every platform, and carries a `fix`:
`{command: "project.files.bringIn", params: {path}}`. A path an older editor wrote with doubled
separators (`C:/\/Folder/…`) reads as the plain one.

`project.files.bringIn` (`{path?}`, Copy Into Project) copies those files into `assets/imported`,
keeping each name (a number added when it is taken; a file already there with the same contents is
used again; a model brings the files it names beside it), and names the copies instead in every
project file, the open graphs and the open scene. A file a model names goes beside that model. A
full path that leads into the project is written relative to it, with nothing copied. The open
scene changes in memory as one undo step (save it to keep it); an open graph whose file was
written stays saved. With `path` (the outside file's full path) it copies that file only, also when
nothing names it yet: the editor does that when a file from outside the project is picked for a
field, after asking (Copy or Link Anyway). It returns `{copied: [{from, to, new}], changed, scene,
missing: [{file, by}], notChanged?}`; the outside files must be inside the read roots and the
project files it writes inside the write roots, or it refuses before copying anything. For another desktop system, `player` must be a player built there (the check reads its first
bytes to tell which system a program is for), since this computer cannot build one. A desktop player program carries the newest project and scene versions it reads, and the check refuses one that reads older versions than the editor writes, or that carries none (built before players said so): such a player would close as the game starts. A player that cannot open its game shows why in its window. For `web` the folder holds `index.html`, the web player
(`bayleaf_player.js` and `bayleaf_player_bg.wasm`, copied from `player`, a folder, by default the
one `cargo xtask web-player` built) and `game.pack`, the game's files in one file, which the web
player reads by range requests (its table of contents as the page loads, each file when the game asks for it); saved values are kept in the browser's storage. A web game's plugins run as in the editor (`docs/plugins.md`, "Web games"): isolated ones from `game.pack`, built-in ones compiled into a web player of the game's own, kept per set of plugins. The check's `webPlayer` says whether that player must be built first and why (`needed`, `reasons`, `cannotBuild`); `project.export` refuses until `build: true` asks for the build (many minutes the first time: ask the person first), and its result's `plugins` says which plugins went and whether the player was built or `kept`. The page keeps a hidden copy of the game's interface beside the canvas, so screen readers read its text and controls and the one with focus. A Windows game's program file shows the game's icon (`settings.game.icon`): the export writes it over the player's own, which needs a player built with the Microsoft linker. A Linux game also gets `<game>.desktop`, its icon as `icon.png`, and `install.sh`, which
makes the program runnable (a copy made on Windows loses that) and adds the game to the applications
menu. `compiled` needs a desktop system and `native` the engine's source and cargo (and this
computer's system), and the check says when they are missing. In native mode
`project.export` builds the game's own player with its Rust scripts in (minutes the first time);
with `wait: false` it returns once the build can start, with `build: {folder, program}` and `native`
(the modules built in), and a program builds it with `native_export::build` in the background.
The result also gives `bytes`, the size of the game's folder. A program that shows how far an export
is, as the editor does, calls `export::prepare` with the same params (it checks and settles
everything, paths included, and writes nothing), then `export::run` on a thread of its own: `run`
tells a callback each step (`gathering`, `compiling`, `reading`, `sheets`, `packing`, `writing`,
`building`) with the parts done and in all, and stops when its flag is set, except while it writes the
game's folder (`Step::can_stop`); stopped, it has written nothing there.

Content packs (`pack.*`, Project Settings > Packs) export each to its own file in the game's `packs`
folder beside `game.pack`. Every pack says what it is (its name, version, the game it belongs to,
the packs it builds on and its scenes) and carries a SHA-256 hash of each file and of its table of
contents; the base pack also lists the packs exported with it. The export result's `packs` gives
each pack's `name`, `file`, `bytes`, `version`, `hash`, `buildsOn`, `shared` and its files, largest
first, with `sharedFiles` and `copied` (the files copied into more than one pack, with those packs).
`pack.sharedFiles` (`{mode: copy|sharedPack}`) chooses where a file goes that two packs hold and
neither builds on: into each (`copy`, as projects start) or once into a shared pack made for the
packs sharing it (`Shared by A and B`), which they build on and load with them; `pack.list` shows
the shared packs (`shared: true`), and Play with Packs as Exported offers them too. `pack.version`
(`{name, version}`, `Base` for the base pack) sets a pack's version, a whole number from 1; a shared
pack takes the highest version of the packs building on it. `project.export.pack` (`{pack, folder, platform?, mode?}`) writes one pack alone, as the
export writes it, to `folder/<pack>.pack` (inside the write roots and outside the project, replacing
a file there; `replaced` says so): extra content installed after the game, or an update that replaces
only that pack. A game looks in its `packs` folder as it starts and opens the packs exported with it,
packs added later and newer versions of single packs; it refuses a pack damaged or changed after
export (its contents do not match its hash), one of another game, one older than the version the
game was exported with, one of that version with other contents (raise the version of a changed pack
before it ships again), and one that builds on a pack it does not have, and says why in its console.
`pack.installed` returns what a running game found (`{supported, folder, packs: [{name, file, version,
hash, buildsOn, scenes, added, updated, shared}], refused: [{file, reason}], missing}`), and with
`game` (an exported game's folder or program, inside the read roots) checks that folder's packs as
its game would, without running it. A game in a browser reads its one pack by range requests (the
table of contents as the page loads, then each file when the game asks for it; a server that does not
answer them sends the whole pack, and the page says so) and does not look for packs added later
(`pack.installed` answers `supported: false`). `cargo xtask serve <folder>` answers range requests;
`--whole` serves whole files only, to try that.

`scene.settings` returns the open scene's own settings (`{lighting}`) and `scene.settings.set`
(`{lighting?}`) changes them, as an undo step. A lighting asset (`.blight`) holds a scene's sky,
light around everything, fog and a sun for scenes without a Directional Light: `lighting.get`
(`{path}`) reads one and `lighting.set` (`{path, lighting}`) writes it, inside the write roots;
`asset.create` with kind `lighting` makes one. Its `skyImage` (a project path of an `.exr`, `.png`
or `.jpg` panorama, 2 by 1, the view straight ahead in its middle; empty for none) replaces the
sky's colours: it is drawn as the sky, lights shapes from all around (times `ambient`) and is what
they reflect. `skyTurn` turns it around the up axis (degrees, -360 to 360) and `skyStrength`
(0 to 100, 1 unless set) makes it brighter or darker; the fog keeps the horizon colour.

A Baked Light Area (`bakedLightArea`: `size` [x, y, z] in the object's units, `spacing` between
points (0.05 to 1000), `bounces` (1 to 4), `rays` from each point (16 to 1024), `baked`, the
`.bbake` file holding its light, and `lightMapDetail`, texels of its light map a world unit, 0 to
32, 0 for none and in areas from older scenes) lights what is inside its box with light worked out ahead: the
sky past what hides it and light bounced off shapes, in place of the sky's even light. Up to four
areas whose files read light a frame, those nearest the camera (the one it is in first); each
fades out over half its points' spacing past its sides, and where areas meet or overlap their
light is blended, so areas side by side light the seam between them with both. `light.bake` (`{id?}`, while not playing) works it out on the CPU from the scene as it
stands (its shapes, their colours, lights and sky) for the area on object `id`, or for every one,
and writes each file: the one the area names, else `<scene> light.bbake` beside the saved scene,
which the area then names as an undo step. It returns `{baked: [{id, path, points, seconds}]}`;
files outside the write roots are refused before any work. Light bounced off a shape with an image
takes the image's colour where the ray met it. In the editor the command runs on a thread of its
own, with its progress in the status bar and Cancel Bake; cancelled, the areas it finished keep
their new light and the others the light they had. A `.bbake` file is JSON:
`{format: "bayleaf.bakedLight", version: 1, baked: {counts: [x, y, z], light}}`, twelve numbers a
point (x fastest), red's four, then green's, then blue's: constant, up, ahead, right, the light a
matte surface there gives back facing each way, over pi. Bake again after moving shapes or lights.

With `lightMapDetail` above 0 the bake also makes a light map, for sharper shadows of the sky on
large surfaces: the still, solid, lit 3D shapes whose box's middle is inside the area (not skinned,
morphed, see-through, unlit or using second texture coordinates for an image) are cut into flat
pieces where their faces turn, laid out in one map of at most 1024 texels a side (with fewer texels
a unit where they would not fit), and the light reaching their surfaces is worked out a texel at a
time. Those shapes then take that light in place of the points'; a shape whose mesh has a
different number of vertices than when it was baked keeps the points' light until the next bake.
The texels count as steps of the bake's progress. The file is then version 2, with
`baked.lightMap: {width, height, texels, objects: [{object, vertices, corners}]}`: `texels` the
red, green and blue of each texel, rows from the top, and `corners` where each corner of the
shape's triangles lies in the map, across then down as shares of 65535, both base64 text of
little-endian 16-bit numbers (half floats for `texels`).

A Reflection Volume (`reflectionVolume`: `size` [x, y, z] in the object's units, `blendDistance`
inside its sides over which it fades out, `intensity` 0 to 4, `resolution` of each of the six
pictures it takes, 16 to 1024, and `update`, `once` or `everyFrame`; scene format 80) lets shiny
shapes inside its box reflect the shapes around them, not only the sky. From the object's place it
draws the scene six times, one picture each way, and keeps them with blurred copies for rougher
surfaces; a shape inside reads the picture in the direction it reflects, corrected for the box (as if
what it shows lay on the box's sides), so the reflection keeps its place as the shape moves. The
volume's own object and shapes too small to show at its resolution are left out of its pictures,
and the shapes in them reflect the sky, not other volumes. Where volumes overlap, the smaller one is
in front and the larger shows where the smaller fades out; up to 8 volumes, those nearest the
camera, light a frame. A volume whose `update` is `once` draws its pictures when the scene is first
drawn, after each edit to the scene or to the volume (not while the game plays), and when
`render.reflections.capture` (`{id?}`, the volume on object `id` or every one) asks; it returns
`{volumes: [id], everyFrame: [id]}` and the pictures are drawn with the next frame a view or
`scene.render` draws. `everyFrame` draws them every frame, six more pictures of the scene each:
keep it for volumes where things move, with a low resolution. A scene without volumes draws none.

Scene Reflections stand in where no volume covers a shiny surface, so a scene without any volume
still reflects its shapes, not only the sky: the renderer adds one volume of its own, a box around
all of the frame's shapes (not its sprites or text; a little room around them, at least 2 units
high), with the same blurred copies for rough surfaces. Its pictures are
`settings.graphics.sceneReflectionSize` pixels a side: 128, 256, 512 (unless set; sharp enough for
a mirror) or 1024 (written to the project only when not 512); its maps are twice that, so at 512
each layer of the maps takes about 11 MB, and every volume's layer is as large as the sharpest
volume's. It is drawn from a
point up to 1.5 units above the box's bottom (half its height if lower), clear of the shapes
standing in the box by up to 1.5 units and, of such points, nearest their middle; it sees only the
shapes' fronts and leaves the sky out, so where it shows no shape the sky is reflected in the
ray's own direction. A mirror then shows the floor behind the camera and the shapes around it
where the picture cannot (as if what it shows lay on the box's sides: right for the floor and far
walls, near enough for the shapes inside; a shape's side turned away from that point shows what is
behind it). It is behind every
placed volume (they cover it where they overlap; with 8 volumes in the frame there is none), and is
drawn when the scene is first drawn, after each edit and when `render.reflections.capture` without
an `id` asks: never because the camera moved or the game plays, so it costs six pictures of the
scene only then. After an edit a view waits until the scene has kept still for 150 ms
(`SCENE_REFLECTION_SETTLE`), so dragging an object stays smooth and the reflection follows when it
stops; meanwhile it shows the scene before the edit and `RenderStats.scene_waiting` asks for another
frame. A single picture (`scene.render`) draws it at once. A scene whose shapes spread far (a large world) gets a blurrier, less well
placed reflection: place Reflection Volumes there. `settings.graphics.sceneReflections` (true unless
set; written to the project only when false, project version 27) turns it off for the editor's
views, `scene.render` and the exported game, which then reflect the sky outside volumes as before;
`scene.render` says so in its `warnings`. Only the lit views draw it (as Flat Mirrors). A frame
that drew it again says so in
`RenderStats.scene_captured`. It works in the web player too, as volumes do.

Object Reflections correct what that one picture cannot: projected onto the box around the whole
scene, a shape standing near a mirror shows in it enlarged, stretched and out of place. So each
shiny object the camera sees best gets pictures of its own: six drawn from the middle of its box,
with the object itself left out and the sky in them, whose alpha keeps how far from that middle
the nearest surface each texel shows lies, with how much of the texel it covers in the lowest three
bits (the reflection maps are half floats; no other texture is bound, so the shapes stay inside
WebGL 2's 16 texture slots). That distance is the one most of a pixel's samples show, never a blend
of a near outline and what lies behind it, and the map's sharpest level and the shapes read the
pictures a texel at a time, blending only the texels of the surface that owns each point (by the
shares, so an outline runs between texels rather than in texel steps). A shape of such an object
walks its reflected ray from its own point through those distances, 20 points evenly round as seen
from the middle and then seven halvings of the step where the ray went from in front of what the
pictures show to behind it, and reads the colour in the direction of the point it met (after
Szirmay-Kalos et al. 2005, "Approximate Ray-Tracing on the GPU with Distance Impostors"); where the
gap does not close as the step is halved (the distances jump there: the ray only passed behind an
outline seen from the middle), it goes on; a point already past what the pictures show (where the
object stands on the floor) reads them toward itself, and a ray that meets nothing reads the
pictures along its own direction where they show something far off there (8 times the object's
reach or more), and the sky's reflection where they show something near (2 times or less; between,
a blend) or, on a smooth surface, the sky (a rough one shows the pictures' blurred sky), since
it passes that by. What the middle cannot see (behind another shape's
outline, as seen from it) the ray cannot meet: a ray that went behind an outline with a surface
past it (the floor behind a cube) and met nothing shows a guess of that surface: taken as flat
through what the pictures show just in front of the outline and at two points beside it, met by
the ray, its colour carried on from those three as it changes across them (where they are not one
surface, the colour just in front of the outline). So where a cube stands on the floor its
reflection meets the floor's in one edge, and the floor behind it keeps close to the floor beside.
So a cube beside a mirror cube shows in it at its true place and size, and the floor meets the
mirror where it does.
Shiny means a lit, solid 3D shape (not a sprite, text, an unlit or see-through shape, nor a Flat
Mirror's) with roughness 0.3 or less (`SHINY_ROUGHNESS`; a material graph's own Roughness when it is
a plain number, so one that works it out per pixel or lights itself is not shiny); rougher
reflections are blurred past where their place shows. Up to 8 objects a frame
(`MAX_OBJECT_REFLECTIONS`), those whose box looks largest from the camera (half its diagonal over
its distance in front of the eye). Frame after frame, an object that reflects pictures of its own
keeps them until another looks 1.25 times larger than it (`OBJECT_REFLECTION_HOLD`), so with more
than 8 shiny objects in view two seen about as large do not take turns as the camera moves (each
turn would draw the newcomer's six pictures and switch both reflections, a flicker); a single
picture (`scene.render`) chooses afresh. A renderer keeps an object's pictures for 3 frames after
the last that showed it (`OBJECT_KEEP_FRAMES`), in the reflection maps' spare layers, so one that
comes back that soon is not drawn again, and the editor's camera preview, drawn after the Scene view
by the same renderer, does not draw the Scene view's objects' pictures out (nor they its): the maps
then grow to hold both views' objects (up to 20 layers). An object reaching more than 3 units from its middle
(`LARGEST_OBJECT_REFLECTION`, a shiny floor) or inside a Reflection Volume, and those past the 8,
keep Scene Reflections or the volume's, and `scene.render` names each shiny object outside volumes
that does so, and why, in its `warnings` (the Inspector says so on its Mesh card, for what the Scene
view shows). Each object's pictures are drawn as Scene Reflections are:
when it is first seen, and after an edit once the scene has kept still for 150 ms (meanwhile its
pictures before the edit, from where its middle was then), never because the camera moved or the
game plays; `RenderStats.objects_captured` counts those drawn again and
`RenderStats.object_reflections` those shown. Their maps share the reflection maps' layers with
the volumes (2 to 20 layers, each as large as the sharpest volume's). Their pictures are
`settings.graphics.objectReflectionSize` pixels a side: 128, 256 or 512 (unless set), and
`settings.graphics.objectReflections` (true unless set; each written to the project only when not
as it starts, project version 31) turns them off for the editor's views, `scene.render`, the
player and the web player. Only the lit views draw them; Flat Mirrors' and Camera Pictures' views
show them too, the pictures of reflections themselves do not (their shapes reflect the sky).

Screen reflections (a post-processing asset's `reflections`) follow each smooth pixel's reflected
ray across the drawn picture's depth; where it meets a shape the picture shows, that shape's colour
takes the place of the reflection (a volume's or the sky's). Each frame keeps the picture's depth
with smaller copies, each pixel of one the nearest of the four below it (the first holding the
nearest depth anywhere on each pixel, not only at its middle), and the ray is followed in the
picture's pixels through them: over a copy's pixel at once where the ray stays in front of
everything in it, a pixel at a time near a surface (after McGuire and Mara 2014, "Efficient GPU
Screen-Space Ray Tracing", and Uludag 2014, "Hi-Z Screen-Space Cone-Traced Reflections"). Each
pixel it comes to is taken as a small flat piece of surface across its normal, and the ray meets
it exactly where it crosses the piece's plane; failing that, a shape whose front lies just
in front of the ray, within a thickness of 4% of its distance (at least 0.04 units), counts too:
a ray found deeper behind what a pixel shows passed behind it, and goes on. Hits are trusted less
the deeper behind the front they were found, and fade by that into the reflection the shape has without them (its own pictures, a volume's, Scene
Reflections' or the sky's) instead of ending at a hard line. Where a shape's own pictures (Object
Reflections) met something along the ray, what the ray finds more than a tenth further on lies
behind something the picture does not show (beside or behind the camera), and fades into the
pictures' reflection by 40% further on. So contact
reflections are sharp, a mirror shows no stripes, and surfaces seen at a slant (a cube's top) are
met along a straight edge. Where a mirror's neighbouring rays find sharply different colours (an
edge in what it reflects), the pixel sends eight rays from across itself, so reflected edges are
smoothed as the picture's own are. At a shape's outline, where the picture's pixel is part one shape and
part another, each part's reflection changes by its share of the pixel (from the colours of the
neighbours on each side it lies between), so outlines show no dots. Rougher surfaces follow two to four rays spread by their
roughness, read a blurred copy of the picture as wide as their spread, and are smoothed with their
neighbours of the same surface, so one picture (`scene.render`) is already settled; nothing is
carried over from frame to frame. They fade out toward the picture's edges, for what a ray meets near
where it would have left the picture or near the end of its steps (so where some rays leave the
picture and their neighbours do not, the reflection fades over many pixels instead of ending in a
hard line), toward the ray's end (`maxDistance`) and for rougher surfaces (none above roughness
0.6); what is off the picture or hidden behind another shape is not reflected, and the volume's,
Scene Reflections' or the sky's reflection stays there, blended into it. A ray found just behind a
shape counts as meeting it only where it went in through a surface the picture shows: the one it
shows a pixel or so back along the ray (a side seen nearly edge on, which the ray slipped past), or
the front the pixel shows, facing the ray, where the picture holds the point the ray went through
it. Else it went in through a side the picture does not hold (the shape's back, or a side turned
away from the eye) and misses. So a mirror beside such a side shows the reflection it was drawn
with there, not a faded, striped copy of the sides the picture shows, and a ray coming back toward
the camera is as sure as any other: a shape beside a mirror shows in it whole, not faded. Where a
mirror's ray meets a shape at its outline, whose pixel is part shape and part what lies beside it,
it takes the shape's own colour from the pixel just inside, so the reflected edge has no pale or
dark line. `steps`
(the Quality in the editor) sets how far a ray may go before it gives up: 128 plus three times
`steps` moves through the copies, more in proportion for pictures taller than 720 pixels, at most
1024, so the old meaning (fixed steps along the ray) maps onto the new one and old files keep
loading unchanged; the default 32 and low values such as 5 both look clean, and higher ones let a
ray go on behind more shapes. With them on, each frame draws the solid shapes once more, into buffers of normals,
roughness and depth. `settings.graphics.effects.reflections` turns them off for every scene. They
work in the web player too (WebGL 2 draws into several targets at once).

A Flat Mirror (`flatMirror`: `resolutionScale` 0.1 to 1 of the view's size, `intensity` 0 to 4,
`distortion` 0 to 1; scene format 81) makes the object's own mesh a true mirror, for flat surfaces
such as mirrors, still water and polished floors. Each frame it draws the scene again from the
camera mirrored in the mesh's plane, cut off at that plane so nothing behind or below it shows
(the near plane is the mirror's, as in Lengyel 2005, "Oblique View Frustum Depth Projection and
Clipping"), and the mesh shows that picture in place of the sky, a Reflection Volume and screen
reflections; rough meshes read blurred copies of it, and `distortion` lets a normal map's ripples
move what it shows. The plane is the side of the mesh's bounds across its thinnest axis that faces
the camera, so it is for flat shapes: a curved or thick shape shows a wrong reflection. Up to 2
mirrors, those nearest the camera that it sees, draw each frame; others show their usual
reflection. A mirror's picture shows no other mirror's reflection (no mirrors in mirrors), and the
mirror's own object is left out of it. A frame drawn with mirrors says how many in
`RenderStats.mirrored`. They work in the web player too.

Everything about reflections has a command, so an agent does what the editor's panels do:
`scene.object.create` with `components: {reflectionVolume: …}` (or `scene.component.add`) makes a
volume and `scene.component.set` changes it (out-of-range values are refused);
`render.reflections.capture` draws its pictures again (the Inspector's Capture Now); the same
component commands add and set a Flat Mirror (`flatMirror`);
`asset.create` (kind `postProcessing`), `post.get` and `post.set` make and set Screen Reflections
(`reflections`; out-of-range values are refused), `scene.settings.set` (`postProcessing`) or a
camera's `postProcessing` field chooses the asset, and `project.settings.set`
(`settings.graphics.effects.reflections`) turns them off or on for the project; `scene.render`
(with `camera` or `view`) shows the result.

A Camera Picture lets a camera draw into a picture instead of the screen, for a security monitor,
a map seen from above or a character shown in a menu. The picture is a small file, `.bpicture`
(`{"format": "bayleaf.picture", "version": 1, "width", "height"}`, each side 16 to 2048 pixels,
512 to start), made with `asset.create` (kind `cameraPicture`) and sized with `picture.setSize`
(`{path, width, height}`). The camera's object gets the Camera Picture component (`cameraPicture`,
scene format 83: `on`, `picture` (the `.bpicture` path), `refresh` `everyFrame`, `everyFewFrames`
or `whenAsked`, and `every` 2 to 600 frames for `everyFewFrames`). Anything that shows an image names
the picture file in its place: a material graph's Image node, a Sprite's `image`, and an interface
Image element (layout version 7 when one does). A file names the picture, not the camera, because
images are named by their path everywhere (materials and interfaces are shared between scenes), so
renaming the file follows its uses, an export takes it along, and what shows it knows its size
without the scene; read as an image, the file is a black pixel until its camera draws.

A camera whose Camera Picture is on is never the camera the game shows: the first camera in
hierarchy order without one is (turned off, it may be the game's again). Before each frame the
renderer draws each picture from its camera, with that camera's own post-processing, into a
picture of its own, which the frame's shapes, sprites and screen interfaces then read. Up to 4
pictures draw a frame, the first in hierarchy order; a camera left out, or a second camera naming
the same file, is said in `scene.render`'s `warnings` and in the console, and keeps the picture it
last drew. Every Frame draws it each frame; Every Few Frames each `every` frames; When Asked the
first time it shows, after each edit of the scene by a command, and when `picture.refresh`
(`{id?}`; without `id`, every picture) asks, which is the Inspector's Draw Now (pictures are not
drawn again while the game plays unless asked). A picture never shows itself as it is being drawn:
inside its own picture (a monitor the camera sees), and inside pictures drawn before it, it shows
as it was last drawn, black the first time, so there is no loop. An interface standing in the world
shows a picture as it is now too (its panel is painted once the pictures are drawn). `picture.save`
(`{id, path}`) draws the scene and writes the picture the camera on `id` draws as a PNG, at the
picture's size, so an agent sees what a monitor shows; the path is checked against the automation
write folders. `scene.render`, the Scene view and the Game view show the pictures while editing,
not only in play, and they work in the web player too, as Flat Mirrors do (the same draw into a
target that the frame then reads, which WebGL 2 does).

A Decal (`decal`: `image`, a project PNG or JPEG, empty for the colour alone; `color` RGBA, which
tints the image and whose alpha fades it; `size` [width, height, depth] in the object's units
before its scale; `roughness` 0 to 1) lays its image onto the still, solid 3D shapes inside its box,
cast along the object's forward (-Z) axis with the image's top toward +Y: to mark a floor, turn it
-90 degrees about X. Surfaces turned away from it are left out and slanted ones fade; the image
takes the light where it lies. Shapes that are animated by a skeleton, see-through, or sprites get
none, and one decal covers at most 20000 triangles.

Data files (`.bdata`) and their shapes (`.bshape`) hold values scripts share (`docs/script-abi.md`,
Data files). `asset.create` with kind `dataShape` makes a shape with one number field and kind
`dataFile` a data file with no shape yet, or of the shape `shape` names (a `.bshape` from the
project folder). `data.shape.get` (`{path}`) reads a shape's fields (each
`{name, type, default, label?, hint?, range?, slider?, overridable?, group?, choicesFrom?}`, `type` as scripts declare property
types: `number`, `list:whole`, `map:text:number`, `prefab`, `data`…), its `menu` and its
`description`, and
`data.shape.set` (`{path, shape}`) writes them (a field's `overridable` needs its `range`; shape
version 4). A shape's `menu` (`Enemies/Enemy Type`: up to four
names separated by `/`) is where the Project panel's Create menu offers a new data file of it, as
Add Component lists a script by its menu path; `data.shape.menus` lists the project's shapes that
name one (`{shapes: [{path, menu, description}]}`); the entry's second line is the shape's
`description`, or which shape it is when it has none. A field of one text or whole number may take
its choices from an enum (`choicesFrom`, see below). Shape files are version 3 since `choicesFrom`
and version 2 since `menu` and `description`; older versions still read. `data.get` (`{path}`) returns a data file (`{shape, values}`), every
field of its shape as it reads (`fields: [{name, type, value, set}]`) and what does not read as
written (`problems`); `data.set` (`{path, data}`) writes a whole data file and `data.field.set`
(`{path, name, value}`) one field, refusing a name the shape lacks or a value that does not fit it
(`value: null` returns the field to its default). Values are written as `data.get` shows them; a
list or map may also be a plain array or object (`{}` for an empty map), in a shape's defaults
(`data.shape.set`) and in the values of a field the shape has. A text holds up to 65536 bytes (a
map's keys 1024). A value that is refused says which, and why: the field and its type, the item or
key, and a text's length against the limit (`value nodes (map:text:text): the value under "start":
the text is 70000 bytes; the limit is 65536`). Data files are version 2 and shapes version 5 since
the longer text; older versions still read. All of them stay inside the read and write roots,
and none records an undo step. Play reads every data file when it starts and never writes them.

Enums (`.benum`) are named lists of choices a whole project shares, such as a difficulty's Easy,
Normal and Hard. `asset.create` with kind `enum` makes one with two names to rename;
`enum.get` (`{path}`) reads its names (`{values, flags}`) and `enum.set` (`{path, values, flags?}`)
writes them all, in order: at most 256, each 1 to 64 characters on one line with no spaces around it,
no two alike. An enum of flags (`flags: true`) lets a value hold any of its names at once: a whole
number holds the sum of their bits (the first name 1, then 2, 4 and on), a text their names in the
enum's order joined by `, `; it has at most 31 names, none with a comma. `enum.set` without `flags`
keeps what the file had. Visual scripts work on such whole numbers with Has Flags, Add Flags and
Remove Flags.
Both stay inside the read and write roots and record no undo step. A data field, a visual script
property or a Rust script's layout item of one text or whole number names an enum by its path in
the project (`choicesFrom`); the Inspector then offers its names. A text keeps the name chosen, a
whole number its place (0 first). A name renamed or removed leaves the values that held it as they
were: the Inspector shows such a value as not a choice. `choicesFrom` and `choices` do not mix.

Layers: `scene.object.setLayer` (`{ids: [id], layer: name | number}`) puts objects on one of the
project's 32 layers (Default 0, Player 1, Triggers 2, the others as `project.settings` names them
under `layers.names`); `layers.apart` lists the pairs whose objects pass through each other in
play. `physics.raycast`, `physics.castShape` and `physics.overlap` take `layers` (names or
numbers) to look only on those; a name the project has not given is refused with the names it has.

Switching objects on and off: `scene.object.setActive` (`{ids: [id], active: true | false}`, at most
10,000, one undo step) sets each object's Active switch and returns `{changed}`, how many changed.
An object is on in the world only while it and every object above it are switched on; one that is
off is not drawn or heard (meshes, sprites, lights, particles, sounds, interfaces, Camera Pictures,
reflections), has no physics body (`physics.raycast` and the others pass through it), is skipped by
navigation, and its scripts and behaviour trees wait (`docs/script-abi.md`, *Messages*). The scene
file keeps `"active": false` on an object switched off (scene version 85; objects of older files are
on), and a prefab copy keeps it as its own change. `scene.object.inspect` gives `active` (its own
switch) and `activeInWorld`, and `scene.objects` marks an object switched off with `active: false`.
In play, a switch changes the game only: it records no undo step, leaves the file unchanged and is
put back when play stops; a body switched on comes back at once, so a ray cast right after meets it.

A project chooses the modules it uses (`docs/modules.md`): today `render3d` (3D Drawing: meshes,
lights, particles, model animations), `render2d` (2D Drawing: sprites), `physics` (3D Physics),
`physics2d` (2D Physics), `lights2d` (2D Lights), `tilemap` (Tile Maps), `audio` (Sound), `gameplay` (Player Control, Game Rules, Player Start)
and `streaming` (World Streaming). A visual script node or a command two modules add (contacts,
pushes, velocities, `physics.raycast`) stays while either is on.
`project.modules` lists every module with whether the project uses it (`on`), whether this build
has it (`built`), the part of a game it belongs to (`area`: `3d`, `2d`, `world`, `gameplay` or
`sound`, as the Modules window groups them), what it adds (component keys, visual script node kinds, command ids), how many
objects of the open scene use its components, and `problems`: what the scene keeps of modules that
are off, and `starts`: the starting points a new project can take (`{id, name, description,
modules, sample}`). `project.modules.set` (`{modules: [id]}`) writes the list to the project file (format
version 11; version 12 adds the drawing modules to an older list, as both drew before); a module comes with the modules it needs (returned as `added`), so one can be turned on at any time; it refuses unknown ids. `project.new` takes a
starting point as `start` (`3d`, `2d`, `largeWorld` or `empty`: its first scene and its modules) and
the starting list as `modules` (the starting point's, or every module when neither is given); a 2D
start opens a scene of sprites under a camera in whole pixels, with 2D Physics: the player falls
onto the ground. `sample: true` adds the starting point's small game in `sample/` (a sample scene,
its visual scripts and a README) and opens its scene instead: for `3d` and `largeWorld` a ball the
Move actions roll and Jump lifts, collecting spinning gems in a walled yard; for `2d` a sprite that
walks and jumps over platforms at night, collecting coins by the light of 2D lights, with a camera
that follows. `empty` has none and refuses it. A project file without a list uses
every module. While a module is off its commands refuse (disabled, naming the module),
`scene.component.add` refuses its components and `graph.node.add` its nodes, and play mode leaves
it out: no physics world, sounds silent, no meshes or sprites in the views, the player and
`scene.render`, Player Control and Game Rules idle, Streamed Areas empty.
Data that uses it is kept as written and comes back when the module is on again; play mode says
what it left out in the console.

`settings.game.scriptFuel` in `project.settings.set` (project format 14) is how many WebAssembly
instructions one call of a script may run before the script is stopped: 100,000 to 1,000,000,000,
10 million unless set (see `docs/script-abi.md`).
`settings.graphics` in `project.settings.set` sets how every scene's shadows are drawn, in the
editor's views, `scene.render` and the exported game: `shadowResolution` (texels per side of each
shadow map: 512, 1024, 2048 or 4096), `shadowCascades` (how many maps a sun's shadow is split
into by distance from the camera in a large scene, 1 to 4), `shadowDistance` (how far a sun's
shadow reaches from the camera, in world units; 0 for the whole scene) and `shadowLights` (how
many lights cast shadows at once, 1 to 4, sun-like lights first). Project format version 7.
`multisampling` (project format 13; 4 unless set) is the samples drawn for each pixel's edges: 1
(off), 2, 4 or 8; more is smoother and costs more GPU memory and time. Files before format 13 say
`true` (4) or `false` (1). A GPU without the count draws the most it has below it; `scene.render`
then says so in its `warnings`.

`play.lighting` changes the scene's lighting while the game plays, as scripts do (`lighting_set`):
`{"skyColor": [0.1, 0.1, 0.3], "ambient": 0.4, "sun": false}` sets those values until play stops, and
`{}` only reads them; it returns `{lighting}` by the same names. The lighting asset does not change.

`game.state` (`{prefix?}`) gives the values scripts keep in the game's state (`set_game_value`,
`set_player_value`, `set_saved_value`): `{playing, game, players: [{object, name, values}], saved,
savedFile, savedProblem, outcome}`; with `prefix`, only the values whose names start with it.
Outside play mode only the saved values exist. While the game plays, `game.state.set` (`{name,
value, player?, saved?}`, or `{values: {name: number}, ...}` for several at once, all or none) sets
them as scripts do, so a test can start the game in the middle of an act.

`play.message` (`{name, value?, id?}`) sends the scripts of object `id`, or of every object, a message
while the game plays, as an Inspector button of a script does. A script's description may lay out its
Inspector card (`inspector`, see `docs/script-abi.md`); `graph.property.set` takes a visual script
property's `inspector` options, `choicesFrom` among them (graph version 10) and `overridable`
(graph version 14: with a `range`, dragging and the slider keep to it but a typed value may go past
it), and `graph.get` gives them back in each of the graph's `properties`. Commands and play keep a
value as set, past its range or not; the range is the Inspector's.

`prefab.open` (`{path}`) edits a prefab on its own: the scene (and its undo history) waits
underneath, and the open scene's commands then act on the prefab's objects, its root at the origin.
Prefabs open inside one another; `session.open_prefabs` lists them. `prefab.save` writes the
innermost one to its file, and `prefab.close` (`{discard?}`) goes back a level, refusing unsaved
changes unless `discard`; the copies underneath then follow the file, keeping their own changes.
While a prefab is open, play mode, saving the scene and opening another scene or project wait.

Object ids stay from session to session: the scene file holds every object's id, also those of the
objects inside placed prefab copies, and an agent can keep them. When a scene opens, its copies
update from their prefab files, and each object the file still has keeps its id: the one at the
same place among the copy's objects (in hierarchy order) whose names' path from the copy's root
(`Bulb`, `Shade/Cord`) is the same, or else the only one with that path. An object a prefab file
gained since gets a new id, which the scene keeps once saved; one whose place and path both
changed (renamed and moved in its prefab) gets a new one too. To find such an object again,
`scene.object.find` (`{name, parent?}`) looks it up by name below the copy's root.

A variant is a prefab made from another, its base (scene format 69). `prefab.variant.create`
(`{base, path}`) writes a new `.bprefab` that names its `base` and keeps only its `changes`: changed
fields of the base's components (`values`, each `{object, component, fields}`, or `value` for a
whole component the base lacks), `removedComponents`, `removedObjects`, `moved` (base objects under
another parent), `added` (its own objects) and `order` (scene format 74: `{parent, children}`, the
base's children of a parent in the variant's own order; the listed children take the places they
had in the base, so ones the base adds later keep theirs). Objects are named by their ids in the base's file,
which opening, saving and `scene.prefab.apply` keep; objects inside a copy of another prefab are
matched by their place in it. Reading a variant reads its base (which may be a variant too) and
makes its changes, so a change to the base reaches the variant and its placed copies; a change
that no longer fits (its object went) is left out, and a variant made from itself is refused.
`prefab.open` of a variant returns its `base`; saving it, or applying a copy of it, writes only what
differs from the base. In the open variant, `prefab.variant.revert` (`{id, component, field?}`)
gives a component or one field the base's value again (an undo step) and `prefab.variant.apply`
(the same params) writes it to the base's file instead; `prefab.variant.changes` (`{path?}`) lists
the changes of the open variant or of a file, with its `bases` nearest first. The base of an open
variant cannot be opened on top of it. The base's files are checked against the confinement roots.

A post-processing asset (`.bpost`) says what a camera does to the drawn picture: `toneMapping`
(`enabled`, `exposure`), `bloom` (`enabled`, `strength`, `threshold`), `color` (`enabled`, `contrast`,
`saturation`, `lookup`, `lookupStrength`), `vignette` (`enabled`, `strength`, `smoothness`), `depthFog` (`enabled`, `color`,
`start`, `end`), `occlusion` (`enabled`, `strength`, `radius`: ambient occlusion, worked out from the
shapes' surfaces and blurred over each surface, darkens only the light from all around, the diffuse
part and a surface's reflection as much as it is rough, so mirrors and the light of lights stay), `reflections` (screen reflections:
`enabled`, `intensity` 0 to 1, `maxDistance` 0.1 to 1000 world units, `steps` 4 to 128, how far a ray
may search; post-processing version 4, off in older files; see Reflection Volumes below) and `antialiasing` (`off`, `fast`: each
pixel blended with its neighbours where they differ sharply, or `fine`: along each edge's direction,
sub-pixel steps too, never past the colours around the pixel; post-processing version 3, where `true` and `false` still read as fast and off). `post.get`
(`{path}`) reads one and `post.set` (`{path, post}`) writes it, inside the write roots; `asset.create`
with kind `postProcessing` makes one. `scene.settings.set` takes `postProcessing` (the scene's asset),
a Camera component's `postProcessing` field names its own (used by the Game view, the player and
`scene.render` through that camera), and `settings.graphics.effects` in the project settings turns
effects off for every scene (project format 8; scene format 18).

`color.lookup` names a colour lookup image (post-processing version 2): N squares of N by N pixels
side by side (N² wide, N high, N from 2 to 64), one square per step of blue, red across each square
and green down it, all as sRGB. It maps each colour, after contrast and saturation, to the colour
found there, blended by `lookupStrength` (0 to 1). `post.set` refuses an image of another size and
warns of one not there yet. `post.lookup.neutral` (`{path, steps?}`, a `.png`, steps 16 unless given)
writes one that changes no colour, to recolour in an image editor; it returns `{path, relative}` and
does not write over a file.

A Model Animation component (`modelAnimation`, scene format 23: `{animation, playing, looping,
speed}`; format 25 adds `states`, `rootMotion`, `rootJoint` and `events`) plays one of the animations
of the object's glTF model, by name (empty for the first), from when the view's clock starts: nodes
move by their translation, rotation and scale keys, parts without a skin follow their node and
skinned parts their joints (up to four a vertex), skinned on the GPU. In play mode, and with the
`animation.*` commands, clips also fade, mix, play in layers, run as animation states, mark events
and move the object by root motion (`docs/animation.md`). Cubic spline keys are joined in straight lines.
`asset.info` lists a model's animations and their lengths, and its morph targets.
A model's morph targets (Blender's shape keys) move some of its vertices by their weights: targets
of different meshes with the same name (Blender's `targetNames`) are one, the file gives each a
weight, its animations' weight keys move them (mixed, faded and layered as the nodes are), and a
Mesh's `morphs` (`{name: weight}`, -100 to 100; scene format 43) hold some at a weight of their own
over both. The Inspector's Mesh card has a row for each, with Release to give a held one back.
Scripts hold and release them in play mode (`morph_set`, `morph_clear`, `docs/script-abi.md`).
The renderer mixes them on the CPU into a copy of the model for each object, made again only when
the weights change; a skinned model's bound pose moves with them before skinning. A flat-shaded
model's morphs move its vertices but keep its normals.

A Mesh draws its `model` and nothing else (scene format 54 took away its `shape`, and a Scatter
layer's): the basic shapes are model files every project holds, `shapes/Cube.glb`, `Sphere.glb`,
`Plane.glb` and `Quad.glb`, each one unit across and centred on its origin, which `project.new`
writes and `project.open` writes into a project from before format 20 where they are missing (where
the session may not write there, the console says so and the project opens all the same). A Mesh
added without values names `shapes/Cube.glb`. A scene or prefab from before format 54 gets its
shape's file as its model where it named none. When a model path is one of the shapes' files and
the file is not there, the engine draws, collides and navigates with its own copy of that shape,
and says so: in `scene.render`'s `warnings`, in play's problems for a Collider shaped by it, and in
the Inspector. A model that cannot be read otherwise draws a cube, as before.

A Mesh's `still` (scene format 48) says it never moves: the renderer joins the still shapes that
look the same (the same material graph or none, the same colour, metallic, roughness and the
model's own look) within one 32-unit cell of the world into one mesh and draws them in one call.
The merged mesh is made again only when one of its shapes moves or changes. See-through shapes merge
with each other, farthest from the camera first, made again when the camera's move changes that
order. Selected shapes and models with levels of detail, morphs or a skeleton draw on their own.
Picking and the frame's objects are unchanged.

Shapes covered by others are left out of the camera's view (they still cast shadows): each frame
the largest solid, closed and convex shapes in view, as their model's triangles say (up to 32),
cover a 128 by 72 picture of the screen, and a shape whose box is behind that picture wherever it
shows is not drawn. `settings.graphics.hideCovered` (true unless set; written to the project only
when false) turns it off for the editor's views, `scene.render` and the exported game, and
`profile.frames` gives `hidden`, how many were left out.

A Particle Emitter component (`particleEmitter`, scene format 19) starts particles while the game
plays: its cycle (`playing`, `looping`, `duration`, `rate`, `burst`, `maxParticles`), where they start
(`shape`: `point`, `sphere`, `cone` or `box`, with `radius`, `angle` and `boxSize`), how they live
(`lifetime`, `speed`, `gravity`, `drag`, `spin`, and size and colour at the start, middle and end of
their life; `sizeKeys` and `colorKeys`, points `{at, size}` and `{at, color}`, replace start, middle
and end when there are any; `shape: surface` starts them on the object's own mesh) and how they draw (`render`: `sprite`, `stretched` or `mesh` with `meshShape`; `image`,
`flipbookColumns`/`flipbookRows`, `material`, `blend`: `alpha` or `additive`; `space`: `world` or
`local`). `onGpu` (scene version 47) moves and draws them on the GPU, so `maxParticles` and `burst`
go up to 1,000,000 and `rate` to 1,000,000 a second; an emitter drawn as `mesh`, with a `material`,
or in a game without 3D Drawing (as sprites) stays on the CPU. Blended (`alpha`) particles on the
GPU are sorted on the CPU every frame, the farthest drawn first, when the emitter's `maxParticles`
is at most 4096; an emitter with room for more draws them in the order they started, and
`profile.frames` counts such emitters (`unsorted`). `play.status` counts the particles
alive; scripts start, stop and burst emitters.

A Spline component (`spline`, scene format 55: `{points: [{position, in, out, mode?, roll?}], closed}`;
`mode` and `roll` since format 60) is a curve
through its points in the object's own space, each handle an offset from its point; the Splines
module (`docs/modules.md`) measures and draws it. `spline.get` (`{id}`) reads it with its world
length. The edits are one undo step each and take the same values the Scene view's Edit Spline tool
sends, so an agent can do whatever the editor does: `spline.point.add` (`{id, after?, position?,
world?}`; with no position, halfway along the segment after `after` keeping the curve's shape, or
past the end), `spline.point.remove` (`{id, index}`, two points are the fewest),
`spline.point.move` (`{id, index, position, world?}`), `spline.handle.set` (`{id, index, handle:
"in"|"out", offset? | end?, free?}`: an offset in the object's space or where the handle's end goes
in the world; on a smooth point the other handle turns opposite, keeping its length, unless free;
a corner point becomes free), `spline.point.set` (`{id, index, mode?: "corner"|"smooth"|"free",
roll?}`: corner handles point a third of the way to the neighbours and follow them, smooth ones are
put on one line; the roll, in degrees, turns the up about the curve, eased to the next point's) and
`spline.closed` (`{id, closed}`). `spline.snap` (`{id, indices?, offset?, distance?}`) drops points
straight down onto the colliders and Terrains below them (physics rays, passing through the
spline's own object and those inside it), raised by `offset`, in one undo step, returning `{moved,
missed}`; it needs a physics module. A drag merges its moves into one step (the merge key of
`execute_merging`). `spline.sample` (`{id, distance? | fraction?}`) and `spline.nearest` (`{id,
point}`) answer in world space: `{position, direction, up, distance, length}`, and `gap` for the
nearest. Follow Spline (`followSpline`: `{spline, speed, start, repeat: "loop"|"once"|"backAndForth",
facing: "none"|"forward"|"flat"}`) moves its object along a spline in play mode, its parent's when
`spline` is empty, else the first object of that name; Spread Along Spline (`spreadAlongSpline`:
`{spline, model, prefab, color, spacing, start, align, scale}`) draws copies along one, its own
object's when `spline` is empty; `spline.spread.makeObjects` (`{id, collider?: "none"|"box"|"mesh"|
"convex"}`) turns them into child objects where they were drawn (a Mesh with a Collider, or a
linked copy of the prefab), removing the component, in one undo step, at most 2000. Bend Along
Spline (`bendAlongSpline`: `{spline, model, material, color, fit: "repeat"|"stretch", scale: [across,
up], collides}`) bends a model along a spline, the model's length along its Z (its -Z front going
the way the spline runs), repeated at its own length or stretched once; `spline.bend.get` (`{id}`)
reads how it is laid: `{copies, wanted, vertices, triangles, limit, capped, pieces, message, bounds}`. It is
drawn in pieces of at least 32 units along the spline (at most 256), each left out when out of view. Past
250,000 vertices it lays fewer copies and says so. With `collides`, physics meets it as a fixed
triangle surface built when physics starts. Without the module the commands refuse and the
components do nothing.

A Terrain's height map is a `.bterrain` file of its own (`terrain.create`; the Inspector picks it
among the project's height maps). `terrain.sculpt` (`{id, tool, points, radius, strength,
falloff?, height?}`) shapes it with `raise`, `lower`, `smooth` and `flatten`, and cuts holes with
`cutHole` (filled again with `fillHole`): a cell with a hole at a corner is not drawn, has no
collision and grows no scattered things, and `terrain.sample` gives `hole: true` and no `y` there.
`terrain.split` (`{id, tiles}`) cuts a Terrain into tiles by tiles a side (2 to 16), each a Terrain
with its own `.bterrain` next to the map (`<map>-tile-<x>-<z>.bterrain`, refused if one is there),
placed side by side under the same parent where its part of the ground was; the object keeps the
rest of its components. `terrain.sculpt` and `terrain.paint` on a tile also work on the tiles beside
it that the brush reaches (same parent, turn, scale, level and height), in the same undo step, and
make the edges they share agree. `stream.split` with the tiles' size as `cellSize` streams them; a
Terrain that arrives during play is ground for physics from the next step.
`terrain.import` (`{id, path}`) sets the heights from a PNG inside the readable folders, its
brightness the height (8 or 16 bits a sample; a colour picture's red), stretched to the map's
samples; it keeps the painting and the holes, and is one undo step. The map file is version 2 (it
keeps the holes); version 1 files still read. `scatter.paint` takes `onto: "surfaces"` to drop each
thing onto whatever is under it (a Terrain or any object's Mesh, by its model's triangles) instead
of the Scatter's own ground, keeping the way the surface faces under each (`paintedUp`) for a
layer that follows the slope to lean with. A Scatter layer's `wind` sways it in the mesh shader (not at time 0, so
`scene.render` pictures stay still), `cardDistance` and `cardImage` draw far ones as upright cards
turned to the camera (without an image, pictures taken round the model), and `collisionRadius` gives each an upright cylinder in 3D physics, built
when physics starts (also for `physics.raycast` outside play), at most 50 000 in a scene.

The profiler records while asked: `profile.start` and `profile.stop`, `profile.clear`, and
`profile.frames` (`{last?}`) returning each play step's milliseconds by part (`scripts` with
`byScript`, slowest first, `physics`, `streaming`, `sound`, `particles`), what the Game view or the
player drew (`extract`, `draw`, `drawCalls`, `triangles`, `meshBytes`, `imageBytes`, `hidden`), and the
average. It keeps the last 3000 frames. The player's `--profile <file>` records and writes them
when the game closes. `gpu` is the GPU's own time for a frame, measured with timestamp queries a frame
or two behind; `gpuMeasured` is false where the graphics device gives none (some drivers offer
them and write only zeros), and both are null before a view has drawn. `profile.readout`
(`{show?}`) shows or hides the Frame Readout over the Game view and returns `{shown}` with, while
it shows, the numbers it shows: `frames`, `fps`, `frameMs`, `slowestMs` over the frames the Game
view drew in the last half second, and `drawCalls`, `triangles`, `gpuMs`, `scriptsMs`, `physicsMs`,
`soundMs`, `meshBytes`, `imageBytes`; it gathers them, recording or not, only while it shows. The
player's `--frame-readout` (in a browser, `?frame-readout` after the page's address) shows it over
the game with every row. With
no view drawing (headless) `frames` is 0 and the times are null. `HeadlessGpu` and the
windows take `WGPU_BACKEND` and `WGPU_POWER_PREF` to choose another adapter.

Files come into a project with `asset.import` (`{files, folder?}`): models (`.glb`, or `.gltf`, `.obj` or `.fbx` with
the files it names, which then get a folder of their own), images (`.png`, `.jpg`, `.exr`) and sounds
(WAV, Ogg Vorbis, FLAC, MP3 and others). Each is
read first, so a file that cannot be read says why and nothing is copied; a name already taken gets
a number, and a file already in the project stays where it is. The files must be inside the read
roots. Models and images get import settings beside them (`robot.glb.bimport`), read with
`asset.importSettings.get` and written with `asset.importSettings.set` (`{path, settings: {model?:
{scale, upAxis: "y" | "z", objects?, detailSize?}, image?: {mipmaps, colorSpace: "color" | "data", compression: "none" | "bc1" |
"bc3", sharp}, sound?: {stream}, font?: {ranges: ["digits" | "latin" | "latinExtended" | "greek" | "cyrillic"], text?,
atlasSize: 256 to 4096, atlas: "distance" | "coverage"}}}`, import settings version 4); scenes using the file read it again.
Fonts (`.ttf`, `.otf`; see [fonts](fonts.md)) have their own commands: `asset.font.list` (each font's names,
weight, slant, glyphs and whether its maker lets a game carry it), `asset.font.rebuild` (`{path}`: bakes
its atlas into the project's `.build/fonts` now) and `asset.font.covers` (`{path, text}`: the characters it
lacks); `scene.file.place` puts one in the scene as a Text Label. A sharp image shows its pixels
sharp when drawn larger, for pixel art. A glTF model whose nodes are named for levels of
detail (`Rock_LOD0`, `Rock_LOD1`, …; a node without such a name is in every level) draws a simpler
level when it covers less of the screen's height than `detailSize` (0.4 unless given), and each
further level below half the size of the one before; placed as objects, a node's simpler levels come
with its object instead of being objects of their own; animated and skinned models have levels
too, posed alike. Over the last fifth of a level's sizes the fuller level before it still draws,
the two dithered into each other, so the switch is not seen. A data image is read as stored numbers, not as
sRGB colour (a model's normal and metallic-roughness images always are). BC1 and BC3 keep the image in
4 x 4 blocks on the GPU (half a byte or a byte a pixel) where the device reads them, else as it is;
they need sides in multiples of 4, which the command checks. A streamed sound is read from its file as
it plays (WAV, AIFF, MP3, Opus and AAC; Ogg Vorbis and FLAC are always loaded whole, and the command
refuses streaming them), so long music neither waits to be decoded nor takes memory to hold. A file
brought in starts with the project's import defaults, `settings.import` in `project.settings.set`
(`{image, model, sound}`, each as above; project format 15), which Project Settings > Import edits;
files already in the project keep their own. `asset.importSettings.applyDefaults` (`{folder?, kinds?:
["image" | "model" | "sound"]}`) writes the defaults into the settings of every such file in a folder
and the folders in it (the whole project when left out) and returns `{changed: [{path, note?}]}`; an
image whose sides are not multiples of 4 stays without block compression and a sound that cannot
stream stays loaded whole, each with a note. Then
`scene.file.place` (`{path, parent?, index?, position?, asObjects?}`) puts a model or a sound in the
scene as an object, and `scene.image.apply` (`{id, image}`) shows an image on a sprite, or on a mesh through a
new material made beside the image. Dropping files on the editor runs the same commands.
With `asObjects` (by default the model's import setting `objects`), a glTF model (`.glb`, `.gltf`)
becomes one object for each node of the scene the file opens with, under a root named after the
file: each with the node's name (unnamed nodes are "Node 3", repeated names get " 2"), its place in
the hierarchy and its transform, and a node with triangles draws them through its Mesh (`mesh.node`
names the node; scene format 41). The root is a copy linked to the model as to a prefab
(`prefab.source` names the model), so `scene.prefab.revert` reads it again and the copy keeps its
own changes, matched to the nodes by their names, so nodes added to or removed from the file do not
move them; `scene.prefab.apply` and `prefab.open` refuse a model, which is changed where it was
made. A model with animations or skins stays one object, as its parts move together.
A node's light (glTF `KHR_lights_punctual`) becomes a Directional Light (with shadows), a Point
Light or a Spot Light, and its camera a Camera. glTF gives light in photometric units, candela for
point and spot lights and lux for suns; the engine's intensity is radiometric, watts per steradian
or per square metre, the units Blender's own strengths come from, so the file's value is divided by
683 lumens per watt (`bayleaf_assets::LUMENS_PER_WATT`). A light without a range reaches where it has
fallen to a hundredth of the light a unit away; ranges and camera distances are scaled as the model
is. A spot light's cone is twice its outer angle, its softness the part of it outside the inner one.
A light that cannot be (a negative intensity) or a camera without a usable view is left out.
A node's custom properties (glTF `extras`; Blender writes an object's custom properties there when
its exporter includes them) set up its object:

| Property | Value | Becomes |
| --- | --- | --- |
| `collider` | `box`, `sphere`, `capsule`, `convex` or `mesh` | A Collider; a box, sphere or capsule fits around the node's triangles |
| `trigger` | true (or 1, "yes") | The collider (a box when `collider` is not given) notices instead of blocking |
| `friction`, `restitution` | numbers | The collider's |
| `body` | `dynamic`, `kinematic` or `static` | A Rigid Body, with `mass` (a number) |
| `tags` | text, the tags split by commas | Tags |
| `prefab` | a `.bprefab` path | A copy of the prefab placed under the object |
| `script` | a `.wasm` or `.bscript` path | A script; every other property is one of its property values |

A node whose name ends with `_collider` (before the `.001` Blender adds to a repeated name) is a
collider only, drawn nowhere: its triangles are its Mesh collider's shape (`collider.node` names the
node; scene format 42), or the `collider` property's shape around them. What cannot be used (an
unknown shape, a property the engine does not read on an object without a script) is said in the
console and in the result's `notes`.
`scene.prefab.update` (`{sources?}`) reads every copy of the given prefab or model files (every
copy when left out) again, keeping their own changes, and returns `{updated, problems}`; the editor
runs it when a model placed as objects is exported again, as scenes do when they open.
`scene.mesh.materialGraph` (`{id, part?}`) turns the own material of the model a mesh draws into a
material graph beside the model, writes the images it reads as PNG files beside it (an image that
holds plain numbers gets import settings saying so), and makes the mesh use it; it returns
`{material, images, leftOut}`, where `leftOut` names what a material graph cannot do yet (a normal
map, occlusion, cutting out by alpha, hidden back faces, unlit, the second texture coordinates) and
the console says the same.

Tile maps (the `tilemap` module) paint tiles cut from an image onto a grid. A tile set (`.btileset`,
version 5: `{format, version, image, normal?, tileSize, columns, rows, solid, oneWay?, clips?, pivot?, pixelsPerUnit?,
sequence?, groups?, animated?}`; older versions read as before) cuts its image, relative to
the project folder, into tiles of `tileSize` pixels, numbered across and then down from 0, leaving
out a part tile at the right or bottom edge. `tileset.create` (`{image, tileSize?, path?}`, 16 by 16
unless given; the path is the image's with `.btileset` unless given) writes one and does not write
over a file; an image of the same size beside it named like it with `_normal` (`walk_normal.png` for
`walk.png`) becomes its normal map. It returns `{path, relative, columns, rows, normal}`.
`tileset.get` (`{path}`) reads one, `tileset.solid.set` (`{path, tiles, solid}`) marks tiles solid
or not, refusing a tile past the last, and `tileset.normal.set` (`{path, normal}`, `""` for none)
gives it a normal map, refusing one of another size than its image. `tileset.oneWay.set` (`{path,
tiles, oneWay, angle?}`) makes solid tiles solid from one side only (`oneWay`, each `{tile, angle}`
by tile, tile set version 5), as a one-way Collider 2D: bodies land on the side `angle` turns the
tile's top to (degrees counter-clockwise) and pass through from the others, and a Character 2D
drops down through them when a script asks (`character_drop_through`, the Drop Through node). It
makes the tiles solid too; `oneWay: false` leaves them solid from every side, and a tile made not
solid by `tileset.solid.set` stops being one-way. It returns `{oneWay, solid}`.

A tile set's joined groups (`groups`, each `{name, kind, tiles}`) choose a cell's tile by which of
its neighbours are of the same group. `kind` is `sides` (16 patterns: which of the four sides meet
a cell of the group) or `sidesAndCorners` (47 patterns: a corner counts only when both its sides
do); `tiles` lists `[pattern, tile]` sorted by pattern, where a pattern adds 1 for the neighbour
above, 2 above right, 4 right, 8 below right, 16 below, 32 below left, 64 left and 128 above left
(up being +y). `hex` (64 patterns, tile set version 5) is for hexagonal grids: its six bits go
counter-clockwise from the first side right of the cell's middle, on a pointy-top grid 1 east, 2
north-east, 4 north-west, 8 west, 16 south-west, 32 south-east, on a flat-top grid 1 north-east, 2
north, 4 north-west, 8 south-west, 16 south, 32 south-east. A pattern without a tile takes the tile
of the nearest one the group has (fewest neighbours different, then the lowest pattern). A group's
`variants` (`{pattern, tile, weight}` sorted by pattern, each for a pattern with a tile of its own,
weight above 0 and at most 1000) are shown now and then in place of the pattern's tile, by weight
against its 1; a cell picks by a hash of its place, so it shows the same one whenever it is painted.
A group's `joins` names other groups of the set whose tiles count as its own around its cells, so
grass runs on into water without an edge while the water keeps its own. `tileset.group.set`
(`{path, name, kind, first?, tiles?, variants?, joins?}`) makes or replaces the group `name`: with
`first` the kind's patterns take the tiles in order from it (the order `JoinKind::patterns` lists,
rising), then each `[pattern, tile]` in `tiles` replaces or adds one, and a group replaced without
`variants` or `joins` keeps its own; it returns `{group}`. `tileset.group.remove` (`{path, name}`)
also takes the group out of the others' `joins`, and returns the names left (`{groups}`). Animated tiles (`animated`, each `{tile, frames}` with `frames` a list of
`{tile, seconds}`, at most 256, each at most an hour) show their frames in turn wherever the tile is
painted, by the play clock in play and by the editor's clock in the Scene view.
`tileset.animation.set` (`{path, tile, frames}`; empty `frames` makes the tile still) returns the
tiles animated (`{animated}`). The three check the path like the other file commands.

A sprite sheet can be made from the numbered images an art tool renders (`walk_0001.png`,
`walk_0002.png`, …; `walk_normal_0001.png` or `walk_0001_normal.png` are their normal images).
`asset.sequence.import` (`{from?, path?, rate?, pivot?, pixelsPerUnit?, viewWidth?}`) takes `from`, a
folder (every sequence in it) or one frame (its sequence), trims the clear border all the frames
share, packs them into a PNG with a `_normal` PNG when there are normal images, and writes a tile set
(the folder's or sequence's name, beside the frames, unless `path` is given) with a clip per sequence
(`clips`, at `rate` frames a second, 24 unless given), the `pivot` the object stands at (shares of
the rendered frame, x from the left and y up from the bottom; the centre unless given, kept as a
share of the trimmed tile), and `pixelsPerUnit` (or `viewWidth`, the scene units the render's
orthographic camera saw across, which gives it). The tile set records where its frames came from
(`sequence: {from, rate, pivot}`), so the same call with only `path` packs them again, keeping the
settings and the events marked on the clips' frames; it writes over no other file. It returns
`{path, relative, image, normal, clips, frames, tileSize, columns, rows}`. A Sprite Animation whose
own `clips` are empty plays its sheet's, and `scene.file.place` with a tile set that has clips makes
a Sprite with a Sprite Animation playing it, sized by its pixels per unit (a tile set without clips
makes a Tile Map).

A normal map says which way each pixel of a sprite faces (red to the right, green up the image,
blue out of it, as an art tool's normal pass renders it; read as plain numbers whatever the image's
colour space). A Sprite's `normal` (scene format 44) is its image's; a Sprite Animation's sheet and a
Tile Map's tile set use the tile set's own, cut like its image, and a sheet without one keeps the
sprite's. Point and spot 2D lights stand a quarter of their radius out of the plane and light each
pixel by how much it faces them, measured against a flat pixel: a flat pixel takes what it would
without a normal map, one turned toward the light up to twice that, one turned away none. The
global 2D light is not changed by it. A mirrored sprite's normals turn with it.
A Sprite's `material` (scene format 60) names a `.bmaterial` whose graph works out the sprite's
colour in the 2D path (`docs/graphs.md`): Object Color reads the sprite's colour times its image,
and the result takes the light of 2D lights, turned toward or away from them by the Material
Output's Normal (a sprite with a material keeps no normal map of its own). A
material that reads 3D lights (Main Light, Other Lights) is left out for sprites, and
`scene.render`'s `warnings` say so.
A Tile Map component (`tileMap`, scene format 56: `{tileSet, cellSize, color, layer, order, grid,
tileLayers}`) draws each painted cell as a quad in the 2D path, ordered like a sprite by `layer` and
`order`, then by tile layer (the first draws first), then, where tiles overlap, rows farther up
before nearer ones. `tileLayers` (1 to 32) are each `{name, visible, color, collides, cells}`:
`cells` lists `[x, y, tile]` sorted by y, then x, `color` multiplies the map's, a hidden layer draws
nothing, and only layers that collide make colliders; at most 262,144 cells in all. A map of an
older scene (formats 33 to 55, `cells` in place of `tileLayers`) opens with one layer, "Layer 1".
`grid` is `square` (cell (x, y) spans x to x + 1 cells across and y to y + 1 up from the object),
`isometric` (diamonds `cellSize` wide and tall; x goes up and right, y up and left, cell (0, 0)'s
bottom corner on the object), `isometricStaggered` (the same diamonds in rows half a cell apart,
odd rows shifted right by half a cell, so a rectangle of cells fills a rectangle; neighbours lie as
on `isometric`, north up and left; scene format 63), `hexPointyTop` (odd rows shifted right by half a cell; rows ¾ of a
cell apart) or `hexFlatTop` (odd columns shifted up by half a cell; columns ¾ of a cell apart). On
grids other than square a tile is as wide as the cell and stands on the bottom of the cell's box, so
a tile taller than the cell reaches over the ones behind it. Without a tile set cells draw in the
plain colour. `tilemap.paint` (`{id, tile, cells?, from?, to?, tileLayer?}`; `tile` null empties;
the layer's index, 0 unless given) paints the cells listed and every cell of the rectangle between
the corners `from` and `to`, at most 65,536 a call, refusing a tile past the tile set's last; it is
one undo step and returns how many cells it painted. `tilemap.joined.paint` (`{id, group, cells?,
from?, to?, tileLayer?}`) paints the cells with the joined group `group` of the map's tile set, or
empties them when `group` is null, and turns their neighbours: painted cells and the neighbours of
the group (and of groups joining it) take the tile their pattern picks, or one of its variants, and
erasing turns the neighbours of any group. It returns how many cells changed (`{changed}`) and
refuses a group whose kind does not fit the grid (`hex` on hexagonal grids, the others on square
and isometric ones). `tilemap.cells` (`{id,
from?, to?, tileLayer?}`) lists one layer's painted cells, inside the rectangle when given, with the
map's `grid` and its layers' names. `tilemap.locate` (`{id, at?, cell?}`) gives the cell under the
world point `at` (`{cell}`) and the world centre of `cell` (`{centre}`). `tilemap.layer.add` (`{id,
name?, index?}`; "Layer N" and the top unless given), `tilemap.layer.remove` (`{id, tileLayer}`;
never the last), `tilemap.layer.move` (`{id, tileLayer, to}`) and `tilemap.layer.set` (`{id,
tileLayer, name?, visible?, color?, collides?, depth?}`; `depth` is `{layer, order}` among sprites,
apart from the map's, or `null` for the map's again) change the layers, each one undo step. With 2D
Physics on, the solid tiles of each layer that collides are fixed colliders in play: one box per run
of solid cells in a row on a square grid, one diamond or hexagon per cell on the others, so bodies
stand on them and pass through the other tiles; a map changed during play is built again. Script
raycasts and sweeps meet the same shapes.

Sprite animation (the `animation2d` module) plays frames of a sheet on a sprite. A Sprite Animation
component (`spriteAnimation`, scene format 34: `{sheet, clips, clip, playing, looping, speed,
states?}`) takes its frames from the tile set `sheet` (a `.btileset`); each clip is `{name, frames,
rate, events?}`, `frames` lists tile numbers, `rate` is frames a second (above 0, at most 1000) and
`events` lists `{frame, event}`. `clip` names the clip played on its own (empty: the first). Outside
play mode the views show the frame of that clip at their clock (the first frame when not
`playing`); in play mode the object gets an animation player, like a model with a Model Animation,
which plays `clip` or runs the animation states file `states`. The `animation.*` commands
(`animation.get`, `.play`, `.stop`, `.parameter.set`, `.trigger`, `.state.set`, `.preview`,
`.preview.stop`) then work on the sprite, naming its clips; frame events reach its scripts as clip
events do. A sprite whose sheet is missing draws its own image and is counted in the frame's warnings.

Behaviour trees (`docs/graphs.md`) are `.bbehaviour` graphs edited with the `graph.*` commands (domain
`behaviour`; `graph.variable.*` declares their tree values). An object runs one with the Behaviour
Tree component (`behaviourTree`, scene format 50: `{tree, rate}`; rate 0 to 240 times a second, 0
every step). In play mode `behaviour.get` (`{id?}`) gives what an object's tree does: each node it
reached by its graph id with its last result and whether it runs now, and its values (without `id`,
every object running a tree); `behaviour.value.set` (`{id, name, value}`) sets a value (a list as an array, a map as an object of values by key), refused when
the tree has none of that name or the value does not fit its type, and `behaviour.finish` (`{id,
succeeded}`) finishes the Run Function task waiting for a script.

Game interfaces (`docs/interface.md`) are layout files (`.bui`) and style files (`.bstyle`):
`ui.layout.get` and `ui.layout.set` (`{path, layout}`), `ui.style.get` and `ui.style.set` (`{path,
style}`) read and write them, checked first; `ui.element.add`, `ui.element.remove`,
`ui.element.move` and `ui.element.set` (a part's `texts` among its fields) change one element, named by its place in the tree (child
indices from the root), and `ui.element.saveAsPart` (`{path, at, to}`) makes an element a part of
its own, used in its place; `asset.create` makes them (kinds `interface` and `interfaceStyle`). While the game plays, `play.ui.state` (`{id}`) gives an object's interface as it
shows (`{visible, focused, elements: [{name, kind, text, value, visible, classes, style}]}`),
`play.ui.press` (`{id, element}`) presses a button or flips a toggle, `play.ui.change` (`{id,
element, value | text}`) moves a slider or types into a text field, and `play.ui.focus` (`{id,
element}`) moves the focus, as the player would; the object's scripts hear it (`focused:<name>` for
the focus). `play.ui.style` (`{id, element, property, value}`) and `play.ui.class` (`{id, element,
class, change: add | remove | only}`) restyle an element as a script would.
What a script does to an interface, an agent does too, and no message reaches the scripts:
`play.ui.text` (`{id, element, text}`) and `play.ui.value` (`{id, element, value}`) set an element's
text or value, `play.ui.show` (`{id, element?, visible}`) shows or hides an element or, without
`element`, the whole interface, `play.ui.add` (`{id, name, what, into?}`) adds an element of a kind,
or a layout file as a part, into a named element or the root, and `play.ui.remove` (`{id,
element}`) takes one away. A name the interface does not have, a kind or file that cannot be made,
and a name taken already are refused; stopping puts the interface back as its files say.
An element whose `bind` is `text:<key>` shows that game text in the language the game plays in,
and `text:<key>#<value name>` a counted text in the form the language uses for that game value's
number (rounded; 0 while not set), with `{count}` filled; one that holds others bound to
`language:menu` holds a button per language (`language:<code>`, pressed to play in it;
`ui.element.add` takes `bind`).

Game text (the game's own words, not the editor's) lives in text tables (`.btext`, format
`bayleaf.text` version 1: `{texts: {key: {language: text}}}`); `asset.create` with kind `gameText`
makes one with a key in the default language. The project's languages and its default language
are its settings (`settings.text: {languages, defaultLanguage}`, project format 18); `text.language.add`,
`text.language.remove` (not the default; tables keep their texts in it, and its own font goes), `text.language.setDefault`
(`{language}`) and `text.language.rename` (`{language, to}`, also in every table of the project;
refused, changing nothing, while a table does not read or a key has texts in both codes) change them.
`text.font.set` (`{language?, font}`) sets the font the game's text draws in, or a language's own
(`settings.text.font`, `settings.text.fonts`, project format 24; `""` for none). `text.table.get` (`{path}`) reads a table with the keys missing a project language,
`text.table.set` (`{path, table}`) writes one, `text.set` (`{path, key, language, text}`) one text
(an empty text removes it; the language must be the project's), and `text.key.add`,
`text.key.rename` (`{path, key, to}`) and `text.key.remove` change keys. `text.check` lists, over
every table of the project, texts missing per language, keys two tables give and texts whose
`{name}` placeholders differ from the default language's; `export.check` reports the same.
`text.lookup` (`{key, language?, values?, count?}`) gives what the game shows. A counted text has a
key per plural form, the form's name after a dot (`apples.one`, `apples.few`, `apples.other`; the
forms are zero, one, two, few, many and other, and our own table of each language's rule says which
a language uses for a count, `crates/scene/src/plural.rs`); with `count`, the lookup takes the form
the language uses for it, else `.other`, else the key itself, and fills `{count}`. The check of
missing texts leaves out the forms a language does not use. For translators,
`text.export` (`{path, to}`) writes a `.csv` or `.tsv` file (a `key` column, then a column per project
language; a cell holding a quote is quoted, as spreadsheets do) and `text.import` (`{path, from}`) reads
one back, its non-empty cells only; both stay inside the read and write roots. A table is at most
4 MiB; a change that would make it larger is refused. While the game plays, `play.language.get` gives the language it
plays in and `play.language.set` (`{language}`) changes it as a script would: the choice is kept in
the project's `saves/language.json` for the next plays. None of these records an undo step.

Pictures and sounds per language are the project's settings too (`settings.text.files: {file:
{language: stand-in}}`, project format 23; paths relative to the project folder). While the game
plays in a language, every read of a file listed reads its stand-in for that language, else the
default language's, else the file itself; a stand-in that is not there, or outside the read
roots, is not read. Pictures shown switch at once when the language changes; sounds already
playing go on, and each one played after the change is in the new language. `text.file.list`
gives `{files: [{file, standIns, notThere, reads?}], languages, defaultLanguage}` (`reads`, while
playing, is the file read now), `text.file.add` (`{file}`) lists a file, `text.file.set` (`{file,
language, standIn}`: a picture for a picture, a sound for a sound, both inside the project and the
read roots; an empty `standIn` takes that language's away) and `text.file.remove` (`{file}`)
change them, writing the project file; `text.language.rename` renames the codes here too.
`project.export.check` warns of a stand-in that is not there or is in a folder the game leaves
behind; an exported game takes the stand-ins along and keeps those pictures out of its sprite
sheets.

Sound groups are in the project's settings (`settings.sound.groups`, Master first, each with `name`,
`parent`, `volume`, `muted`, `lowPass` and `highPass` (`{on, cutoff}` in Hz), `echo` (`{on, delay,
feedback, mix}`) and an optional `duck` (`{group, amount, attack, release}`: while the group has
sounds playing, the other group goes down by `amount` over `attack` seconds, and back over
`release` once they end)). `sound.groups` lists them; `sound.group.add` (`{name, parent?}`),
`sound.group.remove` (`{name}`: its groups play into its parent, ducking of it stops) and
`sound.group.set` (`{name, rename?, parent?, volume?, muted?, lowPass?, highPass?, echo?, duck?}`,
`duck: null` stops ducking) change them in the project file, refusing a change that would leave no
tree under Master or a number out of range; `project.settings.set` takes them too. An Audio
Source's `group` names its group (Effects in scenes from before groups; a name the project lacks
plays into Master). A Sound Area (`soundArea`: `group`, `size`, `fadeDistance`, `volume`, `lowPass`,
`highPass`, `echo`) gives its group its volume and the effects that are on while the listener (the
first camera) is inside its box, blended away to the group's own over `fadeDistance` outside it.
While playing, `audio.group.setVolume` (`{group, volume}`) sets a group's volume as a game's
settings do (kept in `saves/sound.json` for the next plays), and `audio.playing` also gives each
group's `volume` and the `level` it is heard at now (with its parents, mute, Sound Areas and
ducking).

The Project panel draws each folder in a colour and may put a small badge in its lower-right corner.
`project.folder.style` (`{path, color?, badge?}`) sets them for a folder of the project (relative to the
project folder or absolute; the folder must be inside the read roots and the project file inside the write
roots; a folder outside the project, or the project folder itself, is refused): `color` is `default`,
`red`, `orange`, `yellow`, `green`, `teal`, `blue`, `purple`, `pink` or `grey`, each drawn in the editor
theme's own shade; `badge` is `none`, `star`, `heart`, `flag`, `lock`, `tools`, `image`, `sound`, `code`,
`scene`, `warning`, `check` or `package`. What is left out stays as it was, and `default` with `none`
forgets the folder's style. It returns `{path, color, badge}`. `project.folder.styles` lists them all
(`{folders: {path: {color, badge}}}`). They are kept in the project file (`folders`, by path relative to
the project folder; project format 21), so everyone on the project sees them; `asset.rename` takes a
folder's style, and those of the folders in it, to its new name, and `asset.delete` drops them. A screen
reader hears a folder's colour and badge after its name. Neither records an undo step, as project
settings do not.
