# Roadmap after 0.4.0

Status: proposal, 2026-12-08. Milestones M0 to M11 are in `docs/vision.md`; this file lists what the
engine still lacks, grouped into the milestones that come next, most needed first. Each item becomes
a plan of its own (with its commands, tests and checked names) when its milestone starts; the order
within a milestone is a suggestion. Feature names here are working names: a user-visible name is
checked and recorded in `docs/feature-names.md` before it ships.

## M12 Finish what is started

Items earlier milestones left open, and gaps found while building the sample games.

- **Several shadow-casting lights at once.** Today one light casts shadows at a time (M2).
- **Players with only the game's modules.** Prebuilt players per set (2D, 3D, everything), then a
  player built per project at export (`docs/modules.md`, steps 4 and 5).
- **Export details.** The program file's own icon; a Linux player built from Windows and AppImages;
  Streamed Areas on the web; screen readers reading the game's interface on the web (M8, M10).
- **Particles in 2D games.** Particle Emitters draw only with 3D Drawing; a 2D game without it gets
  none.
- **Sharp images by default in 2D projects.** Pixel art needs Sharp Pixels set on every image by hand.
- **`scene.render` draws everything the views draw.** It leaves out particles and interfaces and
  always draws time 0, so a headless picture of a scene differs from the Game view.
- **Scripts change the scene's lighting while playing.** The sky, the light around everything and fog
  come from a lighting asset that scripts cannot touch; only lights are reachable today.
- **Set Component says when it does nothing.** Setting a component an object does not have is
  silently ignored; it should warn in the console, as other refused calls do.
- **Rays against a model's exact shape** (M3): today they meet colliders only.
- **Images and models still waiting for libraries.** FBX (craft-zip's licence question), KTX2, OpenEXR
  kept above 1 (today clipped to 8 bits), and glTF morph targets (left out).
- **Languages.** Right-to-left languages once the layout mirrors; the engine's own messages
  (command errors, the console, the CLI) through the translation system (AA 16 departure).
- **Interface text wrap.** A wrapped title overlapped the text under it on a small sign; check the
  layout of wrapped text inside fixed-size boxes.

## M13 Rendering at scale

What a larger 3D scene needs to stay fast and look finished.

- **Culling.** Objects outside the camera's view (and a light's, for shadows) are not drawn; later,
  objects hidden behind others.
- **Many copies drawn at once.** Objects that share a mesh and material draw as one instanced call;
  static objects can be merged.
- **Level of detail.** A model gives simpler meshes for distance, switched (or faded) by screen size.
- **More lights.** Beyond 8 lights a frame: lights sorted into screen tiles or clusters, so a scene
  can have hundreds of small lights.
- **Light from the surroundings.** A sky from an HDR image or a cube of images that lights and
  reflects; reflection volumes placed in the scene for reflections of other shapes (M2 left both
  open); screen-space reflections as a post-processing effect.
- **Baked light.** Indirect light computed in the editor and stored (light maps or light volumes),
  for scenes whose light does not move.
- **Decals.** Images projected onto surfaces (marks, dirt, signs).
- **Particles on the GPU** for effects with many thousands of particles; the CPU path stays for the
  web and for tests.
- **Image streaming.** Large images load their smaller mip levels first and the rest as the camera
  nears.

## M14 Building worlds

- **Terrain** (a module): a height map sculpted in the Scene view (raise, lower, smooth, flatten),
  painted with material layers, with collision for physics, split into chunks for culling and
  streaming.
- **Scattering** (part of terrain, usable without it): trees, grass and rocks painted onto surfaces,
  drawn instanced, with distance fading.
- **Splines** (planned in `docs/modules.md`): curves edited in the Scene view; objects follow or
  spread along them; meshes bent along them (roads, fences, rails).
- **Navigation** (a module): walkable areas baked from the scene's colliders, paths found on them,
  agents that follow paths and avoid each other, links for jumps and doors; 2D as well as 3D.
- **More collider shapes.** Convex hulls and exact meshes of models for 3D physics, height fields for
  terrain; one-way platforms for 2D.
