# Changelog

What each release brings, newest first. Each entry says what game makers get, then the commits that
brought it: the merge into `develop` for work done on a branch, else the commit itself. The short
summary of each release is under History in `docs/releasing.md`; the plans and decisions behind the
features are in `docs/roadmap.md` and `docs/vision.md`.

## Unreleased

On `develop` after `v0.5.0` (`v0.5.0..develop`).

### Gameplay

- Save games: the Saved Object component marks what to keep, and slots save and load a scene's
  objects from scripts, visual scripts, agents and the Game tab's Saves; a browser game keeps its
  slots in the browser. (f4a274d)
- Cutscenes: a scene's timeline with camera cuts that blend, sound and event tracks and On/Off and
  clip tracks, played by the Cutscene Player or by scripts and edited in the Keyframes panel; the
  Frame Target keeps a camera on an object. (74e72fd)
- Prefab variants: a prefab made from another keeps only its own changes and follows its base, with
  Create Variant, a Variant card, and Revert and Apply to Base per field and per component. (ddc8a96)

### Animation

- Models with the same skeleton share clips, Mix on a Plane mixes clips by two parameters,
  Inverse Kinematics puts feet on the ground and hands on a target, and Skeleton Bodies let a model
  fall limp and get back. (b59d3ee)

### Sound

- Sound groups with volume, mute, filters, echo and ducking; Sound Areas change a group around the
  listener; scripts set group volumes, which are kept between plays; Ogg Vorbis and FLAC stream a
  part at a time. (01dcf08)

### Input

- Touch gestures for scripts and bindings, on-screen controls (the Virtual Stick and the On-Screen
  Button), players rebinding the Input Map in the game, and gamepad vibration. (4099138)

### Game interfaces and text

- Game text picks plural forms by count, and an interface gets a ready-made language menu
  (Add > Language Menu). (ddc8a96)
- Interface images can be cut in nine, so their corners keep their size. (71cb166)

### Worlds and terrain

- Terrain splits into tiles that stream with Streamed Areas and keep their seams when sculpted;
  Scatter's far cards show the model and painted things lean with the surface; bent models are
  drawn in pieces. (de74166)
- Navigation bakes Terrain ground, bent models and scattered trunks, and Character 2D agents jump by
  physics. (de74166)

### 2D

- Tile Maps get one-way tiles, 2D shadows from their solid tiles, staggered isometric grids and
  joined painting on hexagonal grids; a Character 2D drops through one-way colliders; Shadow Casters
  2D can let some light through and lights have a size. (71cb166)

### Fixes

- Tile set cards read the set again after the editor changes it. (9c6fdbd)
- The Inspector keeps a component's empty file fields when another field changes. (689c989)
- A build with terrain and navigation but no physics no longer warns. (cfb5f16)

### Project

- The 0.5.0 release merged back into `develop`, and the engine's golden file gives back version
  0.5.0. (64ecbf1, e6d5468)

### File formats

Scene 69, project 22, graph 13, timeline 3, interface layout 4, input map 3, tile set 5,
navigation 4, and save slots (`.bsave`) 1, new; older files still open.

## 0.5.0

Released 2026-12-15. Covers `v0.4.0..v0.5.0`.

### Worlds and terrain

- Terrain: ground from a height map, sculpted and painted in the Scene view, drawn in chunks with
  distance levels, with height-field collision; Scatter spreads trees, grass and rocks over it,
  instanced. (4c8160b, 919e6b0)
- Terrain holes, heights from a picture, layer normal maps; Scatter wind, far cards, collision and
  painting onto any surface; the editor picks a terrain's height map. (cb5bbf7, bcb351f)
- Splines: curves edited in the Scene view, Follow Spline, Spread Along Spline, and scripts that
  sample a spline. (f6cbe1c)
- Splines further: handle modes, roll, snapping to the ground, models bent along a curve, and spreads
  turned into objects. (64f55bc)

### Navigation and AI

- Navigation: areas baked from colliders and Tile Maps, paths, agents that avoid each other, and
  links for jumps and doors, for scripts, visual scripts and agents, with a Scene view overlay.
  (36958c8)
- Navigation further: paths across joined areas, agents moved by physics bodies and Characters,
  moving obstacles, a new way when a door shuts, and side-view 2D areas with jumps between ledges.
  (c062ee6)
- Behaviour trees: a graph kind with flow, decorator, task and sense nodes, the Behaviour Tree
  component, tree values, and a live view of the running tree. (8f92f77)
