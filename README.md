<p align="center">
  <img src="assets/brand/bayleaf-logo.png" width="128" alt="Bayleaf Engine logo: a green leaf">
</p>

<h1 align="center">Bayleaf Engine</h1>

<p align="center">
  <a href="docs/releasing.md"><img alt="Version 0.4.0" src="https://img.shields.io/badge/version-0.4.0-3f8f4f?style=flat-square"></a>
  <a href="docs/vision.md"><img alt="Status: pre-alpha" src="https://img.shields.io/badge/status-pre--alpha-c98a2b?style=flat-square"></a>
  <img alt="Rust 1.95 or newer" src="https://img.shields.io/badge/rust-1.95%2B-b7410e?style=flat-square&logo=rust&logoColor=white">
  <a href="#license"><img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-4b6cb7?style=flat-square"></a>
</p>

<p align="center"><strong>A game engine and editor written in Rust, where every action is a command that people, scripts and AI agents share.</strong></p>

<p align="center">
  <a href="#showcase">Showcase</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="docs/roadmap.md">Roadmap</a> ·
  <a href="#documentation">Documentation</a> ·
  <a href="docs/releasing.md">Versions</a>
</p>

<p align="center">
  <a href="docs/images/sample-3d-platforms.png"><img src="docs/images/sample-3d-platforms.png" width="404" alt="The 3D sample game: a robot on a small floating island over a rippling sea, soft clouds beside it and stepping stones up to a shrine"></a>
  <a href="docs/images/sample-2d-night.png"><img src="docs/images/sample-2d-night.png" width="404" alt="The 2D sample game: a pixel-art hero at night, with a beacon sweeping from a stone tower, lamps and coins"></a>
</p>

Bayleaf Engine is a native editor, a player and a headless CLI built on one engine. Scenes are
objects with components on an archetype ECS, games are scripted in sandboxed WebAssembly or
with node graphs, and everything the editor can do is a registered command. That makes the same
features available from the menus, the CLI and AI agents over MCP. Anything above the core is
opt-in: physics, sound, gameplay roles and world streaming are cargo features that small projects
can leave out.

## Showcase

Two sample games, one in 3D and one in 2D, were made in the editor and by command batches to show
what the engine does now. Every picture below is the editor's own Game view, drawn on the GPU.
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
- **Shading:** the models are flat, as made, and the clouds use the Mesh's Smooth shading.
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
its interfaces, its post-processing and its objects. It shows an animated glTF windmill, OBJ crates
with their MTL library and texture, sparks from a sphere's surface, post-processing with a warm
colour lookup image, interfaces in the world and on the screen, and a floor repeating the Bayleaf
leaf through a material graph.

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

Every feature below works both in the editor and through commands.

### Editor

| Feature | What it does |
|---|---|
| **Docked panels**<br>Hierarchy, Scene, Game, Inspector, Project, Console, Graph, Interface, Profiler | Panels you can resize, rearrange and maximise; layouts are saved between runs. Graphs open in tabs of their own, side by side. |
| **New Project window**<br>presets and modules | A new project starts as a 3D game, a 2D game, a large world or empty, with the modules it needs and, if asked, a small sample game. |
| **Projects and prefabs**<br>`.bproject`, `.bscene`, `.bprefab` | Projects in plain folders, scenes as readable JSON, and prefabs whose copies keep their own changes. |
| **Tool palette**<br>Scene view | Move, turn and resize tools, and grips on an object's bounds that size it from the other side, on a palette dragged to any edge of the Scene view, with the tools for what the selection has: collider editing and tile painting. |
| **Data files and enums**<br>`.bdata`, `.benum` | Shapes of game data with their files, and enums (one name or several flags) shared by the whole project, in the Inspector and in scripts. |
| **Keyframes panel**<br>`.btimeline` | Keyframe animations on a time ruler, recorded from the scene and played as clips. |
| **Bringing files in**<br>drag and drop | Files dropped on the editor are copied in and placed: glTF and OBJ models, PNG, JPEG and OpenEXR images, WAV, Ogg Vorbis, FLAC, MP3 and other sounds. Each keeps import settings beside it (scale and axes; mipmaps, colour or data, BC1 or BC3 compression; streaming). |
| **Play mode**<br>Play, Pause, Step | Runs the game inside the editor and puts the scene back when it stops. Scripts reload while it plays. |
| **Profiler**<br>CPU and GPU | Each frame's time by part (scripts, physics, sound, particles, drawing) and the GPU's own time, as a graph to pause on. |
| **Accessible and translatable**<br>keyboard, screen readers, languages | Controls are reachable by keyboard and named for assistive technology, interfaces in the world included; UI tests check both. The interface goes through craft-i18n (Window > Language). |
| **Undo everywhere**<br>whole-scene snapshots | Edits, drags and graph changes undo and redo as single steps. |

### Scripts and graphs

| Feature | What it does |
|---|---|
| **WebAssembly scripts**<br>Rust SDK, hot reload | Game code runs sandboxed, with limits on fuel and memory, and reloads when the file changes. See [the script ABI](docs/script-abi.md). |
| **Visual scripts**<br>`.bscript` | Node graphs that compile to the same WebAssembly ABI: variables, lists and maps, events, contacts, object search, components, interfaces, animation and particles. |
| **Several cores**<br>an option per project | The ECS's systems, the scripts' updates and the physics step can spread over the processor's cores. |
| **Material graphs**<br>compiled to WGSL | Surface materials built from nodes, with a live preview. See [graphs](docs/graphs.md). |

### Runtime

