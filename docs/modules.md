# Modules

Status: rules decided 2026-12-07 (see Decisions at the end). Step 1 of the order of work is built:
the manifest (`crates/engine/src/modules.rs`), the project's list and the Modules window.
Step 2 is under way: sprites have their own drawing path (2a below).

A project chooses which modules it uses. A module is a part of the engine that a game may not need:
2D drawing, 3D drawing, physics, splines, world streaming, sound, gameplay roles. The core is
always there. A game exported from a project carries only the modules that project turned on, so a
2D game pays nothing for 3D.

Today's modules are `render3d` (3D Drawing), `render2d` (2D Drawing), `physics` (3D Physics),
`physics2d` (2D Physics), `audio` (Sound: Audio Sources, Sound Areas, and the sound groups' volumes that
scripts set), `gameplay` and `streaming` (World Streaming), each
also a cargo feature of `bayleaf-engine` (the drawing ones on by default). The editor and the player are built with all of them; a
project turns them on and off in the Modules window (Window > Modules…) or with `project.modules.set`.

## The Modules window

Window > Modules… (also Project Settings > Modules > Open Modules…) opens a window of its own:

- Along the top, the title, what modules are, how many of all of them are on ("4 of 13 on"), and
  a search that narrows the list by a module's name, description, area or components, saying how
  many match.
- Below, every module under its area (the manifest's `area`: 3D, 2D, World, Gameplay, Sound, with
  how many of each are on), each a card: its name, its one-line description, a line on what it
  needs and how many components, graph nodes and commands it adds, and on the right a switch with
  the word On or Off beside it. A card warns when the module is off and objects of the open scene
  keep its components, and marks a module this build of the editor lacks ("Not in this build":
  it does nothing here, but a project may still turn it on for an exported game whose player has
  it).
- On the right, the details of the module last switched, clicked or reached by the keyboard: whether
  it is on, its description, how many objects of the scene use it, what it needs, what needs it,
  and its components, graph nodes and commands by name.
- At the bottom, what the last change did, and Close.