- A behaviour tree's Move To walks a navigation path, Run Function takes inputs and gives outputs,
  and the Inspector shows the tree values while playing. (f6ebead)

### Content packs

- Content packs: a project names its packs and tags files with them; scenes list the packs they
  need; exports write each pack to its own file, loaded when a scene needs it and let go after;
  `asset.uses` finds every file a file uses. (b793c75, d0eb12d, 8f98c0c, 2a8557a, 44e9080)

### Game interfaces and text

- Game text in many languages: `.btext` tables, the project's languages, nodes and script functions
  to read them, interface text that follows the language, a check of missing texts, and the Game
  Text panel. (cc95236, d0eb12d, 8f98c0c)
- The engine's own messages are shown in the editor's language. (115b432)

### 2D

- Tile Maps further: layers, isometric and hexagonal grids, tiles joined by their neighbours, and
  animated tiles. (63001cf)
- One-way 2D colliders, sprites cut in nine, Shadow Caster 2D, and sprite images packed into sheets
  at export. (af121b4)
- Materials on sprites: a Sprite's material graph runs in the sprite shader. (64f55bc)
- Normal maps for sprites, sheets and tile maps, lit by 2D lights. (34855f5)
- Image sequences become sprite sheets, made again when the frames change. (d35238f)
- Character 2D: a walking character for the 2D world. (615f47c)
- Particles in 2D games draw with the sprites when 3D Drawing is off. (19292a9)

### Rendering

- Shapes out of the camera's view are not drawn, and each shadow face draws only what it sees.
  (2fc045a)
- Models draw simpler levels of detail when small on screen. (e3f54b5)
- Hundreds of small lights through light clusters. (c379455, dd9dcb0)
- A lighting asset's Sky Image is drawn as the sky, lights shapes and is reflected. (6c7f513)
- Baked Light Areas: light from all around, worked out ahead. (20e89bc)
- Decals: an image laid onto the surfaces inside a box. (c6b939d)
- Particles on the GPU: an emitter's On GPU keeps up to a million particles. (6905689)
- Image streaming: a large image keeps on the GPU only the sizes the frame needs. (dfaac83)
- Still shapes draw merged: a Mesh's Still joins look-alike shapes into one mesh. (5201b08)
- Sun shadows cover what the camera sees, not the whole scene. (0f83f0e)
- One graphics backend a process, with OpenGL only where nothing else has a GPU. (b6c0c2e)
- The Game and Scene views show their picture on whole screen pixels, and the Scene view grid
  reaches as far as it fades. (723cc80, 7fe6cc2)

### Models and importing

- Place as Objects: a model's nodes stay objects, with its lights, cameras and custom properties.
  (fe4ea77, 74ab3ba, d63e4dc)
- Morph targets from a model, weighed by animations, the Mesh and scripts. (78bff66)
- The rest of a glTF material is read, and a model's material can become a material graph; glTF
  files with their data inside as text load. (47c8c5f, 5fffbb5)
- FBX models, and OpenEXR light brighter than 1 kept. (1823d4e)
- The basic shapes are model files in each project's `shapes` folder. (d0c17a9)
- Import defaults in Project Settings. (ee4ea4b)

### Physics

- Colliders shaped by models (Mesh and Convex), and script rays meet colliders only. (f3aab0f)
- A flat Plane collider in 3D. (7b0fa97)
- Area queries: every collider a ball, a box or a ray meets, for scripts and agents. (57b5499)
- Layers named in Project Settings, kept apart by physics and chosen by queries. (8d209db)
- Bodies move smoothly between steps, and hinged chains hang still. (dbfe009)

### Scripting and visual scripts

- Scripts change the scene's lighting while playing. (bea09b6)
- Modifier keys, action release, the mouse wheel, ceilings and gravity scale for scripts. (024fbb3)
- Scripts read, set and push a character's velocity in every direction. (f2474a1)
- A game locks the pointer and looks around by the mouse's own motion. (4fa69b6)
- Mouse movement bindings, LookLeft and LookRight in new Input Maps, and Player Control that keeps
  the camera's heading and walks in 2D. (b54bf86, 15ad2f6)

### Animation

- The Keyframes panel is fit for work: zoom, box select, stretch, snap and curves. (977cf1a)

### Editor

- The Modules window, and a module can be turned on at any time, bringing what it needs. (a28d6f0,
  80c1d3e)