| Feature | What it does |
|---|---|
| **Rendering**<br>wgpu | Lights, shadows, sky and models drawn smooth or flat. Positions are double precision, so large worlds don't jitter. |
| **2D** (`render2d`)<br>sprites, Tile Map, Light 2D | Sprites by layer and order, a camera in whole pixels with sharp images, tile maps painted in the Scene view, and point, spot and global 2D lights. |
| **Post-processing**<br>`.bpost`, Effects Area | Tone mapping, bloom, colour adjustment with a lookup image, vignette, depth fog, ambient occlusion and antialiasing, per scene or per camera, and areas that blend their own in by place. |
| **Model animation**<br>glTF nodes and skins | Skinned on the GPU; clips fade, mix and layer, driven by animation states (`.banim`) with events and root motion. |
| **Sprite animation** (`animation2d`)<br>Sprite Animation | Clips of frames cut from a sprite sheet, played on their own or by the same animation states as models, with events on frames. |
| **Particles**<br>Particle Emitter | Sprites or meshes from a point, shape or a mesh's surface, with size and colour curves; in a 2D game they draw among the sprites by layer. |
| **Game interfaces**<br>`.bui`, `.bstyle` | Layouts of panels, text, buttons, toggles, sliders, fields and lists, with style files and reusable parts; on the screen or standing in the world, driven by gamepad, keyboard or pointer. See [interfaces](docs/interface.md). |
| **Physics** (`physics`, `physics2d`)<br>Rapier | Rigid bodies, colliders, characters, joints with motors, ray and shape casts, in 3D and in 2D. Precision can be single or double. On desktops each step spreads over the processor's cores with the same results as on one. |
| **Sound** (`audio`)<br>craft-audio, cpal | Audio Sources heard from the camera, sounds that scripts play at a position, and long music read from its file as it plays. |
| **Gameplay** (`gameplay`)<br>opt-in roles | Input Maps, player control, game rules and saved values. |
| **World streaming** (`streaming`)<br>Streamed Areas | Parts of the world load in the background as the camera nears them; one command splits a scene into grid cells. |

### Automation

| Feature | What it does |
|---|---|
| **Commands**<br>`bayleaf-cli run`, `batch` | Every editor action can run headless, one at a time or as a batch. |
| **AI agents**<br>`bayleaf-cli mcp` | An MCP server whose tools are the commands. Agents can only read and write inside the folders you allow. See [automation](docs/automation.md). |
| **Live editor control**<br>`--control` | Agents can also drive an open editor, which shows when they can. |

## Build from source

You need Rust 1.95 or newer. To build the example scripts, you also need the WebAssembly target:

```sh
rustup target add wasm32-unknown-unknown
cargo xtask scripts                                     # build the example scripts (once)
```

Then run the editor, the player or the CLI:

```sh
cargo run -p bayleaf -- examples/showcase/Showcase.bproject   # editor with the showcase
cargo run -p bayleaf -- examples/demo/demo.bscene       # editor with the first demo; Play, then WASD and Space
cargo run -p bayleaf-player -- path/to/Game.bproject    # the game in its own window (F11: full screen)
cargo run -p bayleaf-cli -- commands                    # every command, as JSON
```

File > Export Game in the editor (or `project.export`) writes a project as a game folder: the
player program under the game's name, and its files in one pack (`game.pack`) beside it, or, in
native mode, built into the program. Build the player first
(`cargo build --release -p bayleaf-player` for a smaller, faster game). A player holds only the
modules it was built with: `cargo xtask players --release` also builds a 2D game's player and a 3D
game's, and export takes the smallest that holds the project's modules (a 2D game with 3D parts
gets the full one). In native mode the export builds a player with just the project's modules.

For the web (to put a game on a site, or on a game site as a game played in the browser), build
the web player once, then choose Web in Export Game:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked   # the version Cargo.lock holds
cargo xtask web-player                  # into target/web-player
cargo xtask serve "out/My Game"         # try the exported folder at http://127.0.0.1:8000/
```

The exported folder holds `index.html` at its top; zip it as it is to upload it. Browsers do not
run it opened from a file, so try it through a web server.

Two optional build inputs come from sibling Craft repositories:

- `CRAFT_FONTS_DIR` (a craft-fonts checkout) embeds the interface faces.
- `CRAFT_I18N_DIR` (a craft-i18n checkout) embeds the translations.

Without them the editor uses egui's fonts and English.

## AI agents

`bayleaf-cli mcp` runs headless, or drives an open editor started with `--control`. It refuses to
start until you name the folders it may read and write:

```sh
cargo run -p bayleaf-cli -- mcp --automation-read-root examples --automation-write-root out
```

Setup for Claude Code and the editor bridge is in [docs/automation.md](docs/automation.md).

## Documentation

- [Vision](docs/vision.md): decisions, layers and the milestones done so far
- [Roadmap](docs/roadmap.md): what the engine still lacks, in the milestones that come next
- [Automation](docs/automation.md): commands, the CLI, MCP and confinement
- [Interfaces](docs/interface.md): layouts, styles, parts and interfaces in the world
- [Graphs](docs/graphs.md): material graphs and visual scripts
- [Script ABI](docs/script-abi.md): what WebAssembly scripts can call
- [Branches and versions](docs/releasing.md): how `main`, `develop` and releases work
- [Rules for contributors and agents](AGENTS.md)
- [Feature names](docs/feature-names.md) and [asset attribution](ATTRIBUTION.md)

## Versions

`main` holds released versions, each tagged `vX.Y.Z` by Semantic Versioning. Work happens on
`develop`. The current version is **0.4.0**. See [docs/releasing.md](docs/releasing.md).

## License

Bayleaf Engine is dual-licensed under the [MIT License](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option. Third-party notices are in [NOTICE](NOTICE).