A switch changes the project at once through `project.modules.set`, as Project Settings changes
its settings at once; there is no Apply. Turning on a module brings what it needs, and the window
says so ("Tile Maps is on, with 2D Drawing, which it needs."). Turning off a module that others
that are on need asks first, naming them ("Turning off 2D Drawing also turns off 2D Lights, Tile
Maps, Sprite Animation, which need it."), with Turn Off, which turns them all off, and Keep On.
Outside a project, or in play mode, the switches are off limits and the window says why.

Each switch is a switch to screen readers, named after its module, with its state; Tab moves
through the search and the switches, Space or Enter flips one, Esc answers a question with Keep On
and otherwise closes the window. The question takes the keyboard on Turn Off and gives it back to
the switch once answered; what a change did, the question and the search's count are said through
live regions.

Until each module is split into its own crates (rule 1), its manifest names what it adds (component
keys, visual script node kinds, command ids) and the core lists that hold them consult it: Add
Component, the node menu, the command registry and play mode. The components themselves are still
registered in `ComponentRegistry::builtin`. A test checks that every name in a manifest exists.

## The core (always on)

- `core`, `ecs`, `scene` (objects, the hierarchy, Transform), `assets`, `graph`
- `script` (WebAssembly scripts and visual scripts)
- `interface` (game menus and displays), input maps, data files and enums
- the command engine, automation and the MCP server
- the drawing base: the GPU device, textures, the frame, the game interface's drawing, and
  pictures for headless checks (`scene.render`)
- keyframe animations and cutscenes (`docs/keyframe-animation.md`): the Keyframe Animation, the
  Cutscene Player and the Frame Target. A cutscene's sounds need Sound (`audio`), and a camera that
  follows a path uses Follow Spline (`splines`); without them a cutscene still cuts, poses and sends
  its messages, and says what it cannot play

The core builds, runs and passes its tests with no module on (Principle 2 in `docs/vision.md`).

## Rules

1. **One module, one crate (or a few), one cargo feature.** A module's code lives in its own crates.
   `bayleaf-engine` turns it on with a cargo feature of the same id, and so do `bayleaf-ui-egui` (its
   panels and Inspector editors) and the apps. Every crate is registered in `xtask/src/layers.rs`.
   A module's crates never depend on another module's crates unless the manifest says the first
   needs the second.
2. **A manifest says what a module is.** For each module the engine knows:
   - its id (`render2d`) and its name and one-line description for the editor
   - the modules it needs (`physics2d` needs `render2d`'s Transform rules, say)
   - what it adds: components, commands, visual script node kinds, asset kinds (Create menu
     entries), Project Settings sections, Inspector editors, editor tools.

   Everything a module adds is registered through the manifest, never by editing core lists, so
   turning the module off takes all of it away.
3. **The project file lists the modules it uses** (`modules: ["render2d", "physics2d"]`, a project
   format change). A new project picks a starting point (built: 3D Game, 2D Game, Large World, Empty), which
   chooses its first scene and ticks its modules. The New Project window shows the starting points as
   tiles on its Presets tab and every module on its Modules tab, with the chosen one's details on
   the right, above the project's name, folder and Create. "Add a sample game" also writes the starting point's small
game into `sample/` and opens it (3D and Large World: a ball rolling to gems; 2D: a sprite
walking and jumping to coins by lamp light); Empty has none. The Modules window
   turns them on and off, saying what each one adds and what needs it; the command
   `project.modules.set` does the same for agents and the CLI.
4. **A module that is off is gone from the editor, not from the files.**
   - Its components are not in Add Component, its nodes not in the node menu, its kinds not in the
     Create menu, its commands refuse with a message naming the module.
   - Data that uses it (a component on an object, a node in a graph, a file of its kind) is kept as
     written and reported as a problem ("Sprite needs the 2D Drawing module"), never dropped. Turning
     the module back on brings it back as it was.
   - Turning off a module others need is refused, naming them.
5. **Exported games carry only their modules.** The player is built with the project's modules'
   features. Until export can build a player from source on the user's machine, the editor ships
   prebuilt players for the starting sets (2D, 3D, everything) and picks the smallest one that holds
   the project's modules.
6. **Every module works without the editor**, through its commands (AA 14), has its tests run
   with only it and what it needs turned on, and is described in `docs/modules/<id>.md`. Its
   user-visible name is checked and recorded in `docs/feature-names.md`.
7. **Modules are ours; plugins are later.** Modules are first-party Rust code built into the
   engine. Third-party plugins (code from others, loaded into the editor or the game) need their own
   model: what they may touch, how they are sandboxed (likely WebAssembly, as scripts are) and how
   they are loaded. That is decided separately, before any plugin is loaded.

## The 2D set

What a 2D game needs, without the 3D drawing path (meshes, lit materials, shadow maps, the sky,
skeletons):

| Module | Adds |
|---|---|
| `render2d` 2D Drawing | Sprites and sprite sheets, layers and order in a layer, a 2D camera (orthographic, pixel snapping), 2D materials. The Scene view's 2D mode: a flat view of the XY plane, 2D move, rotate and scale handles. |
| `tilemap` Tile Maps | Tile sets from images, painting tiles in the Scene view, tile collision shapes for `physics2d` |
| `animation2d` Sprite Animation | Frame clips from sprite sheets, played by a state graph like the 3D one; sheets packed from rendered frames (`asset.sequence.import`) |
| `physics2d` 2D Physics | Rigid bodies, colliders (box, circle, capsule, polygon; solid from one side or all) and joints in the XY plane, 2D ray and shape casts |
| `lights2d` 2D Lights | Point, spot and global lights for sprites in the world; hard or soft shadows from Shadow Casters 2D |

The 3D set splits the same way: `render3d` (meshes, lit materials, shadows, sky, lighting assets),
`physics` (3D), `animation` (skeletons), `particles`, `streaming`.

Objects keep one Transform. 2D modules use X and Y, the rotation about Z, and Z for depth order,
so prefabs, scripts and the hierarchy work the same in both.

**2D and 3D in one game.** `render2d` and `render3d` are separate drawing paths on the shared base,
so a 2D game carries only the first. A game may turn both on and mix them in one frame: 3D objects
draw first with depth; sprites then draw either in the world (on the same depth, so a sprite can
stand behind a 3D wall) or in screen layers over it, as each sprite's layer says; the game
interface draws last. A 2D camera sees the world on the XY plane; a 3D camera can look at sprites
in the world too.

## Other modules

- `splines` Splines (built): curves of points with handles, edited in the Scene view (Edit Spline
  tool) and the Inspector, with a handle mode and a roll per point; the Spline, Follow Spline,
  Spread Along Spline and Bend Along Spline components; the `spline.*` commands (snapping points
  to the ground needs a physics module, and a bent model collides only with one); the Point on
  Spline and Spline Length nodes and `Object::spline_at` in Rust.
  The engine's `splines` feature (`crates/spline`); it needs no other module, and works in 2D
  games too (a spline on the XY plane).
- `navigation` Navigation: walkable ground baked from colliders into a Navigation Area's `.bnav`
  file, paths on it, agents that follow them and avoid each other, jump and door links; 2D and 3D.
- Later candidates: cinematic cameras, terrain.

## Order of work

1. The manifest, the project's module list and Project Settings > Modules (since the Modules window), with today's features
   (`physics`, `gameplay`, `audio`, `streaming`) as the first modules; scenes that use a module
   that is off keep their data and say so.
2. Split drawing into the base, `render3d` and `render2d`, with the 2D camera and sprites, in parts:
   - 2a (built). Sprites draw by their own path (`crates/render/src/sprites.rs`, `sprite.wgsl`):
     after the opaque 3D shapes and before the transparent ones, by layer, order in the layer, then
     distance; an overlay sprite draws over the whole 3D scene. The Sprite component has `layer`,
     `order` and `overlay` (scene format 27).
   - 2b (built). The 2D camera: a camera's `pixelsPerUnit` (scene format 28) makes an orthographic
     camera show each image pixel as a whole number of screen pixels and move by whole screen
     pixels, where the picture's pixels are known (the Game view, the player, `scene.render`). An
     image's import setting `sharp` (import format 2) keeps its pixels sharp when shown larger. The
     Scene view's 2D button looks straight at the XY plane without perspective; dragging pans.
     2D handles wait for later.
   - 2c (built). The split, as moves that keep behaviour (the rendered pictures stay the same
     bytes): the renderer's base (device, targets, the frame's values, instances, meshes, images,
     skins, the grid, post-processing, the selection outline, headless pictures) stays in
     `bayleaf-render` and offers drawing paths one interface (`bayleaf_render::path`), by stages:
     background, opaque, world, transparent, overlay. The 3D path (lit materials, outlines, added
     light, the sky, shadows) is `bayleaf-render3d`, the 2D path `bayleaf-render2d`; a renderer
     draws with the paths it is given, and `bayleaf_engine::DRAW_PATHS` gives both. The pictures
     drawn on the GPU are tested in `bayleaf-render3d`.
   - 2d (built). Each path a module of the manifest and a cargo feature of `bayleaf-engine`
     (`render3d`, `render2d`, both default; `--no-default-features` builds the core without
     them). The Scene and Game views, the player and `scene.render` draw with the paths of the
     project's modules that are on (`bayleaf_engine::draw_paths`), and the views make their
     renderers again when that changes; asset previews (thumbnails, material graphs) draw with
     every path the build has. 3D Drawing also holds what only the 3D path shows: lights,
     particles and model animations (their nodes and `animation.*` commands), until those become
     modules of their own. A project file's module list from before (project format 12) gains
     both drawing modules, as both drew then.
3. `physics2d`, `tilemap`, `animation2d`:
   - 3a (built). `physics2d` 2D Physics: the Rigid Body 2D and the Collider 2D (box, circle,
     capsule and polygon, with an offset; scene format 29, which also gives the 3D Collider an
     offset). 2D bodies are a world of their own: they move along X and Y, turn about Z and meet
     whatever their Z, and do not meet 3D bodies. Contacts, pushes, velocities and rays work as in
     3D; `physics.raycast` and scripts' rays meet 2D colliders by the ray's path across X and Y.
     The 2D world steps on a Rapier 2D build of its own (`bayleaf-physics`'s `two` feature; the
     3D world is its `three`), so the `physics2d` feature needs no 3D physics and a 2D game carries
     none. The Joint 2D (fixed, hinge about the plane's Z, or slider along an angle in
     the plane, with limits and a motor; scene format 31) holds a 2D body to another or to the
     world; on the plane a joint holds only what a 2D body can move, so it never fights the
     body's own locks. Shape casts: `physics.castShape` moves a ball, a box or a capsule through
     the worlds (2D colliders meet it turned only about Z, at any depth), and scripts' rays take a
     radius (Cast Ray's Radius, `sweep`): a ball that 2D colliders meet as a circle. Areas:
     `physics.overlap` gives every collider a ball, a box or a capsule touches where it stands, and
     `all` on `physics.raycast` and `physics.castShape` every one met along the way, nearest first;
     scripts ask the same of the colliders as the step began (`overlap`, `raycast_all`; the For
     Each Object Within Radius, For Each Object in Box and For Each Ray Hit nodes), and these meet
     colliders only, not meshes or sprites without one. Layers: each object is on one of 32 (the
     `layer` component, scene format 37; Default without it, Player and Triggers built in, the
     rest named in Project Settings > Layers), and a table there says which layers meet. Bodies,
     characters and triggers on layers that do not meet pass through each other, in both worlds;
     queries look on the layers they are given (`layers` on `physics.raycast`, `physics.castShape`
     and `physics.overlap`; the Layers setting of the For Each nodes; `layer_mask` in the ABI).
     `scene.object.setLayer` moves objects, and scripts read and change layers (Layer Of, Set
     Layer, `layer_of`, `layer_set`).
   - 3b (built). `lights2d` 2D Lights: the Light 2D (scene format 32) lights sprites in the world
     by their place on the XY plane: a point light over a circle of its radius, a spot over a cone
     along its object's X, of its angle and softness, a global light everywhere. Falloff sets how
     much of the radius fades. Once a scene has a Light 2D, sprites in the world show only the light
     they get (dark where none reaches); a scene without one draws sprites as before, and overlay
     sprites are never lit. A frame takes the 32 lights nearest the camera. The Scene view shows a
     selected light's circle or cone. A sprite's or tile set's normal map turns its pixels toward
     or away from point and spot lights. Shadows cast by 2D shapes come later.
   - 3c (built). `tilemap` Tile Maps: a tile set (`.btileset`) cuts an image into tiles and marks
     which are solid; the Tile Map component (scene format 33) paints them onto a grid of cells
     that draws in the 2D path like sprites (layer and order) and whose solid tiles are fixed
     2D Physics colliders, merged into one box per row run. Select an image in the Project panel
     and choose Make Tile Set; the Tile Map card picks a tile from its palette (arrow keys move it,
     right-click or Solid marks it), and with Paint in Scene View on, dragging in the 2D Scene view
     paints, right-dragging erases and the middle button moves the view; a stroke is one undo step.
     Fill Cells paints a rectangle without the mouse. The 2D starting point turns it on.
   - 3d (built). `animation2d` Sprite Animation: the Sprite Animation component (scene format 34)
     gives a sprite clips of frames, each a tile of a sheet (a `.btileset`), at a rate in frames a
     second, with events on frames. Outside play the editor's views play the chosen clip by their
     clock; in play the object gets an animation player like a model's, so the `animation.*`
     commands, animation states (`.banim`) and the animation script nodes work on sprites, playing
     clips by name, and frame events reach scripts. The Inspector card builds clips from the sheet's
     palette by keyboard or pointer and shows the clip moving. The 2D starting point turns it on.
4. Players built per set, then per project at export. (Done: the player's cargo features are the
   modules; `cargo xtask players` builds a 2D game's and a 3D game's player beside the editor, and
   export takes the smallest that holds the project's modules, reading the list each player carries
   in its program; a native export builds its player with just the project's modules; a player
   refuses a game that uses a module it lacks.)
5. `splines`. (Done: see `docs/roadmap.md`, M15 Splines.)

## Decisions (2026-12-07)

1. The editor calls them **Modules**. "Plugins" is kept for third-party code, decided later
   (rule 7).
2. Drawing splits into a shared base, `render2d` and `render3d`: the lightest way that still lets a
   game mix 2D and 3D (see "2D and 3D in one game").
3. One Transform for 2D and 3D.
4. Exported games use prebuilt players per set (2D, 3D, everything) first; building a player per
   project comes later.