- **2D tile maps, further.** Tiles that pick their look from their neighbours (rules for edges and
  corners), several layers in one map, isometric and hexagonal grids, animated tiles.
- **2D drawing, further.** Shadows from 2D shapes for Light 2D, sprites stretched by nine slices for
  frames and panels, images packed into sheets at export, 2D materials (material graphs on sprites).

## M15 Gameplay systems

- **Save games.** Slots that save and load the state of a scene's objects (their components and
  script properties, chosen per object), beside today's saved values.
- **Game text in many languages.** Text tables for the game's own text, chosen by the player's
  language, read by interfaces and scripts; the editor edits and exports them.
- **Behaviour for characters.** State graphs for behaviour (the animation states' editor and runtime
  used for decisions), with nodes for seeing, hearing and moving along a navigation path.
- **Cinematics.** A timeline for a whole scene: camera cuts and moves, objects' animations, sounds and
  script events on tracks, played by a script or at start; cameras that follow a path or frame a
  target.
- **Animation, further.** Inverse kinematics (feet on uneven ground, hands on a target), ragdolls
  from a model's skeleton and the Joint component, clips shared by models with the same skeleton,
  mixes by two parameters (walk direction and speed).
- **Sound, further.** Groups of sounds with their own volume (music, effects, voices) that the game's
  settings change, effects on a group (echo, low-pass), quieter music while a voice plays, areas that
  change the effects, and streaming for Ogg Vorbis and FLAC.
- **Input, further.** Touch (taps, drags, pinches) and on-screen controls, players changing their own
  bindings in the game's menu (saved between plays), gamepad vibration.
- **Prefab variants.** A prefab made from another, keeping its own changes and following the base's.

## M16 Editor and workflow

- **Debugging visual scripts.** Breakpoints on nodes, stepping, the values on pins while playing, and
  the path a step took drawn on the graph; a guide for debugging Rust scripts.
- **Where a file is used.** The Project panel shows what names a file (scenes, prefabs, materials,
  data files), and renaming or moving a file mends every reference.
- **Several scenes open at once.** Scenes added to the open one for editing (a level split by area or
  by discipline), each saved to its own file.
- **Placing comfort.** Snapping to the grid, to surfaces and to vertices while moving; aligning and
  spreading selected objects; saved Scene view cameras.
- **Game view sizes.** The Game view at chosen resolutions and aspect ratios, to check interfaces and
  cameras.
- **Third-party plugins.** The plugin model `docs/modules.md` leaves open: what a plugin may touch, how
  it is sandboxed (likely WebAssembly) and loaded; then editor plugins that add panels, inspectors,
  importers and commands.
- **Undo for very large scenes.** Steps that store each command's inverse instead of a snapshot of the
  whole scene (an open question in `docs/vision.md`).
- **Version control.** Scene and prefab files that merge cleanly, and a way to mend a conflicted file
  in the editor.

## M17 Platforms and reach

- **Phones and tablets.** Android first, then iOS: the player built for them, touch input (M15),
  safe areas, pausing when sent to the background.
- **Desktop packages.** A signed macOS app bundle; Linux and macOS built and tested on every change.
- **Assets made per platform at export.** Image compression each platform reads (BC7 for desktops,
  ASTC or ETC2 for phones), sounds re-encoded, unused files left out.
- **Crash reports.** A game that fails writes what happened to a file the player can send.
- **Scripts in other languages.** Guest SDKs beyond Rust (an open question in `docs/vision.md`): which
  languages first, and how their SDKs are shipped.
- **Native visual scripts.** The second back end of the visual script compiler planned in M8, if the
  profiler shows scripts still weigh on a frame.

## Later

Large enough to need their own design before they are planned:

- **Networked games** (a module): objects and values shared between players, a host and clients,
  prediction and correction for movement, lobbies.
- **Virtual and mixed reality** through OpenXR, if wgpu's support allows it.
- **Consoles**, which need their makers' agreements and tools first.
