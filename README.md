<p align="center">
  <img src="assets/brand/bayleaf-logo.png" width="128" alt="Bayleaf Engine logo: a green leaf">
</p>

<h1 align="center">Bayleaf Engine</h1>

<p align="center">
  <a href="docs/changelog/0.6.0.md"><img alt="Version 0.6.1" src="https://img.shields.io/badge/version-0.6.1-3f8f4f?style=flat-square"></a>
  <a href="docs/vision.md"><img alt="Status: pre-alpha" src="https://img.shields.io/badge/status-pre--alpha-c98a2b?style=flat-square"></a>
  <img alt="Rust 1.95 or newer" src="https://img.shields.io/badge/rust-1.95%2B-b7410e?style=flat-square&logo=rust&logoColor=white">
  <img alt="Windows, Linux, macOS and the web" src="https://img.shields.io/badge/runs%20on-Windows%20%C2%B7%20Linux%20%C2%B7%20macOS%20%C2%B7%20web-5a6f7d?style=flat-square">
  <a href="#license"><img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-4b6cb7?style=flat-square"></a>
</p>

<p align="center"><strong>A game engine and editor written in Rust, where every action is a command<br>that people, scripts, plugins and AI agents share.</strong></p>

<p align="center">
  <a href="#whats-new-in-060">What's new</a> ·
  <a href="#showcase">Showcase</a> ·
  <a href="#features">Features</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="#ai-agents">AI agents</a> ·
  <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <a href="docs/images/sample-3d-platforms.png"><img src="docs/images/sample-3d-platforms.png" width="404" alt="The 3D sample game: a robot on a small floating island over a rippling sea, soft clouds beside it and stepping stones up to a shrine"></a>
  <a href="docs/images/sample-2d-night.png"><img src="docs/images/sample-2d-night.png" width="404" alt="The 2D sample game: a pixel-art hero at night, with a beacon sweeping from a stone tower, lamps and coins"></a>
</p>

Bayleaf Engine is a native editor, a player and a headless CLI, all built on one engine.

- **One engine, many hands.** Everything the editor does is a registered command, so the same
  features work from the menus, from command batches, from plugins and from AI agents over MCP.
- **Scenes on an ECS.** Scenes are objects with components on an archetype ECS, saved as readable
  JSON that merges cleanly in version control.
- **Scripts your way.** Write game code in Rust, sandboxed as WebAssembly, or build it from nodes
  in visual scripts. Both run on the same ABI.
- **Only what a game needs.** 2D and 3D drawing, physics, sound, gameplay, navigation, terrain and
  world streaming are modules. A small game leaves out what it doesn't use, and its player is
  smaller for it.
- **Games for the desktop and the browser.** Export writes a game for Windows, Linux, macOS or the
  web, with its files packed into one file.

## What's new in 0.6.0

Released 2026-12-17. The full list is in the [changelog](docs/changelog/0.6.0.md).

| | |
|---|---|
| 🧩 **Plugins** | Rust crates that add components, systems, commands, graph nodes, importers, editor panels and tools, meshes and colliders. They run isolated in a sandbox, or built in at full speed, and the editor rebuilds itself with them after asking. They also run in web games. See [plugins](docs/plugins.md). |
| 🪞 **Reflections** | Reflection Volumes, rewritten Screen Reflections, Flat Mirrors for mirrors, water and polished floors, and Scene Reflections, so shiny surfaces reflect the scene even with nothing placed. |
| 💾 **Save games and cutscenes** | Saved Objects and save slots for scripts and agents. Cutscenes on a timeline, with camera cuts that blend, sound, events, lights and post-processing. |
| 🧬 **Prefab variants** | A prefab made from another keeps only its own changes and follows its base, with Revert and Apply to Base for each field. |
| 🔀 **Version control** | Scenes and prefabs merge by object, component and field through a merge driver, and the editor's Mend Merge Conflicts window settles what is left. See [version control](docs/version-control.md). |
| 🪲 **Visual script debugging** | Breakpoints, stepping and watching an object while the game plays. Type conversions, typed component pins, calls between scripts that give back outputs, and drawing in the Scene view. |
| 🦴 **Animation** | Clips shared between models with the same skeleton, Mix on a Plane, Inverse Kinematics for feet and hands, and Skeleton Bodies that fall limp and get back up. |
| 🔊 **Sound and input** | Sound groups with filters, echo and ducking, and Sound Areas. Touch gestures, on-screen controls and rebinding by the player. |
| ↩️ **Undo for large scenes** | Each undo step keeps only what changed, so very large scenes stay quick to edit. |