- Eight editor themes, two of them high contrast. (8036db9)
- Folder colours and corner badges in the Project panel, with a new folder icon. (6510176)
- Rectangle selection, Shift + click, a right button that flies or orbits, and dragging a selected
  row moves the whole selection. (b37c972, 69c4cc7, b7e0429, 62dcf5c, 42e958c)
- The Bounds Tool, and the W, E, R and T keys in the Scene view. (8270199)
- Snapping by a step you choose, and Keep Proportions as a chain link beside Scale. (e871d36,
  4b47501, 5afeca9)
- Cameras show what they see in the Scene view. (4842d4f, 24571fa)
- Add Component finds by typing, and a component's title folds it on a double click or Enter.
  (80fed16, d79a0ea)
- Fields that take a project file search the whole project in a popup. (a65cdb2)
- Whole-number fields step by one from the keyboard and screen readers. (b2b1c9b)
- The Frame Readout over the Game view. (daafefb)
- Fewer instructions on screen: an "i" holds them, and Help > Editor Guide (F1) teaches the editor.
  (9b275af)
- A Create menu entry for Behaviour Trees and Animation States. (f2ddaff)
- New Project: a click anywhere on a module's tile shows it in the details. (b91e5bc)

### Export and players

- Players with only the game's modules, the game's icon, Streamed Areas on the web, and screen
  readers in exported games. (e137544)
- Choose the scenes a game takes and the one it starts with; the Export window in tabs. (e6e1ddc)
- Export progress for every export, with Cancel, a notice when done, and the game's folder opened.
  (774dbb4)

### Automation and agents

- `scene.render` draws particles, interfaces and a chosen moment. (feefa09)

### Fixes

- A scene file from a newer version is refused again. (2bbe445)
- Set Component says once when it does nothing. (b7855ae)
- Wrapped interface text no longer overlaps the text under it. (c8debf1)
- A new project's objects get their own IDs. (f3068f5)
- Flying the Scene view goes on over the Bounds and collider grips. (9d39485)
- OpenGL draws 3D pictures again. (813a9d9)
- Behaviour tree sight sees objects without colliders when physics runs. (1d9dfae)
- Behaviour trees and navigation: fixes from review and the fix checks. (150e242, 42fdaa7)
- The Interface view's Image picker offers only PNG and JPEG, and a Part's Layout picker has no None.
  (57eb837)
- Command batches in a build with world streaming keep their own expected files. (372e753)

### Docs

- The roadmap after 0.4.0 (M12 to M19) and its updates, and the demo gaps found by a third-person
  demo. (c605e95, f1e41f4, 0121bc0, 65e65f2, 930e10a, e210be8, 2b2c47d, b70d957, c6e499b)

### File formats

Scene 60, project 21, import settings 3, tile set 4, keyframe animation 2, height map 2,
navigation 3, game text 1; older files still open.

## 0.4.0

Released 2026-12-08. Covers `v0.3.0..v0.4.0`.

### 2D

- Sprites draw by their own path, by layer and order. (2a97d3c)
- A 2D camera in whole pixels, sharp images and the Scene view's 2D mode. (3cc0ddb)
- Tile Maps painted in the Scene view from tile sets cut from images. (1fe2e47)
- Light 2D: point, spot and global lights for sprites. (7656e7f)
- Sprite Animation: frame clips from sprite sheets, played like model clips. (8dc956e)
- Move, turn and resize handles that fit the 2D view. (77fcfc3)

### Modules and new projects

- A project chooses its modules (3D and 2D drawing, physics, sound, gameplay, world streaming, tile
  maps and more). (ab2287e, caffd20, 932be44, 9a81939, 203e84b)
- The New Project window starts from a preset, with Presets and Modules tabs. (967bfe9, 81fe892)
- Sample games for the 3D, 2D and Large World starting points. (c7cf505)

### Physics

- 2D physics on its own Rapier 2D build, with Rigid Body 2D and Collider 2D. (87b1e0f, 853173f)
- Joint 2D: fixed, hinge and slider joints for 2D bodies. (5bc9cd4)
- Cast Physics Shape, and Cast Ray with a radius. (1ec6104)
- Cast Ray meets a Tile Map's solid tiles. (6817f60)
- Trigger colliders are drawn with whole lines, in yellow. (58a2cf9)

### Animation

- Skinned models on the GPU; clips faded, mixed and layered; animation states (`.banim` graphs);
  clip events and root motion; following a joint; clip previews and skeletons in the Scene view.
  (7d934ff)
- Keyframe animations edited in the Keyframes panel and played as clips of animation states.
  (6c9b2fb, 8b92011)

### Data

