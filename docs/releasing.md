# Branches and versions

## Branches

- `main` holds released versions only. Every commit on it is a release, tagged `vX.Y.Z`.
  Nobody commits on `main` directly.
- `develop` is where work comes together. Changes are made on a short branch from `develop`
  (`feature/<what>` for new work, `fix/<what>` for a bug), checked, and merged back into `develop`.
  Small changes may go to `develop` directly.
- Branches are deleted after they are merged.

## Versions

Versions follow Semantic Versioning (`MAJOR.MINOR.PATCH`). Until 1.0 the major number stays 0:

- **MINOR** goes up for a release with new features or a format change (scene, project or graph
  file versions, the script ABI), for example `0.1.0` → `0.2.0`.
- **PATCH** goes up for a release with fixes only, for example `0.2.0` → `0.2.1`.

The workspace `version` in the root `Cargo.toml` is the version all crates and apps report. It
changes only in a release.

## Making a release

1. On `develop`, run the checks in `AGENTS.md` (tests, clippy, fmt, `cargo xtask layers`,
   `cargo xtask licences`).
2. On a `release/X.Y.Z` branch from `develop`, set the new `version` in the root `Cargo.toml`, run
   `cargo check` so `Cargo.lock` follows, write the engine's golden files again (`BAYLEAF_BLESS=1 cargo test
   -p bayleaf-engine parity_tests`: `engine.info` gives the version), note the release under History below, write
   it up in `docs/changelog/` (`X.Y.Z-candidate.md` is renamed `X.Y.Z.md` and gets its date and range; a candidate file
   for the next version is started), and commit it as
   `Release X.Y.Z`.
3. Open a pull request of `release/X.Y.Z` into `main`. Once it is merged, merge `main` back into
   `develop`, so `develop` has the release commit too.
4. Tag the merged `main`: `git tag -a vX.Y.Z -m "Bayleaf Engine X.Y.Z"`, and push the tag and
   `develop` (`git push origin develop vX.Y.Z`).

A fix needed in a released version before the next release is made on `fix/<what>` from `main`,
released as a patch version the same way, and then merged into `develop`.

## History

- `v0.6.1`: the README describes 0.6.0: what is new, the features of 0.5 and 0.6 by area, and the
  guides. No change to the engine or its formats.
- `v0.6.0`: game-ready systems and the editor's working tools: save games, cutscenes on a timeline,
  prefab variants, sound groups and Sound Areas, touch input and on-screen controls; behaviour tree
  values as text, lists and maps that visual scripts read and set; visual scripts with debugging
  (breakpoints, stepping, watched objects), type conversions, typed component pins with a script's
  base, nodes each component gives, calls to another script's functions with their outputs, and
  drawing in the Scene view with line styles; Inverse Kinematics, Mix on a Plane and Skeleton Bodies;
  terrain tiles that stream; rendering: Reflection Volumes, Screen Reflections, Flat Mirrors and Scene
  Reflections; plugins (isolated in a sandbox or built in, with components, systems, commands, graph
  nodes, importers, editor parts, meshes and colliders, and the editor rebuilding itself with them,
  also in web games); undo that keeps only what changed, scene files that merge by object with a
  window to mend conflicts, the node framework with node settings in the Inspector, the Inspector's
  range bar, gizmos dimmed and dashed behind surfaces, and an export check for files outside the
  project. Formats: scene 82, project 27, graph 17, import settings 5, plugin manifest 3; older files
  still open.
- `v0.5.0`: worlds and the games in them: Terrain (sculpted and painted height maps drawn in chunks with
  distance levels, holes, layer normal maps and heights from a picture) and
  Scatter (painted or spread trees, grass and rocks, instanced, with wind, far cards and collision);
  Splines (curves edited in the Scene view with handle modes and roll, Follow Spline, Spread Along
  Spline, models bent along a curve, snapping to the ground); navigation (areas baked from colliders and
  Tile Maps, paths across joined areas, agents that avoid each other and are moved by physics, links for
  jumps and doors, moving obstacles, side-view 2D areas with jumps between ledges); behaviour trees and
  their Move To; game text in many languages (`.btext` tables) and content packs the game loads and lets
  go; 2D: one-way 2D colliders, sprites cut in nine, Shadow Caster 2D, sprite images packed into sheets
  at export, materials on sprites, and Tile Maps with layers, isometric and hexagonal grids, tiles joined
  by their neighbours and animated tiles; rendering: decals, baked light areas, a lighting asset's sky,
  many small lights in clusters, levels of detail, culling, image streaming and particles on the GPU;
  models placed as objects with their lights, cameras, custom properties and morph targets; basic
  shapes are model files in each project's `shapes` folder; the editor: a Modules window, eight themes
  (two of high contrast), export progress with a finish notice that opens the game's folder, folder
  colours and corner badges, rectangle selection, the Bounds tool, a Create menu for behaviour trees and
  animation states, the Editor Guide (F1), and number fields that step by keyboard. Formats: scene 60,
  project 21, import settings 3, tile set 4, keyframe animation 2, height map 2,
  navigation 3, game text 1; older files still open.
- `v0.4.0`: 2D games: sprites drawn by layer and order, a 2D camera in whole pixels with sharp images,
  Tile Maps painted in the Scene view from tile sets cut from images, Light 2D (point, spot and global),
  Sprite Animation clips from sprite sheets, and 2D physics on its own Rapier 2D build with Rigid Body 2D,
  Collider 2D and Joint 2D; a project chooses its modules (3D and 2D drawing, physics, sound, gameplay,
  world streaming, tile maps and more), and the New Project window starts from a preset with an optional
  sample game; animation: skinned models on the GPU, clips faded, mixed and layered, animation states
  (`.banim` graphs), keyframe animations edited in the Keyframes panel, clip events and root motion;
  data shapes and data files, and enums (with flags) shared by the whole project; visual scripts gain
  events, lists and maps, contact events, Enum Value and Normalize; Effects Areas blend post-processing in
  by place; the ECS, the scripts and the physics step can run on several cores; Cast Physics Shape and
  Cast Ray with a radius; export for the web and native players with the game's files in one pack; a
  Scene view tool palette on any edge with tools for what the selection has; a Mesh's Shading (As Made,
  Smooth, Flat); the editor's Theme (Auto, Light, Dark) and Personalization; component reset; noise
  without seams between its cells. Formats: scene 35, graph 12, project 14, interface layout 2,
  post-processing 3, import settings 2, data file 1, data shape 3, enum 2, lighting 1, tile set 1,
  keyframe animation 1; older files still open.
- `v0.3.0`: game interfaces: `.bui` layouts and `.bstyle` style files drawn over the game or standing in
  the world, edited in the Interface panel, with parts, keyboard and gamepad focus, elements that block
  the pointer, and script and visual-script nodes; particle systems (the Particle Emitter, from a mesh's
  surface, with size and colour curves); post-processing (bloom, tone mapping, colour adjustment with a
  lookup image, vignette, depth fog, ambient occlusion, and antialiasing Off, Fast or Fine with
  multisampling on or off); material nodes for a stylised look (lights, view direction, Step, Posterize,
  Remap, custom lighting, outlines) and patterns (Fractal Noise, Voronoi, Waves, Gradient, Random);
  Power, Square Root, Vector Length, Lerp and Inverse Lerp, with math outputs taking their inputs' type;
  lighting assets and scene settings; prefabs edited on their own; graphs in tabs of their own; a
  profiler with the GPU's time; files brought in by dropping them (OBJ, OpenEXR, FLAC; glTF animations
  played by Model Animation; images as colour or data with BC1/BC3 compression; sounds streamed from
  their file); Export Game with a script mode per platform (interpreted, compiled, native) and export
  for another desktop system; a showcase example. Raycast is now Cast Ray, after the feature-name check.
  Formats: scene 23, graph 6, project 9, interface layout 2, post-processing 3, import settings 1;
  older files still open.
- `v0.2.0`: visual scripts gain functions (Function, Return, Call Function), typed properties declared in
  the script's panel with Set Property nodes, and a Negate node; script properties have types
  (number, whole number, true/false, vector, colour, text, object) in the Inspector and the Rust SDK
  (`Script::PROPERTIES` is now `&[Property]`); File > Export Game writes a project as a game folder;
  the graph editor gets box selection, right-drag panning, Delete on nodes, nodes that keep up with
  the pointer and side-by-side pins. Formats: scene 16, graph 5, project 5; older files still open.
- `v0.1.0`: the first numbered version. Milestones M0 to M5 are done, M6 (gameplay framework) and
  M7 (physics, audio, streaming) are started, and the editor is translatable; see `docs/vision.md`.