## Showcase

Two sample games, one in 3D and one in 2D, were made in the editor and by command batches to show
what the engine does. Every picture below is the editor's own Game view, drawn on the GPU.
The samples are projects of their own and are not in this repository yet; the
[showcase example](#the-showcase-example) below is.

### A 3D walk across floating islands

Walk the robot across the islands, find the 10 crystals and step into the portal at the far end.

<table>
  <tr>
    <td><a href="docs/images/sample-3d-meadow.png"><img src="docs/images/sample-3d-meadow.png" width="400" alt="3D sample: the robot on a grassy island between low-poly trees, a windmill and two signs standing in the world, with more islands across the sea"></a></td>
    <td><a href="docs/images/sample-3d-yard.png"><img src="docs/images/sample-3d-yard.png" width="400" alt="3D sample: the physics yard, with red balls rolling off a ramp, a pile of crates and a disc, and the next islands beyond"></a></td>
  </tr>
  <tr>
    <td><a href="docs/images/sample-3d-platforms.png"><img src="docs/images/sample-3d-platforms.png" width="400" alt="3D sample: the robot on a small floating platform over a rippling sea, soft round clouds beside it and stepping stones up to the shrine island"></a></td>
    <td><a href="docs/images/sample-3d-shrine.png"><img src="docs/images/sample-3d-shrine.png" width="400" alt="3D sample: at dusk, the robot before a stone shrine with a glowing portal, torches with flames and glowing crystals"></a></td>
  </tr>
</table>

- **glTF models and animation:** the islands, trees and robot are models; the windmill's sails turn
  by the model's own animation.
- **3D physics:** planks on hinge joints sway under the robot, balls roll down a ramp into crates and
  a disc turns on a hinge motor.
- **Visual scripts:** platforms that slide and lift, crystals that spin, checkpoints at each sign,
  and a sun that turns from day to dusk as you walk.
- **Material graphs:** a sea of stripes bent by drifting noise, glowing crystals and the portal.
- **Lights and effects:** flickering torches with particles, and an effects area that changes the
  look of the grove.
- **Interfaces:** the crystal counter is bound to a game value, and the signs stand in the world.

<p align="center">
  <a href="docs/images/sample-3d-editor.png"><img src="docs/images/sample-3d-editor.png" width="820" alt="The editor with the 3D sample open: the hierarchy of islands and clouds, the robot picked in the Scene view with the move tool on the tool palette, and the Inspector showing its Mesh with Shading, Character and Player Control"></a>
</p>

### A 2D side-scroller

Run and jump through a pixel-art level, collect the 16 coins and reach the flag.

<table>
  <tr>
    <td><a href="docs/images/sample-2d-start.png"><img src="docs/images/sample-2d-start.png" width="400" alt="2D sample: the pixel-art hero on a grass and earth tile map under a blue sky, with a coin counter, signs and a stone wall"></a></td>
    <td><a href="docs/images/sample-2d-physics.png"><img src="docs/images/sample-2d-physics.png" width="400" alt="2D sample: the hero beside a stack of crates and a striped ball, with the seesaw beyond"></a></td>
  </tr>
  <tr>
    <td><a href="docs/images/sample-2d-lights.png"><img src="docs/images/sample-2d-lights.png" width="400" alt="2D sample: night falling, with glowing street lamps, a blue crystal and a sign about 2D lights"></a></td>
    <td><a href="docs/images/sample-2d-night.png"><img src="docs/images/sample-2d-night.png" width="400" alt="2D sample: night, with a beacon's beam sweeping from a stone tower, lamps, fireflies and coins"></a></td>
  </tr>
</table>

- **Tile Maps:** the ground is painted from a tile set, and solid tiles collide.
- **Sprite Animation:** the hero's idle, run, jump and fall clips are picked by animation states, and
  the coins spin.
- **2D physics:** crates, a bouncing ball, a seesaw and a rope bridge on hinge joints.
- **Visual scripts:** lifts, checkpoints, and falls that send the hero back.
- **2D lights:** a script turns day into night, lamps flicker, crystals glow and a beacon sweeps.
- **Prefabs, sound and game values:** a coin prefab placed 16 times, each with a sound and particles
  when taken, counted on the screen.

<p align="center">
  <a href="docs/images/sample-2d-editor.png"><img src="docs/images/sample-2d-editor.png" width="820" alt="The editor with the 2D sample open: the Scene view's 2D mode showing the level, and the Inspector showing the hero's Sprite and Sprite Animation with its frames"></a>
</p>

### The showcase example

[`examples/showcase`](examples/showcase) is a smaller project in this repository, built entirely by
commands: [`build.json`](examples/showcase/build.json) is the `bayleaf-cli batch` recipe that wrote
its interfaces, its post-processing and its objects. It shows:

- an animated glTF windmill;
- OBJ crates with their MTL library and texture;
- sparks from a sphere's surface;
- post-processing with a warm colour lookup image;
- interfaces in the world and on the screen;
- a floor that repeats the Bayleaf leaf through a material graph.

<p align="center">
  <a href="docs/images/showcase-game.png"><img src="docs/images/showcase-game.png" width="404" alt="The showcase playing: a windmill whose sails turn, an interface sign standing in the world, a sphere giving off sparks and textured crates on a floor patterned with the Bayleaf leaf, and a row of cards along the bottom naming each feature"></a>
  <a href="docs/images/showcase-editor.png"><img src="docs/images/showcase-editor.png" width="404" alt="The editor with the showcase open: the hierarchy, the Scene view with the windmill picked, and the Inspector showing its Mesh and Model Animation"></a>
</p>

<p align="center">
  <a href="docs/images/interface-panel.png"><img src="docs/images/interface-panel.png" width="820" alt="The Interface panel: the element tree, a preview, and a part's fields with the texts it gives the elements inside it"></a>
</p>

```sh
cargo run -p bayleaf -- examples/showcase/Showcase.bproject   # open it, then Play (Ctrl+P)
```

## Features

Every feature below works both in the editor and through commands. A name in `code` after a
feature is the module that brings it; a project turns modules on or off in its Modules window.

<details open>
<summary><strong>🖥️ Editor</strong></summary>

| Feature | What it does |
|---|---|
| **Docked panels**<br>Hierarchy, Scene, Game, Inspector, Project, Console, Graph, Interface, Keyframes, Profiler | Panels you can resize, rearrange and maximise; layouts are saved between runs. Graphs open in tabs of their own, side by side. |
| **New Project window**<br>presets and modules | A new project starts as a 3D game, a 2D game, a large world or empty, with the modules it needs and, if asked, a small sample game. |
| **Projects and prefabs**<br>`.bproject`, `.bscene`, `.bprefab` | Projects in plain folders and scenes as readable JSON. Prefab copies keep their own changes, and prefab variants keep only what differs from their base. |
| **Scene view tools**<br>tool palette, view palette | Move, rotate and scale tools, the Bounds tool and grid snapping, on a palette dragged to any edge, with the tools for what the selection has: colliders, splines, terrain brushes and tile painting. Gizmos behind surfaces show dimmed and dashed, and tool handles always show whole. |
| **Inspector**<br>cards, ranges, files | A card for each component, ranged numbers with a bar in their field, file fields that search the project, and the settings of selected graph nodes. |
| **Project panel**<br>files and usage | Folder colours and badges, selecting many files, Used By and Find Usages, Unused Files, and Copy Into Project for files that live outside the project. |
| **Bringing files in**<br>drag and drop | Files dropped on the editor are copied in and placed: glTF, FBX and OBJ models, PNG, JPEG and OpenEXR images, WAV, Ogg Vorbis, FLAC, MP3 and other sounds, and `.ttf` and `.otf` fonts. Each keeps its import settings beside it. |
| **Play mode**<br>Play, Pause, Step | Runs the game inside the editor and puts the scene back when it stops. Scripts reload while it plays. |
| **Undo**<br>every edit | Edits, drags and graph changes undo and redo as single steps. Each step keeps only what changed, and undoing back to the saved point clears the unsaved mark. |
| **Files changed on disk**<br>Reload from Disk, Keep Mine | A scene, prefab, graph or timeline that another program (an agent, a version control tool) wrote while it was open is read again when it has no unsaved changes; otherwise the editor asks, and it never saves over the other program's work without asking. See [automation](docs/automation.md#files-changed-on-disk). |
| **Version control**<br>merge driver, Mend Merge Conflicts | Scenes and prefabs merge by object, component and field, and a window shows each conflict that is left so you can pick a side. |
| **Profiler**<br>CPU and GPU | Each frame's time by part (scripts, physics, sound, particles, drawing) and the GPU's own time, as a graph you can pause. |
| **Accessible and translatable**<br>keyboard, screen readers, languages | Controls are reachable by keyboard and named for assistive technology; UI tests check both. Eight themes, two of them high contrast, with an accent colour of your own. The interface goes through craft-i18n (Window > Language). |

</details>

<details open>
<summary><strong>🧠 Scripts and graphs</strong></summary>

| Feature | What it does |
|---|---|
| **WebAssembly scripts**<br>Rust SDK, hot reload | Game code runs sandboxed, with limits on fuel and memory, and reloads when the file changes. Scripts call each other's functions and get back their outputs. See [the script ABI](docs/script-abi.md). |
| **Visual scripts**<br>`.bscript` | Node graphs that compile to the same WebAssembly ABI: variables, lists and maps, events, contacts, object search, typed component pins with nodes each component gives, conversions between types, interfaces, animation and particles. |
| **Debugging**<br>breakpoints, stepping | While the game plays, a visual script follows the object you watch, stops at breakpoints and steps node by node. |
| **Scripts that draw**<br>On Draw, On Draw Selected | Scripts draw lines, arrows, boxes, spheres and text in the Scene view, solid or dashed, for patrol routes, view cones and other helpers. |
| **Material graphs**<br>compiled to WGSL | Surface materials built from nodes, with a live preview: noise, patterns, normal maps, the object's own position, and lighting of your own. See [graphs](docs/graphs.md). |
| **Several cores**<br>an option per project | The ECS's systems, the scripts' updates and the physics step can spread over the processor's cores. |

</details>

<details open>
<summary><strong>🌄 Worlds and AI</strong></summary>

| Feature | What it does |
|---|---|
| **Terrain** (`terrain`)<br>height maps, Scatter | Ground sculpted and painted in the Scene view, drawn in chunks with distance levels, with holes and layer normal maps. Scatter spreads trees, grass and rocks over it, with wind and collision. Large terrains split into tiles that stream. |
| **Splines** (`splines`)<br>curves | Curves edited in the Scene view, with Follow Spline, Spread Along Spline and models bent along a curve. |
| **Navigation** (`navigation`)<br>areas, agents, links | Areas baked from colliders, Tile Maps and Terrain; paths across joined areas; agents that avoid each other; links for jumps and doors; moving obstacles; side-view 2D areas. |
| **Behaviour trees**<br>`.bbehaviour` | Flow, decorator, task and sense nodes, tree values (numbers, text, lists and maps), Move To along navigation paths, and Run Function into visual scripts. |
| **World streaming** (`streaming`)<br>Streamed Areas | Parts of the world load in the background as the camera nears them; one command splits a scene into grid cells. |

</details>

<details open>
<summary><strong>🎮 Gameplay, sound and input</strong></summary>

| Feature | What it does |
|---|---|
| **Gameplay** (`gameplay`)<br>roles | Input Maps, player control, game rules and saved values. |
| **Save games**<br>Saved Object, slots | Mark what to keep, then save and load slots from scripts, visual scripts and agents; a browser game keeps its slots in the browser. |
| **Cutscenes**<br>timeline | Camera cuts that blend, sound, event, light and post-processing tracks, played by the Cutscene Player or by scripts. |
| **Sound** (`audio`)<br>sound groups, Sound Areas | Audio Sources heard from the camera, music read from its file as it plays, and sound groups with volume, filters, echo and ducking that areas change by place. |
| **Input**<br>keyboard, mouse, gamepads, touch | Bindings the player can change, touch gestures, and on-screen controls such as the Virtual Stick. |
| **Game text**<br>`.btext` | Text in many languages with plural forms, right-to-left and joined scripts, and pictures and sounds for each language. |
| **Content packs**<br>tagged files | Scenes name the packs they need, and a game loads and lets them go. |

</details>

<details open>
<summary><strong>🎨 Rendering and animation</strong></summary>

| Feature | What it does |
|---|---|
| **3D rendering** (`render3d`)<br>wgpu | Lights and shadows, a sky, hundreds of small lights in clusters, Baked Light Areas, decals, levels of detail, culling and image streaming. Positions are double precision, so large worlds don't jitter. |
| **Reflections**<br>Reflection Volumes, Flat Mirrors | Reflection Volumes, Screen Reflections, Flat Mirrors, and Scene Reflections for shiny surfaces that no volume covers. |
| **2D** (`render2d`)<br>sprites, Tile Map, Light 2D | Sprites by layer and order, a camera in whole pixels, tile maps painted in the Scene view (layers, isometric and hexagonal grids, tiles that join their neighbours), and point, spot and global 2D lights with shadows. |
| **Post-processing**<br>`.bpost`, Effects Area | Tone mapping, bloom, colour adjustment with a lookup image, vignette, depth fog, ambient occlusion and antialiasing, per scene or per camera, and areas that blend their own in by place. |
| **Model animation**<br>glTF skins, animation states | Skinned on the GPU; clips fade, mix and layer through animation states (`.banim`), with events, root motion, Mix on a Plane, Inverse Kinematics and Skeleton Bodies. |
| **Keyframe animation**<br>`.btimeline` | Animations on a time ruler in the Keyframes panel, recorded from the scene and played as clips. |
| **Sprite animation** (`animation2d`)<br>Sprite Animation | Clips of frames cut from a sprite sheet, played on their own or by the same animation states as models. |
| **Particles**<br>Particle Emitter | Sprites or meshes from a point, a shape or a mesh's surface, with size and colour curves, and up to a million on the GPU. |
| **Game interfaces**<br>`.bui`, `.bstyle` | Layouts of panels, text, buttons, toggles, sliders, fields and lists, with style files and reusable parts, on the screen or standing in the world. See [interfaces](docs/interface.md). |
| **Physics** (`physics`, `physics2d`)<br>Rapier | Rigid bodies, colliders shaped by models, characters, joints with motors, layers, and ray, shape and area casts, in 3D and in 2D. |

</details>

<details open>
<summary><strong>🧩 Plugins and automation</strong></summary>

| Feature | What it does |
|---|---|
| **Plugins**<br>`bayleaf-plugin-api` | Rust crates that add components, systems, commands, graph nodes, importers, Inspector cards, panels and Scene view tools, meshes and colliders. They run isolated (WebAssembly in a sandbox, reloaded when rebuilt) or built in (compiled into the editor and the game). See [plugins](docs/plugins.md) and the examples in [`plugins/`](plugins). |
| **Commands**<br>`bayleaf-cli run`, `batch` | Every editor action can run headless, one at a time or as a batch. |
| **AI agents**<br>`bayleaf-cli mcp` | An MCP server whose tools are the commands. Agents can only read and write inside the folders you allow. See [automation](docs/automation.md). |
| **Live editor control**<br>`--control` | Agents can also drive an open editor, which shows when they do. |
| **Pictures without a window**<br>`scene.render` | Draws a scene to a PNG, to check its look from the command line or an agent. |
| **Export**<br>desktop and web | Writes a game folder for Windows, Linux, macOS or the browser, warns about files a game uses from outside the project, and offers to copy them in. |

</details>

## Build from source

You need Rust 1.95 or newer. To build the example scripts and plugins, you also need the
WebAssembly target:

```sh
rustup target add wasm32-unknown-unknown
cargo xtask scripts                                     # build the example scripts (once)
cargo xtask plugins                                     # build the example plugins (once)
```

Then run the editor, the player or the CLI:

```sh
cargo run -p bayleaf -- examples/showcase/Showcase.bproject   # editor with the showcase
cargo run -p bayleaf -- examples/demo/demo.bscene       # editor with the first demo; Play, then WASD and Space
cargo run -p bayleaf-player -- path/to/Game.bproject    # the game in its own window (F11: full screen)
cargo run -p bayleaf-cli -- commands                    # every command, as JSON
```

<details>
<summary><strong>Exporting a game</strong></summary>

File > Export Game in the editor (or `project.export`) writes a project as a game folder: the
player program under the game's name, with the game's files in one pack (`game.pack`) beside it,
or built into the program in native mode. Build the player first
(`cargo build --release -p bayleaf-player` for a smaller, faster game).

A player holds only the modules it was built with. `cargo xtask players --release` also builds a
2D game's player and a 3D game's, and export picks the smallest one that holds the project's
modules. In native mode the export builds a player with just the project's modules. A game with
built-in plugins gets a player of its own, built after asking.

For the web (a game on your site, or on a game site as a game played in the browser), build the
web player once, then choose Web in Export Game:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked   # the version Cargo.lock holds
cargo xtask web-player                  # into target/web-player
cargo xtask serve "out/My Game"         # try the exported folder at http://127.0.0.1:8000/
```

The exported folder holds `index.html` at its top; zip it as it is to upload it. Browsers do not
run it opened from a file, so try it through a web server.

</details>

<details>
<summary><strong>Optional build inputs</strong></summary>

Two optional build inputs come from sibling Craft repositories:

- `CRAFT_FONTS_DIR` (a craft-fonts checkout) embeds the interface faces.
- `CRAFT_I18N_DIR` (a craft-i18n checkout) embeds the translations.

Without them the editor uses egui's fonts and English.

</details>

## AI agents

`bayleaf-cli mcp` runs headless, or drives an open editor started with `--control`. It refuses to
start until you name the folders it may read and write:

```sh
cargo run -p bayleaf-cli -- mcp --automation-read-root examples --automation-write-root out
```

Setup for Claude Code and the editor bridge is in [docs/automation.md](docs/automation.md).

## Documentation

| Guide | What it covers |
|---|---|
| [Vision](docs/vision.md) | Decisions, layers and the milestones done so far |
| [Roadmap](docs/roadmap.md) | What the engine still lacks, in the milestones that come next |
| [Changelog](docs/changelog/README.md) | What each release brings |
| [Automation](docs/automation.md) | Commands, the CLI, MCP and confinement |
| [Modules](docs/modules.md) | The opt-in parts of the engine and how a project chooses them |
| [Plugins](docs/plugins.md) | Writing a plugin, and how plugins run in the editor and in games |
| [Graphs](docs/graphs.md) | Material graphs, visual scripts and the other node graphs |
| [Script ABI](docs/script-abi.md) | What WebAssembly scripts can call |
| [Interfaces](docs/interface.md) | Layouts, styles, parts and interfaces in the world |
| [Animation](docs/animation.md) and [keyframes](docs/keyframe-animation.md) | Animation states, clips and the Keyframes panel |
| [Version control](docs/version-control.md) | Scene files that merge, the merge driver and mending conflicts |
| [Art from Blender](docs/blender.md) | Bringing models and animations in |
| [Branches and versions](docs/releasing.md) | How `main`, `develop` and releases work |
| [Rules for contributors and agents](AGENTS.md) | How to work in this repository |
| [Feature names](docs/feature-names.md) and [asset attribution](ATTRIBUTION.md) | Where names and assets come from |

## Versions

`main` holds released versions, each tagged `vX.Y.Z` by Semantic Versioning, and work happens on
`develop`. The current version is **0.6.1**. What each release brings is in the
[changelog](docs/changelog/README.md), and how releases are made is in
[docs/releasing.md](docs/releasing.md).

## License

Bayleaf Engine is dual-licensed under the [MIT License](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option. Third-party notices are in [NOTICE](NOTICE).