- Data shapes and data files. (1e8d4bf, d08f5ca)
- Enums shared by the whole project, and enums of flags. (5f496d1, a101d82)
- Own icons for data shapes, data files and enums. (ac1551f)

### Scripting and visual scripts

- Events in visual scripts, and every script a component whose events can be targeted and
  subscribed to. (2a9fddd, 8389be1)
- Lists and maps in visual scripts. (caec052, 8774f34, 0b12ee0, 24c36a9)
- Contact events in visual scripts, and the other object in the Rust SDK. (84e0d41)
- Normalize and Enum Value nodes. (a29a70a, 3532063)
- One node per job: Variable, Set Variable, Property and Set Property of any type, and Interface
  Value of a number or text. (1ea85d9, 57487b4)
- File types for visual script variables and properties. (6a6e49a)
- A project sets how long one script call may run. (9f2098e)
- Scripts run on several threads, and run faster: one module runs every object of its file, and the
  scripts' view of the objects is kept from step to step. (2bd01dc, 4da90c9, bf4c6f8, a3a359a,
  64c5b13, faef7cc, f3ba196, 8cbfddf, 8efed7b, e41afa4, 5ba84dd, c0cb795)
- The script panel: types, kinds and keys of a variable in rows of their own, tidier fields in
  nodes, and a pin-shaped button for what a value holds. (a896f41, 547923d, 9061836)

### Rendering

- Effects Areas blend post-processing in by place. (29ae642)
- Antialiasing menus: 1, 2, 4 or 8 samples, and named smoothing. (20fd484)
- A Mesh's Shading: As Made, Smooth or Flat. (0b007c4, 17d7d5e)
- Noise without seams between its cells. (80a5255)

### Performance

- The ECS's systems and queries, and the physics step, can run on several cores. (94950c8, 538fc25)
- Benchmarks of the script runtime, loading at 100,000 objects and the physics step. (40d4e82,
  1a617f8, c3d939d, feb7475, a0df1c6)

### Editor

- A Scene view tool palette on any edge, with tools for what the selection has. (1b6bf8e, 71204c4)
- Theme (Auto, Light or Dark) and Personalization in Project Settings > Preferences, with lines to
  nested objects in the Hierarchy and a compact icon view. (1c2e61a, fc35ea9, 181ac8b)
- Component reset, to defaults or to the prefab's values. (d666b25)
- Objects added from the Hierarchy's menus. (0406019)
- Number fields keep dragging when the pointer reaches the window's edge. (a1546af)
- Move in a plane with the move gizmo's squares, and hold Ctrl to go in steps. (c3d736d, bf6f440)
- The component card menu with Edit Script; Remove only from that menu. (9dcaf46, 52f8700)
- Back and forth through the Project panel's folders with the mouse. (0cd5636)
- A grouped Create menu in the Project panel, and clean corners on icons. (37c87c2, e57de2d)

### Export and players

- Export for the web: a player that runs in a browser. (cd533a3)
- Exported games' files in one pack, built into a native player, with build progress. (1852324,
  39bd6a8)
- Export refuses a player older than the editor's formats, and a game that cannot start says why.
  (d35cd03)

### Fixes

- A native script's `input_map_set` passed its arguments in the wrong order. (fb630b9)
- A list item's field stays inside the script panel. (6f8df03)
- A layout is read again when it changed within its file time's coarseness. (a290aed)
- A body moved by a script goes on from where it was put. (fb4a992)
- New Scene stays in the open project. (ff9d962)
- World panels each draw with their own renderer, so their text stays their own. (5f6608d)
- Export's hint to build the player matches the editor's profile. (447945d)
- A smooth sprite read stops half a pixel inside the frame, so edges keep their own colour. (4c42645)

### Docs and project

- The M11 plan, the README's showcase of the sample games, and animation graph golden files at
  graph version 12. (636477e, a8c3ea8, bdf024c)
- A C# port was designed, built in stages and stopped; the Rust tree came back to the repository's
  root, and the port is kept on `archive/csharp-port`. No C# work is in this release. These are its
  main steps; the port's other commits lie between them. (05eff47,
  5954bcf, a8e6edb, 35bc214, 38c39e3, 6883f6f, c2e63c8, f62dac5, 80eb6d9, 0033dc5, 616feb8,
  db04adb, c8b30f2, a4acc31)

### File formats

Scene 35, graph 12, project 14, interface layout 2, post-processing 3, import settings 2, data file 1,
data shape 3, enum 2, lighting 1, tile set 1, keyframe animation 1; older files still open.
