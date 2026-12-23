# Roadmap after 0.4.0

Status: proposal, 2026-12-08. Milestones M0 to M11 are in `docs/vision.md`; this file lists what the
engine still lacks, grouped into the milestones that come next, most needed first. Each item becomes
a plan of its own (with its commands, tests and checked names) when its milestone starts; the order
within a milestone is a suggestion. Feature names here are working names: a user-visible name is
checked and recorded in `docs/feature-names.md` before it ships.

## M12 Finish what is started

Items earlier milestones left open, and gaps found while building the sample games.

- **Several shadow-casting lights at once.** (Done before this roadmap: Project Settings > Graphics
  sets how many lights cast shadows at once, up to four.)
- **Players with only the game's modules.** (Done: `cargo xtask players` builds the 2D and 3D sets,
  export takes the smallest player holding the project's modules, and native exports build one with
  just them; `docs/modules.md`, step 4.)
- **Export details.** The program file's own icon; a Linux player built from Windows and AppImages;
  Streamed Areas on the web; screen readers reading the game's interface on the web (M8, M10).
  (Done: a Windows game's program shows the game's icon, in native mode too; Streamed Areas load in
  a browser, each read at once as it comes within reach; the web page keeps a hidden copy of the
  game's interface for screen readers. Left: the Linux player from Windows and AppImages, which need
  a cross-compiling linker and the AppImage runtime on this computer.)
- **Particles in 2D games.** Particle Emitters draw only with 3D Drawing; a 2D game without it gets
  none.
  (Done: without 3D Drawing, particles draw with the sprites, at their emitter's Layer and Order
  (scene version 36), those that add their light added to what is behind.)
- **Import defaults in Project Settings.** An Import tab holds what each new file brought in starts
  with: for images Sharp Pixels, mipmaps, compression and colour or data; for models the scale and
  up axis; for sounds whether they stream. Images stay smooth by default, 2D projects too (art
  rendered or painted in Blender is not pixel art); a pixel-art project turns Sharp Pixels on once
  there instead of on every image. Files already in the project keep their own settings, and a
  command applies the defaults to the files of a folder when asked.
  (Done: Project Settings > Import, `settings.import` (project format 15), which `asset.import`
  gives each file it brings in; Apply Import Defaults on a folder in the Project panel, and
  `asset.importSettings.applyDefaults` for agents.)
- **Gathering what is in an area.** Sphere and box queries that give every collider and character
  inside them (not only the first a cast meets), in 3D and in 2D (a circle and a box there), for
  scripts (SDK calls and visual script nodes giving a list of objects) and agents (a
  `physics.*` command). With them: casts that give every hit along their way, and a query or a ray
  that takes only some layers (below).
  (Done: `physics.overlap` and `all` on `physics.raycast` and `physics.castShape` for agents, in
  both worlds; `overlap` and `raycast_all` in the script ABI and SDK, and the For Each Object
  Within Radius, For Each Object in Box and For Each Ray Hit nodes, which meet colliders only,
  and take layers since the next item.)
- **Layers.** Named layers the project defines in Project Settings (up to 32, a few built in: the
  default one, the player's, triggers), and a layer for each object, chosen in the Inspector and
  kept by prefabs. Physics filters by them: a table in Project Settings says which layers meet
  which, for bodies, characters and triggers, in 3D and in 2D; rays, casts and area queries take
  the layers they look for; contacts and trigger events come only between layers that meet. Scripts
  read and change an object's layer and pass layer lists to queries (SDK calls and visual script
  nodes), and agents do the same through commands. Later the same layers choose what a camera
  draws and what a light lights.
  (Done: the `layer` component (scene format 37) and Project Settings > Layers (project format
  16), with names for layers 3 to 31 and a table of which layers meet; the Inspector's Layer field
  under the name; Rapier collision groups in both worlds, so bodies, characters and triggers on
  layers kept apart never meet; `layers` on `physics.raycast`, `physics.castShape` and
  `physics.overlap`; `scene.object.setLayer`; `layer_*` in the script ABI and SDK, Layer Of and
  Set Layer nodes and a Layers setting on the For Each nodes. Cast Ray takes layers with the item
  on rays below.)
- **A Keyframes panel fit for work.** Today it is cramped and stiff: in a low docked panel only the
  first track shows, the end of the ruler is cut off, and the focused key's settings sit below the
  lanes where a short panel never shows them. Needed: a layout that works at any panel size (the
  toolbar wrapping or folding into a menu, lanes that scroll on their own while the ruler and the
  track names stay in place, the key's settings beside the lanes or in the Inspector); zooming and
  scrolling along time with the wheel and a drag; selecting keys by dragging a box, moving and
  stretching a selection with the mouse, snapping to frames and to other keys; editing a key's value
  in place; a curve view for how a value changes between keys, with handles; tracks that fold by
  part and component; and adding a track by picking a field in the Inspector while recording. Each
  through `timeline.*` commands, by keyboard as well, with the accessibility check left on.
  (Done: the ruler and names stay while the lanes scroll; the toolbar folds the key's settings
  into a Key menu when narrow and shows them beside the lanes when wide; Ctrl and the wheel zoom,
  Shift and the wheel, a middle drag and the Visible Time bar scroll; a box selects keys, which
  move together and stretch from the brackets on the ruler or with [ and ]; keys snap to frames
  (a timeline's frame rate, format 2), other keys and the playhead; Enter or a double-click edits a
  key in place; Curves shows the track in use as a graph whose handles give a key a curve ease
  (`curve` on `timeline.key.set`); parts and components fold; while recording, the Inspector's
  key button beside a field adds its track. `timeline.key.move` takes `scale` and `pivot`.)
- **`scene.render` draws everything the views draw.** It leaves out particles and interfaces and
  always draws time 0, so a headless picture of a scene differs from the Game view.
  (Done: particles, world panels and screen interfaces are in the picture, the interfaces painted
  on the CPU by the editor's layer, which `bayleaf-cli` and the editor install; `time` picks the
  moment, the particles run up to it, and while the game plays the picture is of its moment.)
- **Scripts change the scene's lighting while playing.** The sky, the light around everything and fog
  come from a lighting asset that scripts cannot touch; only lights are reachable today.
  (Done: `lighting_get` and `lighting_set` in the script ABI, `lighting` and `set_lighting` in the
  SDK, Get Lighting and Set Lighting nodes, and `play.lighting` for agents; a change lasts until
  play stops, and the views, the player and `scene.render` draw it.)
- **Set Component says when it does nothing.** Setting a component an object does not have is
  silently ignored; it should warn in the console, as other refused calls do.
  (Done: `component_set`, and so Set Component and the SDK's `set_field`, says once per object,
  component and field why it did nothing: no such component, no such field, or read only in play.)
- **Rays and casts against model colliders** (M3). Rays meet colliders only, on purpose; what is
  missing is colliders shaped by a model (a mesh from a glTF or FBX file, as it is or as its convex
  hull), so a ray meets a custom collider as well as a box, sphere or capsule. Scripts' rays still
  also meet meshes and sprites without a collider, by their box; they are to meet colliders only,
  as physics rays do.
  (Done: the Collider's Mesh and Convex shapes take a model (its own Model, else the object's Mesh
  model; scene format 38), in physics and in scripts' rays alike, which now meet colliders only;
  Cast Ray has Layers. A model that cannot be read leaves a box of the collider's size, and the
  console says so. FBX models come with the FBX reader below.)
- **Images and models still waiting for libraries.** FBX (craft-zip's licence question), KTX2, and
  OpenEXR kept above 1 (today clipped to 8 bits).
  (Done but KTX2: FBX 6 and 7 models, binary or text, through craft-mesh (MIT-0, which craft-zip's
  `zip` brings, is on the licence list now), turned to Y up and metres as the file says; OpenEXR
  light brighter than 1 is kept in half-precision floats and drawn as it is, the previews clipped.
  KTX2 waits for a reader in craft-libs.)
- **Languages.** Right-to-left languages once the layout mirrors; the engine's own messages
  (command errors, the console, the CLI) through the translation system (AA 16 departure).
  (Done but right-to-left: what the engine says to people (command errors, why a command is
  unavailable, console lines, play's problems) is an English template with its values, which the
  editor shows in its language, counts in the language's own forms; agents, the CLI and log files
  read the English. Game interfaces mirror for right-to-left languages, which the game's language
  menu offers ([interface](interface.md)); an image that points one way says so with the style
  property `mirrorInRtl` and is drawn as in a mirror (layout and style version 6). Left: mirroring the editor for right-to-left languages,
  which it does not offer until then: the docked panels, toolbars, inspector rows and status bar
  each name a side today.)
- **Interface text wrap.** A wrapped title overlapped the text under it on a small sign; check the
  layout of wrapped text inside fixed-size boxes.
  (Done: down a column text keeps the height of its lines, and what a fixed-size box cannot hold
  is cut off at its edge instead of drawn over the text under it; across a row, text that wraps
  makes its row as tall as its lines.)

- **A new project's objects get their own IDs.** The starter scene is written from a template with
  fixed IDs (`crates/engine/src/project_cmds.rs`) that differ only in their last characters, so the
  Inspector's short ID is the same for every object, and every new project shares the same IDs.
  Each object gets a fresh ID when the project is made. The command batches and tests that name
  these IDs (`tests/commands/`) find the objects by name or by an earlier step's result instead.
  (Done: a new project's scenes, its sample's too, get random IDs as they are written;
  `scene.object.find` gives the objects of a name, and the command batches find the starter
  objects with it.)

- **Cameras show what they see in the Scene view.** Today a camera is an icon with, when selected, a
  line toward where it looks. Instead, thin lines draw its view: for a perspective camera the
  four edges from its near plane out to its far plane (cut at a distance that keeps a far plane of
  thousands of units from filling the view) with both planes' outlines, for an orthographic camera
  the box it sees, and for a 2D camera the rectangle the game shows, at the size its pixels per unit
  give. The shape follows the Game view's proportions. Unselected cameras draw it faintly, the
  selected one in the accent colour; both from theme tokens, and hidden with the other helpers.
  (Done: each camera's near and far outlines and the edges between them, a box for an
  orthographic camera, which a 2D view sees as the rectangle the game shows; shaped by the Game
  view's last picture (its pixels too, for pixel art), and reaching at most 10 units, so a far
  plane thousands of units away does not fill the view. They replace the line toward where the
  camera looks.)

- **Add Component finds by typing.** Today it is a menu of folders to open one by one. A search field
  heads it, focused as it opens, so typing starts there at once (as does typing anywhere in the open
  menu); the list below narrows to components and scripts whose name or folder holds the words,
  shown with their folder, the best matches first. Arrows move through the results, Enter adds the
  chosen one and Escape clears the field, then closes. With the field empty the folders are as
  today; recently added components come first. Screen readers hear how many results there are.
  (Done: the field is read as Search components; results are read with their folder ("Point
  Light, in Light"); arrows move focus into the results; the last five components added come
  first under Recently added while the field is empty.)

### M12 supplement

- **Colliders in Add Component.** Collider and Collider 2D (and the bodies that go with them) are
  offered in Add Component under Physics 3D and Physics 2D, in 2D and 3D projects alike, as long as
  their module is on. (Done: they were already listed whenever their module is on; what kept 3D
  Physics out of a 2D project was that a module could not be turned on later, fixed below.)
- **Modules added later.** Project Settings > Modules turns on a module the project did not start
  with, at any time, not only in the New Project wizard: what it needs comes with it, its
  components, nodes and commands appear at once, and turning it off again keeps what scenes wrote.
  Through `project.modules.set` for agents too. (Done: `project.modules.set` adds the modules a
  module needs and lists them as `added`; the Modules page no longer greys out a module whose needs
  are off and says what turning it on brings.)
- **A window for modules.** Modules get a window of their own instead of a Project Settings page:
  grouped by area, each a card with a switch, its description and what it adds, details beside
  them, a search and a count of those on; turning off one others need asks first. (Done: Window >
  Modules…, see `docs/modules.md`; Project Settings > Modules now opens it.)
- **A Rect tool: move and size together.** Like Edit Collider, a tool that shows the selected
  object's bounds with grips on its edges and corners: dragging an edge or corner sizes the object
  from the opposite side (Shift keeps proportions, Alt sizes from the centre), dragging inside
  moves it. In 2D on the XY plane; in 3D on the face toward the view. One undo step per drag.
  (Done as the Bounds Tool, since "Rect tool" is another engine's name for its own: the grips sit on
  the box around the object's drawn shapes, and a drag sets its Transform. Since: proportions follow Scale's
  link in the Inspector, and Shift moves edges and the object in whole snap steps, Ctrl and Shift in
  tenths of them; the Scene view's Snap menu sets the steps for the handles too.)
- **Scene view keys.** W Move, E Rotate, R Scale, T the Rect tool above; the other tools' keys move
  so none clash, and the palette's tooltips and the key list say the new ones. (Done: Erase Tiles
  moved from E to X; the rest kept C, B and I.)
- **Flying the Scene view camera.** While the right mouse button is held, the mouse turns the view
  where it stands (first person, not around a target), W, A, S and D move it forward, left, back and
  right, Q and E move it down and up, Shift moves faster and the wheel changes the speed. Releasing
  the button gives the keys back to the tools. Orbiting around the target stays on Alt + left drag
  (and the middle button pans). (Done: the left button still orbits without Alt too, and in 2D the
  held right button pans and W, A, S and D move across the plane; the hint above the view says
  the flying keys while the button is held.)
- **Scale with proportions kept.** A link toggle beside Transform's Scale in the Inspector: on,
  changing one axis changes the others by the same factor; off, each axis is its own. The choice is
  remembered per editor, read by screen readers as a toggle with its state, and works by keyboard.
  (Done: Keep Proportions, two chain links in the label column after "Scale".)

- **Folding components by double-click.** Double-clicking a component's header in the Inspector
  folds or unfolds it, as its arrow does; Enter on the focused header does the same, and the
  header tells screen readers whether it is open. (Done: the space beside the title folds on a
  double click too.)
- **Player Control that steers as expected.** Left and right walk sideways, not in a circle around
  a following camera: the follow camera keeps its own heading, turned with look actions (mouse or
  right stick), and directions come from that heading. An object with Player Control but no
  Character says so in the console and the Inspector instead of standing still silently; the same
  when the active Input Map lacks the movement actions. 2D projects get it too: walking on X,
  jumping on Y, with a 2D Character. Turning to face the walk is smoothed.
  (Done: new Input Maps have LookLeft and LookRight, bound to the mouse's sideways movement over
  the game view and to the right stick; there is no pointer lock yet, so the mouse turns the view
  only while it moves over the game view. The camera starts with the heading it has toward the
  player, and with a Character 2D it slides along X and Y at its own depth. The Inspector reads the
  Input Map from the project's files, so it checks the map the object starts with.)

### M12 supplement 2

- **Shift + click adds to the selection in the Scene view.** Today only Ctrl + click does (and it
  also takes a selected object out); Shift + click on an object adds it, as the hierarchy's Shift
  does, keeping the primary selection, and on an object already selected leaves the selection as it
  is. A click without keys still selects only what it hits, and Shift + drag still pans.
  (Done: Shift + click on nothing leaves the selection too.)
- **Selecting by a rectangle.** Ctrl + drag on the Scene view, starting off a handle, draws a
  rectangle and selects every object whose drawn shape (or camera and light icon) falls inside it
  when the button is released, the nearest becoming the primary selection; with Shift too it adds
  to the selection instead of replacing it. Hidden objects and those of hidden helpers are left out,
  and children are selected with their own shapes, not through their parent. A rectangle drawn in a
  theme token colour while dragging; Escape cancels it. Screen readers hear how many objects were
  selected. Shift on a handle snaps the drag (Ctrl and Shift by a tenth of the step).
  (Done: a shape counts when its whole box on screen is inside the rectangle; the scene has no
  hidden objects or helper switches for icons yet, so everything drawn takes part. The hint above
  the view says how many were selected for a few seconds, as a live region. Since: a left drag without
  keys draws the rectangle and Shift adds; Alt and a left drag orbits, and Preferences > Scene View
  makes the right button fly, first person, or orbit the view as a turntable, Shift panning.)
- **Dragging several objects in the hierarchy.** Dragging a selected row moves every selected
  object with it (into an object, before or after one, or to the top), in the hierarchy's order and
  as one undo step; a row that is not selected moves alone. (Asked for during this supplement;
  done.)
- **Frame stats over the Game view.** A button on the Game view's toolbar shows or hides a small
  panel in a corner of the game's picture, remembered with the layout: frames per second and the
  frame's time in milliseconds, averaged over the last half second with the slowest frame beside it,
  so a hitch shows. Further rows come from what the profiler already measures, each switched on in
  the button's menu: draw calls, triangles, the GPU's time where the device measures it, scripts,
  physics and sound time, and memory held by meshes and images. The numbers are gathered while the
  panel shows, also when the Profiler does not record, and cost nothing while it is hidden. The
  editor draws it over the picture, so it never shows in `scene.render` output or the exported game.
  Text and backing from theme tokens, readable over any picture; screen readers read the values when
  asked, not every frame. A command switches it and gives agents the same numbers. Later the player
  gets it too, behind a launch option.
  (Done as the Frame Readout, as "Stats" names another engine's Game view button: the Readout
  Rows menu beside it chooses the rows, `profile.readout` switches it, and screen readers read it as
  one group with every value. The numbers refresh every half second; while the game does not play,
  the view draws only that often, so the frame rate then says how often it drew. The player shows
  it with every row when started with `--frame-readout`, and the web player when its page's
  address ends in `?frame-readout`.)

## M13 Working with Blender

Blender is the art tool Bayleaf projects are made with, for 3D models and for 2D art alike. glTF 2.0
is the bridge: Blender's own glTF exporter writes it, and Bayleaf never reads `.blend` files (an
undocumented format, and its reference reader is GPL source we must not read). What works today: a
`.glb` (or `.gltf` with its files beside it) gives its meshes with normals and the first texture
coordinates, its materials' base colour, metallic and roughness with their images and a normal map,
skinned meshes and every action as a clip, Z up turned to Y up and a scale as import settings, and
the model loads again when the file is exported over. What is missing:

- **A guide and checked export settings.** `docs/blender.md`: which exporter options to use for a
  model, a character with actions, a level and 2D art, and what each Blender feature becomes. Test
  files exported from Blender (our own work, recorded in `ATTRIBUTION.md`) join `tests/files/`, so
  a change in reading them shows.
  (The guide is written, [Bringing art from Blender](blender.md): the exporter settings for every
  export, a model, a character with actions, a level with its custom properties, and 2D art with
  pixels per unit from the camera. The test files are put off by the operator on 2026-12-08: they
  need Blender to export and check them, and Blender is not installed for this work.)
- **A file's objects stay objects.** Today every node of a file is merged into one mesh. Placing a
  model can instead make one object per node, with its name, its place in the hierarchy and its
  transform, linked to the file like a prefab: exporting again updates them and keeps what was
  changed in the editor (components added, values set). A level made in Blender comes in as a
  level, not as one lump.
  (Done: Place as Objects, a model import setting and `scene.file.place`'s `asObjects`; each
  object's Mesh draws its own node. Changes are kept by node name, so a node renamed in Blender
  loses them. The Prefab card offers Update from File instead of Open and Apply, and the editor
  updates the objects within a second of the file being exported again. A model with animations or
  skins is still placed as one object.)
- **Custom properties become components.** Blender's custom properties, exported as glTF extras,
  set up the objects they are on, by a small documented convention: a collider (box, sphere,
  capsule, convex or exact mesh), a rigid body, a trigger, a prefab to place there, a tag, script
  property values. Objects named with a suffix for colliders only (drawn nowhere) and for levels of
  detail (M14) work the same way.
  (Done for a model placed as objects: `collider`, `trigger`, `friction`, `restitution`, `body`,
  `mass`, `tags`, `prefab` and `script` with its property values, and the `_collider` name ending;
  the table is in `docs/automation.md`. The levels of detail come with M14.)
- **The rest of a glTF material.** Emission (with its strength), the alpha mode (opaque, cut out at a
  threshold, or blended) and double sides, the occlusion image, vertex colours, a second set of
  texture coordinates, moved and scaled textures, and unlit materials. A command turns a model's
  material into a `.bmaterial` graph to edit further.
  (Done: all of these are read and drawn; one-sided materials hide their back faces and mirrored
  nodes keep their fronts. A material moves its texture coordinates once, by its first moved
  image, and names any other image moved differently. `scene.mesh.materialGraph`, the Mesh card's
  Material Graph from Model, writes the graph and the images; it names what a graph cannot do yet:
  normal maps, occlusion, cutting out by alpha, hidden back faces, unlit, the second texture
  coordinates. Left: shadows of a material cut out by alpha are still whole.)
- **Lights and cameras from the file.** Point, spot and sun lights (with Blender's watts turned into
  the engine's units, documented) and cameras, when a model is placed as objects.
  (Done: from glTF's candela and lux, divided by 683 lumens per watt, `docs/automation.md`. How the
  values Blender's exporter writes compare with Blender's own look is checked with the guide's
  export files.)
- **Shape keys.** glTF morph targets (faces, correctives), weighted by animations and by scripts.
  (Done: targets merged by name across meshes, the file's weights, animation weight keys through
  every kind of mixing, the Mesh's own weights with Inspector rows, and `morph_set`/`morph_clear`
  with the Set Morph Weight node; `docs/automation.md`. Mixed on the CPU, per object.)
- **Files that say why they do not load.** `.gltf` files with their buffers inside as text are read;
  meshes compressed with Draco or meshopt, which no library on the licence list decodes, are refused
  with a message naming the exporter option to turn off.
  (Done: images inside the file as text are read too, within the same size limit as files.)
- **2D art rendered in Blender.** Blender renders animation frames as numbered images
  (`walk_0001.png`…). Importing such a sequence, or a folder of them, makes one sprite sheet: the
  frames trimmed of empty borders and packed into one image, a tile set, and a Sprite Animation clip
  per sequence named after it at its frame rate; rendering again updates the sheet. A pivot per
  sheet (a character's feet) keeps trimmed frames in place.
  (Done: `asset.sequence.import`, and Make Sprite Sheet on a numbered image in the Inspector, for its
  sequence or its whole folder; a sheet made from frames remembers them and Update from Frames packs
  them again, keeping its rate, pivot and the events marked on clips. The clips live in the tile set:
  a Sprite Animation without clips of its own plays them, and Edit Here copies them in to change.
  Placing the sheet makes a sprite that plays it; `docs/automation.md`.)
- **Normal maps for sprites.** Blender renders a normal pass beside the colours; a sprite with a
  normal image is lit by Light 2D by its shape, and the sequence import pairs `_normal` images with
  their frames.
  (Done: the Sprite's Normal Map, a tile set's normal map for sheets and tile maps, paired by name
  when the tile set is made, and `tileset.normal.set`; `docs/automation.md`.)
- **Pixels per unit from the camera.** The guide shows how an orthographic camera's scale and the
  render size give a sprite's pixels per unit, and the sequence import can take it as a setting.
  (Done in the import: `pixelsPerUnit`, or `viewWidth`, the scene units the camera saw across; the
  sheet keeps it and a placed sprite takes its size from it. The guide's 2D part works it out from
  the camera's Orthographic Scale and the render's width, [blender](blender.md).)
- **Open question: a Blender add-on.** One-click export into a project's folder would be a Python
  add-on against Blender's API, which makes the add-on GPL. Whether to write one, and where it
  would live, is the operator's decision (and a craft-contrib question); until then glTF and the
  conventions above are the whole bridge.

## M14 Rendering at scale

What a larger 3D scene needs to stay fast and look finished.

- **Culling.** Objects outside the camera's view (and a light's, for shadows) are not drawn; later,
  objects hidden behind others.
  (Done for the view and for lights: a shape is drawn when any of its box is inside the camera's
  view, and into each shadow map face that sees it; shapes out of view still cast shadows into it.
  Hiding what is behind other shapes is done too, on the CPU so the web player has it: each frame
  the largest solid, closed and convex shapes in view (up to 32: boxes, walls, rocks) cover a 128
  by 72 picture, a cell only where one covers all of it, at the farthest depth its surface has over
  the cell, and a shape whose box is behind that in every cell it covers is left out of the
  camera's view (it still casts shadows). Project Settings > Graphics > Hide Covered Shapes turns
  it off, and the profiler counts the hidden shapes (`hidden`).)
- **Many copies drawn at once.** Objects that share a mesh and material draw as one instanced call;
  static objects can be merged.
  (Instancing is done, in the 3D and 2D paths alike, and a test now keeps it. Merging is done
  too: a Mesh's Still joins the still shapes that look the same within a 32-unit cell into one
  mesh in world space, drawn in one call and made again only when one of them moves, not when the
  camera does. Shapes with the same material graph merge too, and see-through ones, joined
  farthest from the camera first and made again when the camera's move changes that order.)
- **Level of detail.** A model gives simpler meshes for distance (from Blender, objects named for
  their level, M13), switched (or faded) by screen size.
  (Done as a switch: nodes named `_LOD0`, `_LOD1`… give a model its levels, whole or placed as
  objects, and the import settings' Simpler Below sets the screen size where the next one starts.
  Fading is done too: over the last fifth of a level's screen sizes the fuller level still draws,
  the two dithered so each keeps the pixels the other leaves out. Animated and skinned models keep
  their levels, each with the whole skeleton, so one pose moves any of them. Spline pieces,
  scattered things and terrain chunks still switch without fading.)
- **More lights.** Beyond 8 lights a frame: lights sorted into screen tiles or clusters, so a scene
  can have hundreds of small lights.
  (Done with clusters: the first 8 lights (suns first, then the nearest) light every point and may
  cast shadows; up to 1016 more point and spot lights are sorted on the CPU into 16 by 9 tiles and
  24 depth slices, handed to the shaders in two textures (so the web player reads them too), and
  each pixel works out only those that reach its cluster, at most 31 of them. The table lists each
  cluster's lights one after another, so a frame uploads only the rows they fill, and nothing while
  the lights and the camera stay put. The extra lights cast no shadows.)
- **Light from the surroundings.** A sky from an HDR image or a cube of images that lights and
  reflects; reflection volumes placed in the scene for reflections of other shapes (M2 left both
  open); screen-space reflections as a post-processing effect.
  (A panorama sky is done: a lighting asset's Sky Image (OpenEXR, keeping light brighter than 1,
  or PNG or JPEG), turned and made stronger or weaker, is drawn as the sky, lights shapes from all
  around (nine spherical harmonics) and is what they reflect, rougher surfaces its more blurred
  copies. Still to come: Radiance `.hdr` files (they need a decoder in craft-libs), a cube of six
  images.)
  (Reflection volumes and screen reflections are done: a Reflection Volume draws the scene from its
  middle into six pictures, kept as one octahedral map a volume with blurred copies for rougher
  surfaces, which shapes inside its box reflect corrected for the box; up to 8 a frame, the smaller
  in front, fading out over their Blend Distance, drawn again on edits and Capture Now, or every
  frame. Screen Reflections, a post-processing effect, follow each smooth pixel's reflected ray
  across the picture's depth and show what it meets there, falling back to the volume's or the sky's
  reflection; they draw the solid shapes once more a frame and work on the web too.)
  (Better reflections are done: Screen Reflections follow each ray through a pyramid of the
  picture's nearest depths a pixel at a time near surfaces, so mirrors show sharp contact
  reflections without stripes, and rough surfaces spread several rays and read blurred copies of the
  picture, settled in one frame. A Flat Mirror draws the scene again from the camera mirrored in a
  flat mesh's plane, cut off at it, for mirrors, still water and polished floors; up to 2 a frame,
  no mirrors in mirrors.)
- **Baked light.** Indirect light computed in the editor and stored (light maps or light volumes),
  for scenes whose light does not move.
  (Done with volumes: a Baked Light Area's box holds a grid of points, each with the light arriving
  from all around as four spherical harmonics a colour, worked out on the CPU by rays from every
  point (the sky past what hides it, the lights past shadows, and light bounced off shapes, up to
  four bounces) and kept in a `.bbake` file; Object > Bake Light or the area's card bakes it.
  Shapes inside it take that light in place of the sky's even light, and rough ones reflect it.
  In the editor the bake runs on a thread of its own, with its progress in the status bar and
  Cancel Bake, which keeps the light the unfinished areas had; light bounced off an image takes
  its colour where the ray met it, not the image's average. Up to four areas light a frame, those
  nearest the camera, each fading out half a cell past its sides and blended with the others where
  they meet. An area's Light Map Detail also bakes a light map: the still shapes inside it are cut
  into flat pieces where their faces turn (a second set of texture coordinates made for them;
  shapes whose images read their own second set are left out), packed into one map of at most 1024 texels a side, and lit a
  texel at a time on the same background thread; they draw with it in place of the points' light,
  so the sky's shadows on large floors and walls are as sharp as its texels.)
- **Decals.** Images projected onto surfaces (marks, dirt, signs).
  (Done: a Decal's box cuts the triangles of the still shapes inside it on the CPU and draws them
  again a hair above, with its image cast along the box's axis, so it is lit like the surface and
  works in the web player too; the cut is kept until the decal or a shape under it moves. Still to
  come: decals with their own normal maps and roughness images, on skinned models, and an order
  for decals that overlap.)
- **Particles on the GPU** for effects with many thousands of particles; the CPU path stays for the
  web and for tests.
  (Done: a Particle Emitter's On GPU keeps up to a million particles. The CPU only starts them, into
  a ring of slots the renderer writes to the GPU a few new ones at a time; the vertex shader works
  out where each is, its size, colour and flipbook frame from its start and age alone, as motion
  under gravity and drag has a closed form, so no compute shaders are needed (WebGL has none; not
  yet tried in a browser). Blended particles of an emitter with room for up to 4096 are sorted back
  to front on the CPU each frame; larger ones are drawn in the order they started, and the
  profiler counts them (`unsorted`). Still to come: collisions with the depth buffer (without
  compute shaders a GPU particle keeps nothing from frame to frame, so it could only be stopped
  where this frame's depth lies, never bounce, and would jump as the camera moves: left until
  there is a compute path), and shapes and material graphs as GPU particles (they need a lit,
  instanced shape path and material graphs compiled for the particle shader; such emitters stay on
  the CPU meanwhile).)
- **Image streaming.** Large images load their smaller mip levels first and the rest as the camera
  nears.
  (Done on the GPU's side: an image more than 1024 pixels on its longer side keeps on the GPU only
  the sizes the frame sees it at, worked out from how large its objects show on screen (a level
  finer, for slanted and repeated surfaces). It starts no larger than 256 pixels unless something
  already needs more, gains a finer size a frame as the camera nears (up to 32 MB written a
  frame), and lets sizes go 120 frames after nothing needs them; the profiler's `imageBytes` shows
  it. A single picture, as `scene.render` draws, starts with the sizes it needs. Still to come: the
  file itself is still read and decoded whole, and its sizes kept on the CPU; reading only the
  small sizes from a prepared file first, off the main thread, would make loading faster too. Not
  yet done because the asset cache, the GPU's sizes and the web player's loading all take an image
  as whole: an image holding only some of its sizes, filled in later, is a change of its own.)

## M15 Building worlds

- **Terrain** (a module): a height map sculpted in the Scene view (raise, lower, smooth, flatten),
  painted with material layers, with collision for physics, split into chunks for culling and
  streaming.
  (Done: the Terrain module (`terrain`, the engine's `terrain` cargo feature and crate
  `bayleaf-terrain`; the apps and the player's 3D set turn it on). A Terrain component (size,
  height, chunk cells, up to four material layers, collision) keeps its height map in a `.bterrain`
  file of its own beside the scene: resolution samples a side (2 to 4097, 129 unless chosen when
  `terrain.create` makes it), a height 0 to 1 and four layer weights per sample. The ground lies on
  the object's XZ plane, centred on it, from 0 up to `height`. It is drawn in chunks, each culled
  against the view and made simpler with distance (three coarser levels, picked by the same
  on-screen size test models use); a brush stroke rebuilds only the chunks it touched. Layers blend
  in the shader by weights carried in the vertices, each an image tiled in world units, tinted.
  With 3D physics, a Terrain that collides is a fixed height field, built again from the map when
  physics starts (also for `physics.raycast` in edit mode). `terrain.sculpt` (raise, lower, smooth,
  flatten) and `terrain.paint` take stroke points in world space; raise and lower go by world units,
  the others by a 0 to 1 strength. A command is one undo step (the map's bytes before it), and the
  Scene view's Sculpt Terrain and Paint Terrain tools send a drag as one merged step; the maps are
  written when the scene is saved. The Terrain card makes the map, picks the brush's way, layer,
  radius, strength and falloff, and dabs at the middle by keyboard. `terrain.get` and
  `terrain.sample` read it back. Decisions: four layers at most, so weights fit in a vertex colour;
  terrain edits are refused in play, like other edits; the map is not part of the `.bscene`, so a
  scene stays small and diffable. The Inspector picks the map among the project's height maps
  (`.bterrain`, a Project panel kind of its own; done in 8d78377, noted here later). `terrain.import` sets the heights from a PNG (8 or
  16 bits a sample, its brightness the height, stretched to the map's samples, one undo step; the
  Terrain card's Height Picture and Import Heights). Holes: Sculpt Terrain's Cut Hole way
  (`cutHole`, the right button `fillHole`) cuts the ground away; a cell with a hole at a corner is
  not drawn (simpler copies leave out their larger cells round it, and the skirt beside it), the
  height field collider leaves its cells out, rays and scattering pass it by; the map file is
  version 2, keeping a byte a sample for holes, and version 1 files still read. Each layer may have
  a normal map (`normal`, scene format 58): the layers' maps are put together into one picture of
  four quarters for the splat shader's fifth image, each repeated as its layer's image is. The
  brush's outline in the 2D view, which sees the ground from its side: the ground's line across the
  brush's width, with its ends marked, instead of a ring seen edge on. A ground larger than one map:
  `terrain.split` cuts a Terrain into tiles (2 to 16 a side), each a Terrain with a `.bterrain` of
  its own placed where its part of the ground was, neighbours sharing their edge samples. A brush on
  one tile also works on the tiles beside it that it reaches, as one undo step, and then makes the
  edges they share agree, so smoothing across a seam opens no gap. `stream.split` at the tiles' size
  puts each in a Streamed Area of its own; a tile that streams in during play (or comes with an
  added scene) becomes ground for physics like one there from the start. Not done: terrain on the
  GPU's own tessellation, as wgpu follows WebGPU, which has no tessellation stages; the ground's
  levels of detail stay the chunks the terrain module makes simpler with distance. Scattered things
  that collide on a tile streamed in during play get their cylinders as the tile comes, within the
  scene's limit of 50,000. Still to come: a Scene view action for splitting.)
- **Scattering** (part of terrain, usable without it): trees, grass and rocks painted onto surfaces,
  drawn instanced, with distance fading.
  (Done: a Scatter component with up to 16 layers, each a model (a basic shape is one of the
  project's shape files, standing on the ground rather than half in it), tint, density (per 100
  square units), size range, fade start and end, steepest slope, leaning with the ground and the
  Terrain layer it grows on. On an object with a Terrain they spread over its ground; without one,
  over `area` on its XZ plane. Density placement is a seeded jittered grid, worked out per cell
  near the camera and cached; painted ones are kept in the component (`painted`, at most 200 000).
  They are drawn through the renderer's instancing, culled past their fade end and outside the view,
  and fade out by a dithered discard in the mesh shader. `scatter.paint` places (or with `erase`
  takes away) a layer's things round stroke points, dropped onto the Terrain; the Scene view's Paint
  Scatter tool does the same by dragging, one undo step a stroke. `scatter.get` lists where they
  stand. Later (scene format 58): `scatter.paint`'s `onto: "surfaces"` and the card's Onto Any
  Surface drop each thing onto whatever is under the brush, a Terrain or any object's Mesh (by its
  model's triangles, read once while the file stays the same). A layer's `wind` sways its things in
  the mesh shader (and their shadows), more the higher a point stands, each at its own pace, and
  not at all at time 0, so a single picture stays still. Past a layer's `cardDistance` each is drawn
  as an upright card turned to the camera, as wide and tall as its model's box, showing
  `cardImage` (its see-through parts left out) or the layer's colour. A layer's `collisionRadius`
  gives each thing an upright cylinder in 3D physics, as tall as its model, built when physics
  starts like the Terrain's height field (at most 50 000 in a scene, painted ones first). Without
  a `cardImage` the card shows pictures taken round the model itself, eight views drawn once a
  model (and again when its file changes) and kept, the one nearest the way the camera looks
  shown. Things painted onto a surface keep the way it faced under them (`paintedUp`, scene
  format 62), and a layer that follows the slope leans them with it.)
- **Splines** (planned in `docs/modules.md`): curves edited in the Scene view; objects follow or
  spread along them; meshes bent along them (roads, fences, rails).
  (Done: the `splines` module (`crates/spline`, the engine's `splines` feature, on in the apps and
  in both player sets). A curve is a list of points, each with an in and an out handle, joined by
  cubic Bezier segments, open or closed; it is measured by an arc-length table refined by Newton
  steps, so a distance along it is a distance of curve, and it gives the point, the direction, an
  up square to it (as near world +Y as allowed, so roads do not roll) and the nearest place to any
  point. The Spline component (scene format 55) keeps points and handles in the object's own
  space. `spline.get`, `spline.point.add` (halfway along a segment keeping its shape, or past the
  end), `spline.point.remove`, `spline.point.move`, `spline.handle.set` (the other handle turns
  opposite unless free), `spline.closed`, `spline.sample` (by distance or fraction) and
  `spline.nearest` (world space); each edit one undo step. The Scene view's Edit Spline tool (key
  N) drags points and handle ends (one undo step a drag; Alt moves a handle alone), chooses a point
  by a click or [ and ], adds one after it by Ctrl+click or Insert and removes it by Alt+click or
  Backspace, reading out what it did; the Inspector's Spline card chooses a point, adds and removes
  points and edits them as numbers; the selected spline is drawn in the 3D and 2D views. Follow Spline moves its
  object along a spline (its parent's, or one named) at a speed, looping, once or back and forth,
  facing along it or only turning about Y, in play mode. Spread Along Spline draws copies of a
  model (`shapes/Cube.glb` unless set) or a prefab's meshes along a spline at a spacing, aligned or
  not, drawn as instances like Scatter (they follow every edit at once and add no objects, but do
  not collide or run scripts). Scripts read splines: the Point on Spline and Spline Length nodes,
  `Object::spline_at` and `spline_length` in Rust, `spline_sample` in the ABI.
  Further (scene format 60): each point has a handle mode, Corner (its handles a third of the way
  to its neighbours, following them, so the segments run straight into a sharp corner), Smooth
  (the handles on one line, opposite) or Free, drawn in the Scene view as a diamond, a circle or a
  square, chosen on the Spline card or by `spline.point.set`; a handle moved on a corner point
  frees it. Each point has a roll (degrees, eased by distance to the next point) that turns the
  up about the curve, which sampling, Follow Spline, scripts and bent models take. Snap to Ground
  (`spline.snap`, a card button) drops points straight down onto the colliders and Terrains below
  them with physics rays, passing through the spline's own object, in one undo step, and says
  which points found nothing. Bend Along Spline (`bendAlongSpline`) lays a model along a spline,
  repeated at its own length or stretched once, its vertices bent along the curve's frame with
  its roll and scaled across, drawn through the renderer and remade only when the spline, the
  model or the component changes; past 250,000 vertices it lays fewer copies and the Inspector,
  `spline.bend.get` and the console say so. With Collides on, physics meets it as a fixed
  triangle surface built when physics starts. `spline.spread.makeObjects` (Turn Copies into
  Objects on the card) turns a Spread Along Spline into child objects where its copies were, each
  a Mesh with a Collider (box, triangles or convex) or a linked copy of its prefab, in one undo
  step, at most 2000.
  Navigation bakes a bent model that collides as physics meets it (see Navigation).
  A bent model is drawn in pieces of at least 32 units along its spline (at most 256), each with its
  own bounds, so a view takes only the pieces it sees of a long road (`spline.bend.get` says how many).)
- **Navigation** (a module): walkable areas baked from the scene's colliders, paths found on them,
  agents that follow paths and avoid each other, links for jumps and doors; 2D as well as 3D.
  (Done: the `navigation` module (`crates/navigation`, the engine's `navigation` feature, on in the
  apps). A Navigation Area (a box with Agent Radius, Agent Height, Max Slope, Step Height and Cell
  Size) bakes with `navigation.bake` or its card's Bake Navigation into `<scene> navigation.bnav`;
  play bakes in memory when nothing is baked. The approach, from the public literature on
  heightfield navigation: the still colliders' triangles are cut into the columns of a grid as solid
  spans; a span's top is walkable where its slope is under Max Slope and the agent's height fits
  above it; neighbouring floors join when the step between them is under Step Height; a distance
  field wears the ground back from its edges by the agent's radius. 2D (Flat) areas use one floor per
  cell of the XY plane, blocked under 2D colliders. Paths are A* over the cells (straight and diagonal
  steps), pulled tight by walking straight lines across the grid. Navigation Agents steer to the next
  corner, slow to arrive and avoid each other by looking 1.5 s ahead for the closest approach (with a
  keep-right rule when head-on). Navigation Links join two points for a jump (crossed in an arc) or a
  door (walked through, closed when not Open), one way or both. Scripts: `nav_move_to`, `nav_stop`,
  `nav_status`, `nav_path` and the nodes Find Path, Move To, Stop Moving and Arrived; the commands
  `navigation.path`, `navigation.overlay` (what the Scene view's overlay draws, the cells obstacles
  cut included) and `navigation.agent.moveTo`/`stop`/`get`. A behaviour tree's Move To follows a
  path on the baked ground (`navigation::route`): an object with a Navigation Agent is taken by its
  agent at Move To's speed, any other walks the path's corners itself (a Character by physics, without
  crossing links); it finds a new way when its target moves a quarter of the distance left, and goes
  straight without navigation ground or a way. The Scene view's Navigation switch draws the baked
  ground, the cells Navigation Obstacles cut where they are now, and the agents' ways ahead. An agent whose way crosses a link that shuts (a door closed, a
  link turned off or moved) finds a new way from where it is, or stops with no path when none is
  left. Flat areas take Tile Maps' solid tiles on their layers that collide, as 2D Physics shapes
  them (boxes on square grids, diamonds and hexagons on the others). An area's box turns with its
  object about the up axis (Y on the ground, Z flat; a tilt is left out, so the ground stays level),
  and its cells run along the turned box (`.bnav` version 2 keeps the turn; version 1 files read as
  not turned). A Navigation Obstacle (scene format 59: Shape Box or Round, Size, Cut Paths) need not
  stand still: agents step aside as it comes, and while it cuts paths the cells under it, grown by
  the agents' radius, are left out of the paths found and walked wherever it is now, without baking
  again; an agent whose way ahead it closes finds a new one (at most four times a second). Baking
  leaves its object's colliders out. An agent on a Character, a Character 2D or a dynamic body is
  moved by physics: the agent gives the velocity it wants, the Character walks at it (a body takes
  it across the ground, keeping its own speed up and down), the agent goes on each step from where
  physics left the object, and it is carried across links. Paths go from one area onto another
  where their edges meet (side by side or overlapping): a cell at the edge of its ground that faces
  its box's side within the agent's radius is joined to the nearest cell of another area just past
  that side, at a height the agent can step to, and agents walk across the strip between the two
  grounds; links may join areas too. A flat area can be seen from the side (Side View, Jump Height,
  Jump Distance, scene format 59), as in a platformer: its cells run along X with floors stacked at
  heights where 2D colliders have room for the agent above, and baking joins ledges by jumps (up as
  high as Jump Height, across as far as Jump Distance, down from any height) where the agent's body
  clears what is solid on the way, and up through and down through one-way colliders that face up,
  which it stands on (`.bnav` version 3 keeps the side view and the jumps; older files still read).
  Agents arc across those jumps. Baking also takes the surfaces physics builds for the other
  modules, gathered as physics gathers them: a Terrain's ground that collides (only its cells
  under the area, its holes left out), the surface of a Bend Along Spline that collides (in place
  of its object's Collider) and the upright cylinders of scattered things that collide, which
  paths go round. An agent on a Character 2D (that gravity pulls) makes its jumps by physics:
  at a jump link or a ledge jump it is not carried but its character leaps, at the speed up and
  across that brings it down on the far end (the project's gravity times its own scale), and it
  goes on once the character has left the ground and landed there; one that comes down elsewhere,
  or not in time, finds a new way from where it is. Baked jumps keep the running speed they need
  (`.bnav` version 4; older files' jumps need none): the time in the air of a leap as high as Jump
  Height, falling by the project's gravity, against the distance across; an agent slower than
  that does not take the jump, and finds another way or none.)
- **More collider shapes.** Convex hulls and exact meshes of models for 3D physics (also set up
  from Blender, M13), height fields for terrain; one-way platforms for 2D.
  (Done: convex hulls and exact meshes (scene format 38), height fields for terrain (the Terrain
  above), and one-way 2D colliders (scene format 57): a Collider 2D's One Way makes it solid from one
  side only, the side One Way Angle turns its up to (degrees counter-clockwise; 0 is its top, and a
  mirrored object mirrors it). Bodies coming from the other side pass through and land on the solid
  side, and one halfway through goes on through, by a contact hook in the 2D world; a Character 2D
  passes a one-way collider while it moves out through the solid side or stands inside it, and
  stands on it otherwise. Rays and shape casts still meet them from every side. One-way tiles too
  (tile set format 5): a solid tile of a tile set may be One Way, with an Angle as a collider's
  (`tileset.oneWay.set`, the tile set's Inspector); a Tile Map's one-way cells are their own runs
  or outlines, held by the same contact rule, and side-view navigation stands on those facing up.
  A Character 2D drops down through the one-way colliders and tiles it stands on when a script asks
  (`character_drop_through`, the Rust SDK's `Object::drop_through`, the Drop Through node), for a
  short time it gives (at most 5 seconds; once inside one it goes on through).)
- **2D tile maps, further.** Tiles that pick their look from their neighbours (rules for edges and
  corners), several layers in one map, isometric and hexagonal grids, animated tiles.
  (Done: a Tile Map holds Tile Layers (scene format 56): each with a name, Visible, a Tint whose
  alpha fades it, and Collides; the first layer draws first and older maps' `cells` open as one
  layer, "Layer 1". Its Grid is Square, Isometric (diamonds, `cellSize` the diamond's width and
  height), Hex Pointy Top or Hex Flat Top (alternate rows or columns shifted by half a cell); each
  grid turns cells into places and back (`bayleaf_scene::tile_grid`), so the Scene view paints and
  picks the cell under the pointer, rows farther up draw first where tiles overlap (a sprite's
  `tileOrder`, after its layer and order), and tiles taller than an isometric or hexagonal cell stand
  on the cell's lowest point. Solid tiles collide as runs of boxes on square grids and as one
  diamond or hexagon per cell on the others, for 2D Physics and script raycasts alike, on layers
  that collide only. A tile set (format 4) holds Joined Groups: Sides (16 tiles, one for each set of
  the four sides that meet a cell of the group) or Sides and Corners (47 tiles, where a corner
  counts only beside both its sides), laid out in order from a first tile, any pattern's tile
  replaceable; painting with a group (`tilemap.joined.paint`, the card's Paint with) picks each
  cell's tile from its eight neighbours and turns the neighbours of the group, erasing turns them
  back, one undo step a stroke; a pattern a group lacks takes the nearest it has. Animated tiles
  list frames (a tile and its seconds each), shown in turn by the play clock and in the editor's
  view. The commands `tilemap.layer.add`/`remove`/`move`/`set`, `tilemap.locate`,
  `tileset.group.set`/`remove` and `tileset.animation.set`. One-way tiles: see More collider
  shapes above. Further (tile set format 5): Hexagon groups (64 tiles, one for each set of the six
  sides that meet a cell) paint on both hexagonal grids, each other kind staying on square and
  isometric ones; a group's Variants show now and then in place of a pattern's tile, by weight, the
  same at a cell each time it is painted (picked by a hash of its place); and a group Joins others
  whose tiles count as its own around it (grass running on into water, the water keeping its edge).
  Staggered isometric maps (scene format 63): diamonds in rows half a cell apart, odd rows half a
  cell right, so a map fills a rectangle; painting, joined groups (the isometric neighbours),
  colliders, shadows and draw order work as on the isometric grid. A layer's own draw depth apart
  from the map's (scene format 73): its sprite layer and order (`depth`, set by `tilemap.layer.set`
  and the Tile Palette's Own Draw Depth, Draw Layer and Draw Order), so treetops draw over the
  characters while the ground stays under them.)
- **2D drawing, further.** Shadows from 2D shapes for Light 2D, sprites stretched by nine slices for
  frames and panels, images packed into sheets at export, 2D materials (material graphs on sprites).
  (Done: sprites cut in nine (scene format 57): a Sprite's Slices give the image's borders in pixels
  (left, right, top and bottom, of the part a sheet's frame shows), and how many of its pixels make a
  scene unit there; the corners keep that size however the sprite is sized or scaled, and the edges
  and middle stretch between them, or with Tile repeat at their own size. Borders wider than the
  sprite shrink alike. The 2D path cuts the image in the sprite shader, so a cut sprite is still one
  quad and draws in the same call as other sprites of its image. Game interfaces' images cut in
  nine too (interface format 3): the `slices` style property gives an image's borders in its own
  pixels (one, two or four, as `padding`), drawn that many interface pixels wide and scaled with
  the layout; borders wider than the box shrink alike, and a file using it is written as version
  3. With the Bounds tool in the 2D view, a cut Sprite's four borders show as dashed lines across
  it; dragging one moves that border in whole pixels, up to the opposite one, as one undo step
  (the Sprite card's Slices fields do it by keyboard).
  Shadows from 2D shapes: a Shadow Caster 2D (part of 2D Lights) makes its object's Collider 2D
  shape, else its Sprite's rectangle, stop the light of point and spot Lights 2D whose Shadows are
  Hard or Soft (scene format 57). The outlines' edges go to the sprite shader with the frame (at
  most 128, those nearest the camera; circles and capsule ends as many-sided outlines), and a pixel
  is in shadow where an edge facing away from the light stands between them, so a caster's own
  sprite stays lit and what lies behind it is dark. A soft shadow is the share of four points across
  a light a tenth of its radius wide that reach the pixel, so its edge blurs wider away from the
  caster. Further (scene format 63): a Shadow Caster 2D on a Tile Map casts from the outline of its
  solid tiles on the layers that collide (sides two solid cells share left out, straight runs
  joined, on every grid); a caster's Opacity (0 to 1) lets the rest of the light through, each
  edge between a pixel and the light taking its share; and a Light 2D's Size makes its soft shadows
  blur as from a disc that wide (eight points across it), rather than a tenth of its radius. Still
  to come: lights shaped other than a disc, and shadows coloured by what they pass through.
  Images packed into sheets at export: an exported game's sprites' images go side by side into a few
  larger images (`sheets/`, at most 2048 pixels a side, each image ringed by copies of its edge
  pixels), images with the same import settings together, and each sprite in the game's scenes and
  prefabs shows its sheet and the part of it that holds its image, by the Sprite's new Region (the
  part of its image a sprite shows, in pixels; scene format 57). A test exports a project and draws
  its scene before and after. Left as they are: sprites with a normal map or a Sprite Animation,
  images over 512 pixels a side, and an image alone in its group; the images themselves still go
  along. A script that shows another image on a sprite (`sprite_image`, `Object::set_sprite_image`,
  the Set Sprite Image node) sets its Region too: the export writes `sheets/index.json`, which
  names each packed image's sheet and place, and an image not in it is shown whole. Still to come: normal maps packed into matching sheets, Sprite Animations'
  and Tile Sets' images packed with the rest, and game interfaces' images.
  2D materials (scene format 60): a Sprite's Material names a `.bmaterial` whose graph works out the
  sprite's colour in the 2D path. The graph is compiled as for meshes and put into the sprite shader
  (`crates/render2d/src/shaders/sprite_material.wgsl`; what graphs compile against, the surface's
  fields and the pattern helpers, is shared with the mesh shader in
  `crates/render/src/shaders/material.wgsl`); Object Color reads the sprite's colour times its image
  (cut in nine, its region and a Sprite Animation's frame as usual), texture coordinates run across
  the sprite, and the result takes the light of 2D lights as a plain sprite does, with emission added; Custom Lighting Output
  shows its colour as it is. Sprites of one material, image and order next to each other draw in
  one instanced call. Main Light and Other Lights read 3D lights, which sprites do not take: a
  sprite whose material uses them draws without it, and the Inspector and `scene.render`'s
  warnings say so. A GPU test draws sprites through materials and counts the calls,
  and every node kind is drawn in the sprite shader. The Material Output's Normal (tangent space;
  a Normal Map node reads it from an image) bends meshes' normals and turns a sprite toward or away
  from 2D lights. Still to come: an
  outline round a sprite (a material's outline is not drawn in 2D), and materials on Tile Maps.)

## M16 Gameplay systems

- **Save games.** Slots that save and load the state of a scene's objects (their components and
  script properties, chosen per object), beside today's saved values.
  (Done: the Saved Object component (`savedObject`, scene format 64) marks an object to keep, with
  all or chosen components and script properties, whether copies of prefabs placed while playing
  are kept and placed again, and whether a removed object stays removed. Slots are
  `saves/slots/<name>.bsave` in the project (an exported game's own folder, as saved values are),
  a versioned JSON format of our own (`bayleaf.save` 1, `crates/scene/src/save_game.rs`) with the
  scene, the time, a label and an optional small picture; a slot from a newer engine is refused
  with a message that says so. Loading starts the slot's scene again (or keeps the playing one),
  matches objects by stable id, and restores components, script properties, transforms, body and
  character velocities and the game's and players' values; then scripts get `gameLoaded`.
  Scripts: `save_slot`, `load_slot`, `delete_slot`, `list_slots` (SDK `save_game`, `load_game`,
  `delete_save`, `save_slots`); visual scripts: Save Game, Load Game, Delete Save, Slots, On
  Loaded. Agents: `save.slot.list`, `save.slot.save`, `save.slot.load`, `save.slot.delete`. The
  editor: the Saved Object's card and the Game tab's Saves section. Not kept: list and map script
  properties, angular velocities, and objects of scenes added while playing (they get new ids
  each time, so a slot cannot find them). A browser game keeps its slots in the browser's storage
  with its saved values, and forgets a deleted one there too.)
- **Game fonts.** A project's own fonts for its interfaces and for words in the world. (Done:
  `.ttf` and `.otf` files are assets with an "Aa" page and an Inspector card; their import settings
  (version 4) choose the characters baked ahead, the atlas size and whether it holds a distance
  field or coverage; our own code bakes a single-channel atlas from the outlines, keeps it with its
  kerning in `.build/fonts` (a JSON file of our own, `bayleaf.fontAtlas` 1, and a PNG) and draws
  other characters into growing pages as text needs them; interface styles choose `fontFamily`,
  `fontWeight` and `italic` (format 5) and the Game view, preview and player draw and measure with
  them; the Text Label component (scene format 70) draws text in the world from the atlas with
  `shaders/text.wgsl`, outlined, aligned, wrapped and facing the camera if asked; an export takes
  each font and its atlas along and warns about fonts whose makers do not let games carry them;
  `asset.font.list`, `asset.font.rebuild`, `asset.font.covers` ([fonts](fonts.md)); Text Labels
  shape right-to-left and joined scripts (`harfrust`) and put them in display order (`unicode-bidi`),
  and headless renders draw labels naming no font in a built-in face (Inter from craft-fonts,
  embedded when built with `CRAFT_FONTS_DIR`; without it the picture says so).)
- **Game text in many languages.** Text tables for the game's own text, chosen by the player's
  language, read by interfaces and scripts; the editor edits and exports them. (Done: text tables
  (`.btext`, keys with a text per language code) and the project's languages and default language
  (project format 18); the game starts in the player's earlier choice, else the system's language
  or one of its family, else the default, and keeps a choice in `saves/language.json`; lookups fall
  back to the default language, then the key, and fill `{name}` placeholders; interface elements
  bound to `text:<key>` follow the language at once; the script imports `text_get`, `language_get`,
  `language_at`, `language_set` with the Rust SDK's `game_text`, `game_text_with`, `language`,
  `languages`, `set_language`, and the nodes Game Text, Language and Set Language; the `text.*`
  commands, a check of missing texts, clashing keys and differing placeholders (also in the
  export check), and CSV/TSV for translators; the Game Text panel. Plural forms by count: a counted
  text has a key per form (`apples.one`, `apples.few`, `apples.other`), and our own table of each
  common language's rule (`crates/scene/src/plural.rs`) picks the form for a count, else `.other`,
  else the key, filling `{count}`; the check of missing texts leaves out forms a language does not
  use; the script import `text_count` with the Rust SDK's `game_text_count`, the node Game Text by
  Count, and `text.lookup`'s `count`. A language menu the game gets without building one: an
  element that holds others bound to `language:menu` holds a button per language, named in that
  language, that plays in it (the Interface panel's Add > Language Menu). Pictures and sounds per
  language: the project's settings hold each picture's or sound's stand-in per language (project
  format 23, `settings.text.files`); while the game plays, every read of the file reads the
  stand-in of its language (else the default language's, else the file itself) through the game's
  files, so scenes, interfaces, scripts and exported games read it alike; at a change of language
  pictures switch at once and each sound played after it is in the new language, while sounds
  already playing go on. `text.file.list`, `text.file.add`, `text.file.set` and `text.file.remove`;
  the Game Text panel's Pictures and Sounds per Language; the export check names stand-ins that are
  not there or are left behind, and an exported game keeps those pictures out of sprite sheets.
  Counted text in interfaces' binds: `text:<key>#<value name>` shows the form the language uses
  for a game value's number, following the value and the language. Fonts chosen per language:
  Project Settings' game font and a font for each language that needs its own
  (`settings.text.font`, `settings.text.fonts`, project format 24, `text.font.set`, the Game Text
  panel's Fonts), used while the game plays in it, with the language menu naming each language in
  its own font and the export check warning about a language no font covers ([fonts](fonts.md)).
  Right-to-left text: interfaces mirror while the game plays in such a language, their text and
  Text Labels' shaped and ordered as it reads; a label's key shows its default-language text in
  the editor too.)
- **Behaviour trees.** A graph domain of its own (a behaviour file, in `crates/graph` like the other
  graphs, edited in the Graph panel through `graph.*` commands) that decides what a character does,
  run by a component on the object, a few times a second or every step:
  - *Flow nodes*: Sequence (each child in turn until one fails), Selector (the first child that
    succeeds), Parallel, Random choice and weighted choice.
  - *Decorators* on a node: Invert, Repeat, Retry, Cooldown, Time Limit, Run Once, and conditions
    that stop a running branch when they change (a target seen, health low).
  - *Task nodes*: Wait, Move To (along a navigation path on baked ground, M15), Look At, Play
    Animation (clips and animation states), Play Sound, Set Value, Send Event, Spawn, and Run Function, which calls a
    function of the object's visual script or Rust script, so a game adds its own tasks.
  - *Senses*: nodes that see (a cone and a ray against walls) and hear (sounds and events within a
    range), built on the area queries of M12.
  - *Values shared by the tree* (a target, a last seen place), typed like visual script variables,
    readable and writable from scripts.
  - While playing, the Graph panel shows the running branch and each node's last result (running,
    succeeded, failed), and the values' current contents. Agents read the same through a command.
  (Done: the `behaviour` graph domain (`.bbehaviour`, crate `bayleaf-behaviour` at layer 4: catalog,
  compiler and a tick-based runner), the Behaviour Tree component (Tree, Rate; scene version 50), every
  node above, and the live view: the tree's panel follows one object and its values, the canvas marks
  each node Running, Succeeded or Failed (in words too), and `behaviour.get`, `behaviour.value.set`
  and `behaviour.finish` give agents the same; `docs/graphs.md`. Decisions: tree links are their own
  pin type (Parent input, Children or Child output), and children run in canvas order, top to bottom;
  tree values are the graph's variables, one number, whole number, true/false, vector or object each;
  Stops on a Condition stops its own branch when it turns false, and the lower branches of a Selector
  when it turns true (on the change, not while it holds); Repeat and Retry run their child at most once
  a tick; Run Function sends the message `call:<name>`, which a visual script's function answers
  (its inputs read from the tree values of the same names, its outputs kept in them), and waits, when
  asked, for a script's `finish_tree_task`; what a script sets or finishes while its tree calls it
  counts in the same tick; senses are value nodes that also keep what they found in tree values; hearing hears tree sounds and events and the sounds
  scripts play. Move To walks a Character or moves the object; on baked navigation ground it follows a
  path around walls (by the object's Navigation Agent when it has one, else walking the path's
  corners), finding a new way when its target moves far enough, and goes straight without it. Sight
  without physics has no walls. The Inspector's Behaviour Tree card shows the object's tree values
  while it plays. Tree values also hold text, files (a prefab, sound, material or data file) and
  lists of any of their types; the list nodes (Add to List, Remove from List, Remove Value from
  List, Clear List, List Item, List Length, List Contains) and Compare Text work on them, the panel
  and the Inspector show them by type, agents set them through `behaviour.value.set`, and scripts
  read and change them through `tree_text`, `tree_set_text` and the `tree_list_*` calls (a list
  changes in place, and is copied for scripts only after it changed). Tree values may also be maps
  of those types by text keys, with the map nodes (Set Map Value, Remove from Map, Clear Map, Map
  Value, Map Count, Map Keys), shown by key in the panel and the Inspector, set by agents as an
  object of values and read and changed by scripts through the `tree_map_*` calls (the SDK's
  `Object::tree_map` and the others). A visual script function's text, file, list and map inputs
  and outputs answer Run Function: a list or map is copied into the script's own and back
  (`tree_load`, `tree_store`). Spawn and Play Sound take their prefab or sound from a file value
  linked into Prefab Value or Sound Value. Decision: a tree's maps have text keys only. Visual
  scripts reach tree values directly too: Tree Value and Set Tree Value read and set one of a type
  chosen on the node (number, whole number, true/false, vector, object or text), and Finish Tree
  Task ends a Run Function task waiting on When the Script Says; lists and maps stay with Run
  Function's inputs and outputs.)
- **Cinematics.** A timeline for a whole scene: camera cuts and moves, objects' animations, sounds and
  script events on tracks, played by a script or at start; cameras that follow a path or frame a
  target. (Done, as cutscenes (`docs/keyframe-animation.md`): a `.btimeline` (timeline format 3) made
  for a scene, with camera cuts that blend, sound and event tracks, and the parts' property, On/Off
  and clip tracks; the Cutscene Player (once, loop or hold, speed, skippable by an input action) and
  the Frame Target (scene version 65); `cutscene.*` commands to edit and to play, the `cutscene_*`
  host functions with the Rust SDK's `Object::play_cutscene` and the others, and the Play, Stop,
  Pause and Move Cutscene To nodes and Cutscene Playing; the scripts of the player object hear
  `cutsceneStarted` and `cutsceneFinished`; the Keyframes panel edits a cutscene's tracks and its
  playhead shows the cut's camera, also to `scene.render`; Follow Spline goes to a keyed Start, so a
  camera rides a path. Decisions: played through, each key happens once as the playhead passes it;
  moved forward, a cutscene sends the messages it passes over and plays none of the sounds; moved
  back, nothing. On/Off only stops drawing: scripts, physics and sounds of an object that is off go
  on. Since timeline format 4: the Scene view's Cut Camera looks through the camera the cutscene
  cuts to at the Keyframes panel's playhead; a sound track may be heard from an object's place in
  the world, following it, up to its range (`cutscene.track.set`); and light tracks (a part's
  light colour, intensity and range, whichever light it has) and post-processing tracks
  (exposure, bloom, contrast, saturation and vignette, over the scene's own as the project allows)
  are keyed and eased like property tracks. A cutscene's post-processing is not saved with the
  scene and ends with the pose or the cutscene.)
- **Animation, further.** Inverse kinematics (feet on uneven ground, hands on a target), ragdolls
  from a model's skeleton and the Joint component, clips shared by models with the same skeleton,
  mixes by two parameters (walk direction and speed).
  (Done: Model Animation's Clips From shares clips by joint names, moves scaled to the model, with
  `animation.clips.check` naming the joints that do not fit; Mix on a Plane in animation states and
  `animation.play`, weights by our own bands between points, with its points edited in the
  animation states editor; the Inverse Kinematics component, with limbs reaching the ground below
  (hips going down, feet turned to the ground) or an object, by weights scripts change; Skeleton
  Bodies, made from the model's bones by a command and the Inspector, following the animation
  kinematic and falling limp by script and back. Script functions and visual nodes for limb
  weights, targets and limp; docs/animation.md. Scene format 66, graph format 13.
  Each body's joint keeps its own limits: Make Bodies starts each by its kind of bone, read from
  the bone's name (the spine turning least, then the head and neck, hands and feet, knees and
  elbows, legs, and shoulders and arms most; 40 degrees for a bone it cannot tell), keeps the
  limits a joint was given through a remake, and the Skeleton Bodies card's Joint Limits and
  `skeleton.bodies.limit.set` change them. A limp model's object follows its bodies: across the
  ground to where the topmost joint's body (the hips) lies, less where its rest pose stands it, and
  to the ground found under it, keeping its turn, while the bodies stay where they lie; back from
  limp it gets up where it fell.)
- **Sound, further.** (Done: sound groups in Project Settings > Sound (Master; Music, Effects and
  Voices; the project's own), each with a volume, mute, high-pass, low-pass and echo, and ducking of
  another group with an amount, attack and release (Voices lower Music by default); Audio Sources
  name their group; scripts and visual nodes (Group Volume, Set Group Volume) change volumes while
  playing, kept in `saves/sound.json`; the Sound Area component changes a group's volume and effects
  around the listener, blended over its fade distance; Ogg Vorbis and FLAC stream a page or frame at
  a time; a cutscene's sound tracks play into Effects. Left: reverb, effects on a single source, a
  group chosen per cutscene sound track, and a meter of each group's level in the editor.)
- **Input, further.** Touch (taps, drags, pinches) and on-screen controls, players changing their own
  bindings in the game's menu (saved between plays), gamepad vibration.
  (Done: fingers from the window (native and web player) make gestures each step (tap, double tap,
  long press, drag, swipe, pinch and two-finger turn; `crates/script/src/touch.rs`), read by scripts
  (`touch_count`, `touch_point`, `gesture`, `gesture_at`; the SDK's `touches`, `tapped`, `pinch` and
  the others; the Touches and Gestures nodes) and by `touch:` bindings; the Input Map (version 3)
  says whether a finger also moves the pointer and whether the mouse acts as a finger. On-screen
  controls are interface elements (layout version 4): the Virtual Stick and the On-Screen Button,
  shown on touch devices or always, held by a finger, the mouse or the keyboard, and read by
  `screen:` bindings. Players rebind the project's Input Map (`binding_*` host functions, Rebind
  Action, Cancel Rebind, Reset Bindings and Action Bindings nodes, `input.bindings*` commands): what
  they choose is kept in `saves/input.json`, overrides the map from the next start, and conflicts
  within a map are told. Gamepads vibrate through gilrs force feedback (strong and weak motors, up
  to 10 s; `pad_vibrate`, Vibrate Gamepad, Gamepad Can Vibrate), and say "not supported here"
  (`-1`) where they cannot, as on a browser without it. The web player vibrates a gamepad through the browser's
  own gamepad vibration (its two-motor effect) where the browser offers it, reached from Rust
  through `web-sys` and `js-sys` (built, not yet tried in a browser). Players also rebind an
  object's own Input Map (the `binding_*` calls of a script on an object with its own map, and the
  `input.bindings*` commands with `object`): what they choose is kept per Input Map file in
  `saves/input.json` (its format 2) and applies to every object with that file from its start.
  Decisions: listening takes the first input pressed after
  what was held is let go, Esc cancels, and no action reads meanwhile; a conflict is allowed and
  told, not refused; fingers that start on an on-screen control are not the game's, nor fingers
  that touch down where a world panel's element takes the pointer (the first finger presses the
  panel as the pointer does).)
- **Prefab variants.** A prefab made from another, keeping its own changes and following the base's.
  (Done: a variant's `.bprefab` names its base and keeps only its changes (scene format 69): changed
  fields of the base's components, components and objects it removes, base objects it moves and
  objects it adds, naming the base's objects by their ids in its file, which opening, saving and
  Apply now keep. Reading one reads its base first, so the base's changes reach its variants and
  their copies; a variant may be made from a variant, and one made from itself is refused.
  `prefab.variant.create`, `.changes`, `.revert` and `.apply`; the Project panel's Create Variant; the
  prefab bar says what an open variant is made from, and the Inspector's Variant card and each
  component card say in words what differs from the base, with Revert and Apply to Base for each
  changed field and for the whole component, and Put Back for a removed one. Each changed field's
  own row is marked, in its name too, with an accent bar and a strong label, and has its Revert and
  Apply to Base buttons beside it. A variant may order the base's objects its own way among their
  siblings (scene format 74, `changes.order`): the objects it lists take the places they had in the
  base, so ones the base adds later keep theirs and ones it removes leave the order. Decisions: a
  variant's own objects come after the base's;
  objects inside a copy of another prefab are matched by their place in that copy, and a variant
  changes their values but not which objects there are; the base of an open variant cannot be
  opened on top of it; an order is put back by moving the objects back, the Variant card saying
  when an object is in another place than in the base.)

## M17 Editor and workflow

- **The basic shapes are the project's own models.** (Done: a Mesh has only a model, no shape. Every
  new project gets `shapes/Cube.glb`, `Sphere.glb`, `Plane.glb` and `Quad.glb`, glTF files the
  engine writes from its own meshes, and Add's Cube, Sphere and Plane name them like any other
  model, so a project may edit or replace them; opening a project from before (format 20) writes
  the ones it lacks. Scenes and prefabs from before scene format 54 name their mesh's or scatter
  layer's old shape's file as its model. Where a project lacks the file (a scene outside any
  project, a deleted file), the engine draws, collides and navigates with its own copy of the shape,
  and the Inspector, `scene.render` and play say so. Particle Emitters drawn as `mesh` keep their
  `meshShape`, as a particle has no model.)

- **Files dropped on a graph become nodes.** Today the Graph panel takes nothing dragged from the
  Project panel or the hierarchy. A file dropped on a graph's canvas makes the node that uses it,
  already pointing at the file; where several nodes fit, a small menu at the pointer offers them,
  the likeliest first. Dropped on a node's file field or file pin, the file fills it. One undo step,
  through `graph.*` commands (a command that makes the node for a file, so agents get the same), and
  a keyboard way to reach the same menu for a file chosen in the Project panel.
  - *Visual scripts*: a script (Rust or visual) gives Get Component naming it, with its properties
    as pins, or Try Get Component, Set Component, and its events (Trigger Component Event,
    Subscribe); a prefab gives Spawn Prefab; a sound Play Sound At; a data file Data File, and a
    data shape a Data File node of that shape; an enum Enum Value; a scene Load Scene or Unload
    Scene; an interface layout or part Add Interface Element; animation states their parameters'
    Set and Trigger nodes and Animation State; a keyframe animation Play Keyframe Animation; an
    input map Set Input Map and its actions' nodes; a material, image, model or tile set Set
    Component with the field that takes it (a mesh's material or model, a sprite's image, a sheet).
  - *Material graphs*: an image gives an Image node with it.
  - *Animation states*: a keyframe animation or a model's clip gives a state that plays it.
  - *Objects from the hierarchy*: Find Object Named with the object's name, or an object property
    set to it.

  (Done: a file dragged from the Project panel (or an object from the hierarchy) onto the Graph
  panel's canvas makes the node that uses it, already naming it, or offers a menu at the pointer,
  the likeliest first; the canvas is ringed while it takes what is dragged and says why when it
  does not. Dropped on a node's file field, or on Spawn Prefab's, Play Sound At's or Set Sprite
  Image's File input, the file fills it. The Project panel's Add to Graph… opens the same menu by
  keyboard. `graph.node.fileChoices` lists the choices and `graph.node.fromFile` makes one, its nodes
  linked, as one undo step (no format change). Scripts give Get, Try Get and Set Component with
  their properties as pins and, per event, Trigger Component Event and Subscribe to Event (with On
  Component Event) fed by a Get Component; prefabs, sounds, data files and shapes, enums, scenes,
  interface layouts, animation states' parameters (and Animation State), Input Maps' maps and
  actions, keyframe animations and images give their nodes as listed; a material's image gives an
  Image node; a model gives animation states a State per clip, a Clip linked in. Decisions: a
  material, a model and a tile set give no visual script node yet, and the editor says so, since
  Set Component has no file fields; Play Keyframe Animation and Animation State are offered but
  say they do not name the file, as they act on the object's own; an object property set to a
  dropped object is left out, as a property's object is chosen per object in the Inspector, not in
  the graph.)
- **Scripts that draw in the Scene view.** Today only the editor draws helpers over the scene
  (handles, collider outlines, which way a camera looks); a script cannot show its own, such as a patrol
  route, a sight cone or a trigger's reach. Two new built-in events a script may add, in Rust
  scripts and as event nodes of visual scripts: one called for every object with the script each
  time the Scene view draws, and one only while the object is selected. Both run in the editor,
  outside play too, and never change the scene. In them, drawing calls (a line, a ray, a wire box,
  sphere and circle, an arrow, a point, a text label in the world, in a colour and for this frame
  only) add to a list the Scene view draws over the scene, and while playing the Game view too,
  where a toggle shows them. Drawing nodes for visual scripts, the same calls in the Rust SDK and
  the ABI (`docs/script-abi.md`), and a limit on how much one script may draw a frame. Agents read
  what scripts drew through a command, as the Scene view's picture does not reach them. Draws made
  in an update (not only in the two events) show for that frame, for debugging while playing.
  (Done: `bayleaf_draw` and `bayleaf_draw_selected`, called only for scripts whose description says
  `"draw"` or `"drawSelected"`, so the others cost nothing a frame; the imports `draw` (line, ray,
  arrow, wire box, sphere and circle, point) and `draw_text`; the SDK's `Script::DRAWS`,
  `DRAWS_SELECTED`, `draw`, `draw_selected` and `draw` module, native scripts too; On Draw, On Draw
  Selected and eight Draw nodes, with no graph format change. Outside play the editor loads only
  the scripts whose modules draw, without starting them, again when the scene's objects or a module
  file change; what the events do besides drawing is dropped, so nothing records undo or dirties
  the file. At most 1,024 shapes per script of an object a step or a drawing, the first time past
  it said in the console. The view palette's Script Drawings overlay (Shift+D, on by default) and
  the Game view's Script Drawings toggle (off by default, while playing) paint them in the editor's
  layer; the list lives in the engine (`bayleaf_engine::drawings`). `scene.drawings` (`{id?,
  selected?}`) gives them to agents, headless and through MCP. Decision: only the editor shows
  them; the player, native and web, turns drawings off (calls answer 0, the events never run) and
  has no debug switch for them, as a game made for players has no use for them and the editor's
  Game view already shows them while playing.)
- **Debugging visual scripts.** Breakpoints on nodes, stepping, the values on pins while playing, and
  the path a step took drawn on the graph; a guide for debugging Rust scripts.
  (Done for visual scripts: while the game plays, a script's graph follows the object chosen in its
  Watch Object bar: the nodes it just ran light up, the flow links it took pulse, and a linked pin
  tells the value it read last. F9 or a node's menu sets a breakpoint, which stops play after the
  step in which the node ran, on any object; the node is marked and takes the keyboard, and the
  graph shows the step's path to it with the values as they were there. Step to Next Node (F11)
  walks the rest of the step, then plays on to the next node; Continue (F5). All through
  `script.debug.watch`, `.breakpoint.set`, `.continue`, `.step` and `.state`. Decisions: trace
  points are behind a host flag, not a debug build: play mode compiles visual scripts with them
  (`visual::compile_traced`), and they call the host only while its file is watched or has
  breakpoints (the module's `bayleaf_debug` global), else one test of that global each; exported
  games and the player compile without them. A step always finishes, since a script cannot halt
  halfway through a call, so the stop shows the step as recorded, node by node. Breakpoints are each
  user's own, in the project's `.user/breakpoints.json`, never in the `.bscript`. Lists, maps and
  components show no value yet; the guide for debugging Rust scripts is still to do.)
- **Where a file is used.** The Project panel shows what names a file (scenes, prefabs, materials,
  data files), and renaming or moving a file mends every reference.
  (Done: `asset.usages` lists every file naming a file or folder and where (the object, node or
  setting), from an index read again only for files that changed; `asset.unused` lists what nothing
  names. `asset.rename` and `asset.move` mend the files naming what moved, in the same call, and
  refuse before anything moves when one of them is outside the write roots. The file Inspector's
  Used By section, Find Usages in the Project panel's menu, and its Unused Files filter.)
- **Placing comfort.** Snapping to the grid, to surfaces and to vertices while moving; aligning and
  spreading selected objects; saved Scene view cameras.
  (Done: the toolbar's Grid Snap makes moves, turns and sizes go in the Snap menu's steps without
  Shift, and Shift then drags freely (Ctrl, a tenth of them). The Move tool's middle dot moves the
  object across the view; with Snap > Snap to Surfaces it lays the object on the surface under the
  pointer, its box resting on it, and Turn to the Surface turns its up to the surface. V held while
  moving snaps the moved objects' nearest corner to the corner of another object under the pointer,
  in 3D and 2D. Arrange aligns the selection's boxes (lowest side, middles or highest side) and
  spreads them with equal gaps along X, Y or Z, through `scene.object.align` and
  `scene.object.spread`, one undo step each. Views keeps the Scene view's camera with the scene
  under a name (scene format 77, `settings.views`) through `scene.view.save`, lists and forgets them
  (`scene.view.list`, `scene.view.delete`), and Ctrl+1 to Ctrl+9 go to the first nine;
  `scene.render`'s `view` draws through one.)
- **A view palette in the Scene view.** Beside the tool palette, a second palette of the same kind
  (on an edge of the view, dragged by its grip to any place on any edge) holds how the view draws,
  instead of the checkboxes in the toolbar: a drawing mode (Lit, Unlit, Wireframe, Lit with
  wireframe, Normals, Lighting only), and what shows over the scene (Grid, Colliders, Skeletons,
  Effects, light and camera icons, cameras' view lines, what scripts draw). A toolbar button shows or
  hides the palette, remembered with the layout. Each option has a key while the view has focus and
  says its state to screen readers; `scene.render` takes the same drawing mode, so agents see what
  the palette shows.
  (Done: the view palette starts on the right edge and steps off the tool palette when both share
  an edge. Drawing modes Lit, Unlit, Wireframe, Lit with Wireframe, Normals and Lighting Only (keys 1
  to 6) are radio buttons; overlays Grid, Colliders, Skeletons, Effects, Icons, Camera Lines and,
  with its module, Navigation (Shift with G, C, J, E, I, L, N) are check boxes; each change is said
  through the view's live region. Wireframe draws each triangle's edges as lines, so it works on the
  web too. The toolbar's View Palette button shows or hides it, and the saved layout keeps it, the
  mode and the overlays. `scene.render` takes `mode` (`lit`, `unlit`, `wireframe`, `litWireframe`,
  `normals`, `lighting`). What scripts draw joined the overlays as Script Drawings (Shift+D) with
  "Scripts that draw in the Scene view".)
- **Game view sizes.** The Game view at chosen resolutions and aspect ratios, to check interfaces and
  cameras.
  (Done: the Game view toolbar's Size menu offers Free (the whole view, as before), aspect ratios
  (16:9, 16:10, 4:3, 3:2, 21:9, square and 9:16 upright) and resolutions (1280 × 720 to 3840 × 2160,
  a handheld's 1280 × 800, 800 × 600, and phones and tablets upright and lying), and sizes of one's
  own, named or not, as a resolution or an aspect ratio up to 8192 on a side, added and removed in
  the same menu. An aspect ratio takes the largest box of its shape in the view; a resolution draws
  the game at exactly its pixels and shows it as large as fits, or at 200%, 100%, 50% or 25% of its
  pixels where that fits (the Scale menu), with bars around it, smoothed when not shown one to one.
  Beside them the game's size in pixels and the scale it shows at; a change is said to screen
  readers. Cameras draw at the chosen size (the Scene view's camera outlines follow it), interfaces
  lay out at it, a point a pixel as `scene.render` lays them out, and shrink or grow with the
  picture, and the pointer, fingers and on-screen controls reach the game through the scaling. The
  chosen size, its scale and one's own sizes are kept with the editor's layout, as the person's way
  of looking at the game whatever project is open. Agents check a size with `scene.render`'s
  `width` and `height` (2048 on a side returned inline, 8192 written to a file). Not built: a
  resolution larger than the view cannot be scrolled or shown past fitting; a resolution stands for
  a screen at 100% display scaling, where a player at 150% lays its interface out at two thirds of
  its pixels.)
- **A framework for graph nodes, with the Inspector.** Node kinds registered while the editor runs
  instead of each domain's fixed catalog, described as data (pins, settings with types, ranges,
  choices and file kinds, category, search words, version and upgrade) with their compile step as
  code, so the engine's modules and plugins add nodes the same way. Selecting a node shows all its
  settings in the Inspector, with the same editors as components, undo and several nodes at once;
  the card keeps a short form. Changes go through `graph.*` commands. Details in `docs/plugins.md`.
  (Done: kinds as data with ranges, units, file kinds, search words, a per-node version (graph
  version 17) and upgrade; `bayleaf_graph::register` and `registered` build a domain's catalog with
  the sets modules register, the Splines nodes moving there with their compile step; a module's
  nodes are kept and reported when it is off; `check_kinds` and a compile of each kind alone run
  over every catalog; `graph.catalog` describes it all and `graph.nodes.set` sets several nodes in
  one step; the Inspector shows the selected nodes' settings with mixed values and Show in Graph.
  Compile hooks for added kinds in materials (WGSL expressions), animation states (motions and
  conditions) and behaviour trees (tasks and values), as visual scripts had, each domain's
  every-node tests running over plugin kinds too. Plugin kinds upgrade older nodes with steps
  their manifest describes (`upgrades`: rename, remove, replace, scale, fill, set), applied when
  a graph is read, whether the plugin runs or not. Left: the Inspector edits settings, not unlinked
  input values, which stay on the card.)
- **Third-party plugins** (decided in `docs/plugins.md`). A plugin is a Rust crate written against
  `bayleaf-plugin-api`, which the engine's own modules move onto too (Terrain first, as the test
  that the API is complete). In the editor it runs isolated as WebAssembly (no rebuild, reloads
  while the editor runs) or built in (the editor rebuilds itself with it, cached per set of
  plugins, for full speed); the plugin suggests which, the project chooses. An exported desktop game
  has its plugins compiled into the player natively; a web game runs each as the editor does. A manifest with an author-prefixed id, API
  versions, needs and what it asks to reach; a warning before code runs built in; a safe start
  without built-in plugins; licences checked when a plugin is turned on. In order: components,
  systems and commands; graph nodes (the framework above); importers; editor parts described as
  data the editor draws. (Done for part 1: `bayleaf-plugin-api` 0.1, the manifest, components described by
  their fields, systems and commands, isolated with grants and reloading, built in through the native
  API, Project Settings > Modules > Plugins, the `project.plugin*` commands, export into the native
  player, the example `plugins/spinner` tested both ways; graph nodes from plugins in every domain
  (described in the manifest, compiled from steps their code gives, the same both ways), compile
  hooks for materials, animation states and behaviour trees, importers for file kinds through
  `asset.import` and the import settings commands, and the `writeProjectFiles` grant. Editor parts
  done: cards, panels and Scene view tools as data in the manifest, drawn by the editor and reached
  by the `plugin.parts`, `plugin.card.show`, `plugin.panel.show` and `plugin.tool.*` commands. The
  editor rebuilding itself with its built-in plugins when a project needs it, asked first
  (`project.plugins.editorStatus`, `rebuild`, `rebuildCancel`, `restart`), kept per set and source,
  with progress, Cancel, a failure that names the plugin, a restart that asks about unsaved changes,
  and a safe start after a broken one; an exported game's `NOTICE.txt` of its plugins' licences.
  The API pieces Terrain needs: plugins make and take away objects, give meshes the render extract
  draws and height-field or triangle colliders, read and write binary files, and tools get where the
  pointer meets the surface (`plugins/ground`, tested both ways). Web games with plugins: isolated
  ones from the game's pack in the browser's sandbox, built-in ones compiled into a web player of the
  game's own, built only when asked and kept per set.
  Plugin node kinds' upgrade steps for their older nodes (manifest version 4, API 0.1.2). The
  network grant: commands and importers make HTTP requests through `Ctx::fetch`, only to the
  hosts the project lists for the plugin (`grant.hosts`, project version 28), checked the same
  isolated and built in, without redirects, logged without their queries; the engine's `network`
  feature makes them. Decision: systems and geometry do not reach the network, as a frame would
  wait, so games (desktop and web) give plugins none. Files a plugin's command writes go back
  with its undo step (and a failed command's at once). Terrain on the API, its pieces in turn:
  a plugin the engine ships as a module keeps that module's component keys and command ids, and
  the project's modules turn it on (`claims`, manifest version 5, API 0.1.3); component fields
  that are lists of records, pairs of numbers and long lists of numbers (manifest version 6, API
  0.1.4); files a plugin keeps in memory until the scene or prefab is saved, a stroke's calls one
  undo step (API 0.1.5); plugins' colliders for objects that join the scene during play, and as
  navigation's ground; file
  fields of named kinds, picked from the project's files (manifest version 7, API 0.1.6); many
  upright colliders for one object (API 0.1.7). Left: Terrain on the API (the pieces it
  still lacks are in `docs/plugins.md`, "Terrain on the API"), and requests from systems
  answered in a later frame (the network in games).)
- **Undo for very large scenes.** Steps that store each command's inverse instead of a snapshot of the
  whole scene (an open question in `docs/vision.md`). (Done: the scene records how each object,
  component, hierarchy place and its settings were the first time an edit touches them
  (`bayleaf_scene::changes`), and a step keeps only that, so its size follows the edit and not the
  scene: about 200 bytes for a transform set in a 30,000-object scene, which the 500 steps of the
  budget keep without dropping any. Merged gestures are one step, play mode records nothing, and
  changes between commands (prefab copies following their file on closing a prefab) join the
  neighbouring steps, so undo and redo give back the exact scene. `edit.history` lists the steps
  to undo and redo with their command, kind, bytes and objects. No command falls back to a
  snapshot of the scene; graphs, timelines and height maps keep their whole document per step.)
- **Version control.** Scene and prefab files that merge cleanly, and a way to mend a conflicted file
  in the editor. (Done, `docs/version-control.md`: scene format 82 lists objects by id with their
  place among their siblings and writes short number lists on one line, so a line merge takes changes
  to different objects and components and an unchanged scene saves the same bytes; `bayleaf-cli
  merge` is a merge driver that merges by object, component and field and records what it cannot
  decide in the file; File > Set Up Scene Merging sets a project up; the Mend Merge Conflicts window
  shows each conflict with its base and both sides to keep one, for one or all, also for a file with
  a line merge's markers; agents use `merge.files`, `merge.conflicts` and `merge.resolve`. Graph files
  and prefab variants still merge by line.)
- **Editor themes.** (Done: Project Settings > Preferences > Theme offers eight themes besides Auto:
  the standard Dark and Light, Soft Dark (dimmer, for less glare), Ink and Snow (high contrast dark and
  light, text at 7:1 and outlined controls), Ember (warm dark), Tide (cool blue dark) and Linen (warm,
  paper-like light). Each is a tile with a small picture drawn in its own colours, a radio button by
  keyboard; a chosen tile applies at once and stays whatever the system says. Auto follows the system
  between a dark and a light theme the person picks. Kept with the personalization; older settings'
  Light and Dark read back as the standard themes. Every theme meets the contrast tests in
  `crates/ui-egui/src/theme.rs`. An accent colour of one's own: Accent colour under the theme
  tiles offers the theme's own and ten hues (Green to Amber) as named swatches, radio buttons by
  keyboard; every theme makes the hue as light or dark as its own accent where it can, else as near
  as keeps the same contrast rules (text on it 4.5:1, it on panels 3:1), and the contrast tests
  check every theme with every hue.)

## M18 Platforms and reach

- **Phones and tablets.** Android first, then iOS: the player built for them, touch input (M16),
  safe areas, pausing when sent to the background.
- **Desktop packages.** A signed macOS app bundle; Linux and macOS built and tested on every change.
- **Assets made per platform at export.** Image compression each platform reads (BC7 for desktops,
  ASTC or ETC2 for phones), sounds re-encoded, unused files left out.
- **Crash reports.** A game that fails writes what happened to a file the player can send.
- **Scripts in other languages.** Guest SDKs beyond Rust (an open question in `docs/vision.md`): which
  languages first, and how their SDKs are shipped.
- **Native visual scripts.** The second back end of the visual script compiler planned in M8, if the
  profiler shows scripts still weigh on a frame.

## M19 Large games and content packs

A game of tens or hundreds of gigabytes cannot ship today: an exported game's files are one pack
(`game.pack`) read whole into memory, or built into the program, and an image or model once loaded
stays until the game ends. A game needs to choose what is loaded when, by what a scene needs rather
than by where its files lie: one map wants character A and sound X, another character B and sound
Y, while the characters share a folder and the sounds another.

- **Content packs.** The project names its packs (Project Settings), and any file is tagged with the
  packs it belongs to: in the Inspector and the Project panel, on several files at once, a file in
  as many packs as need it. A file brings what it uses into its packs (a prefab its model, the
  model's materials, their images) unless another pack the pack builds on already has it. One base
  pack holds what the main scene needs and every file no pack names, and is always there. The
  Project panel filters by pack and shows a file's packs; `pack.*` commands do the same for agents.
  (Done: Project Settings > Packs names them and what each builds on (project format 18, the
  project file's `packs`, where the tags are kept too); the Inspector's Packs section, the Project
  panel's pack filter, packs beside each file and its Packs menu on the files picked with Ctrl;
  `pack.list`, `pack.create`, `pack.delete`, `pack.rename`, `pack.buildsOn`, `pack.tag`, `pack.of`.)
- **A scene's packs.** A scene lists the packs it needs (its settings, saved in the scene file).
  Loading it (as the game starts, from a script, by a Streamed Area) first loads those of them not
  yet there, on worker threads, and the scene starts when they have arrived; its progress can be
  read for a loading screen. Unloading the scene lets them go.
  (Done: Scene Settings lists them (scene format 53, `settings.packs`, also through
  `scene.settings.set`), renaming or deleting a pack follows into every scene, and in an exported
  game loading a scene (as the game starts, and from scripts) first loads the pack holding the scene
  and those it lists, and loading another in its place or unloading it lets them go; the packs load
  on a worker thread while the scene playing goes on, and the scene starts once they have arrived,
  how far they are read by scripts for a loading screen (Scene Load Progress, `scene_load_progress`)
  and by agents (`pack.status`, `play.scene.load`'s `waiting` and `progress`, `pack.wait`); a
  Streamed Area asks for its scene's packs before reading the scene, and lets them go when it goes
  (tested in an exported game by commands; the export keeps what an area's scene uses out of the
  base, and `stream.wait` waits for the areas' packs too). A game exported without named packs
  ignores the packs its scenes list, also once packs added later are beside it; a scene that needs
  a pack the game does not have says which.
  A browser game runs no worker threads: there a pack loads within the frame that asks for it, and a
  web export has no named packs yet, its files all in `game.pack`.)
- **Loading and unloading by hand.** Scripts (SDK calls and visual script nodes) and agents load a
  pack ahead (before a level, behind a menu), read its progress, wait for it, and unload it. A pack
  stays while anything holds it (a scene, a script's load); when the last lets go, its files are
  freed unless another loaded pack has them too. Unloading a pack that a loaded scene still uses is
  refused, saying which scene. Within a loaded pack, files still load when first needed and are freed
  when nothing uses them, within memory budgets for images, models and sounds, the profiler showing
  what is loaded, by pack, and its size.
  (Done: `pack.load`, `pack.unload`, `pack.status`, `pack.wait` for agents; `pack_load`,
  `pack_unload`, `pack_progress` and the `packLoaded` message for scripts, with the Load Pack, Unload
  Pack, Pack Progress and On Pack Loaded nodes; a pack stays while a scene or a load by hand holds
  it, directly or through a loaded pack that builds on it (`pack.status`'s `heldThrough`), and
  unloading one a loaded scene uses is refused, naming the scene; memory budgets for images,
  models and sounds (Project Settings > Game > Memory, project format 28, `settings.game.memory`),
  above which the files used longest ago that nothing draws or plays are let go, and a file whose
  pack is unloaded is let go whatever the budget (also for pictures `scene.render` draws while
  playing, so agents see a budget at work, tested by commands); the profiler's Loaded by Pack and
  `pack.status`'s `memory`; a loaded pack's files are read from it when first asked for. Loading a pack reads its
  file through once on the worker thread, so the files then come from the system's file cache; the
  bytes are not kept by the engine.)
- **Checking what scenes use.** The editor works out every file a scene uses: through its objects,
  prefabs, materials, models, interfaces, animations, data files, script properties and visual
  script nodes that name a file. A check (a panel, `pack.check` for agents, and part of the export
  check) lists the files a scene uses that none of its packs nor the base has, each with a way to
  add it to a pack, and packs no scene uses. A file a script names only while playing cannot be
  seen ahead: playing in the editor with packs as exported (a toggle) loads only what the scene's
  packs hold, and a file asked for from a pack not loaded is an error in the console that names the
  file and the packs that have it.
  (Done: `asset.uses` and the walk behind it, following materials, models (glTF, OBJ and its
  materials), prefabs, interfaces, data files, visual scripts and import settings; the export check
  names a missing file and what it is used through; `pack.check`, also in the export check and
  Project Settings > Packs, with a way to tag the file; Play with Packs as Exported (the Play menu,
  `play.packsAsExported`), where Play reads only what the base and the packs loaded hold, and a file
  asked for from a pack not loaded is an error in the console naming the file and the packs holding
  it, in exported games too.)
- **Packs on disk.** Each pack exports to its own file, with a table of contents at its start and
  each file compressed on its own, read in parts and never whole (the web reads them by range). A
  file in several packs goes once into a shared pack that they build on, or is copied into each,
  as the project chooses; the export report lists every pack's size and what it holds, largest
  first.
  (Done: `packs/<name>.pack` beside the base `game.pack`, a table of contents first and each file
  compressed on its own (deflate, `miniz_oxide`); the player reads the table and each file only when
  asked, and opens a pack only when loaded; the export report's `packs`. The web player reads its
  pack by range requests: the table of contents as the page loads, then each file when the game asks
  for it; a server that does not answer them sends the whole pack, which the page and the console
  say, and `cargo xtask serve` answers them (`--whole` serves without, to try that). The
  shared-pack-or-copy choice: Project Settings > Packs and `pack.sharedFiles` (project format 30,
  `packs.sharedFiles`) put a file two packs hold that neither builds on into each, or once into a
  pack made for the packs sharing it (`Shared by A and B`), which they build on; the export report
  marks shared packs and lists the files copied (`copied`); Play with Packs as Exported makes the
  same shared packs. A game for the web keeps its files in one pack.)
- **Packs added later.** Packs installed after the game (extra content) that it finds and opens,
  their scenes then listed; updates that replace only the packs that changed, each pack carrying a
  version and a hash of its contents so the game refuses one that does not match.
  (Done: packs say what they are (pack format 3, `BLPACK3`: name, version, game, what they build on,
  their scenes) and carry a SHA-256 of each file, checked when it is read, and of their table of
  contents, checked when they open; the base lists the packs exported with it. Each pack has a
  version (Project Settings > Packs, `pack.version`, project format 30), and `project.export.pack`
  writes one pack alone. A game looks in its `packs` folder beside its program as it starts and
  opens the packs exported with it, packs added later and newer versions of single packs; it
  refuses, saying why in its console and `pack.installed`, a pack damaged or changed after export, of
  another game, older than the version it was exported with, of that version with other contents,
  or building on a pack it does not have. `pack.installed` lists what a game found (each pack's
  version, scenes, whether it was added or updated) and also checks an exported game's folder
  without running it; scripts list the scenes of packs added later (`added_scene`, `added_scenes`,
  the Added Scenes node) and load them by path. Still to come: packs added later in a browser. A web
  game does not look for them (`pack.installed` says `supported: false` there, and Added Scenes
  lists none): a page cannot list a folder, so the game needs a list of its added packs beside the
  page; the survey that checks packs reads them with the file system, and the packs loaded while
  playing are opened, read through and mounted as files, where a page has only range requests to
  each pack's address. Each needs its own browser path: the list fetched as the page loads, each
  listed pack's table of contents read by range and checked as the survey checks a file, and its
  files read by range when asked, as the base pack's are.)

The feature's user-visible names are checked and recorded in `docs/feature-names.md` before it is
built.

## To do (noted 2026-12-19)

Asked for or left open while building the Escape Room game; not started.

- **A standard-lit node for custom lighting.** Custom Lighting Output keeps taking a colour. What
  is missing is a node that shades a surface the standard way (base colour, a Normal that a Normal
  Map bends, roughness, metallic and the rest) and gives its colour, and its light, to work on,
  so a toon material can band a normal-mapped surface; the light nodes there (Main Light, All
  Lights, Other Lights, Ambient Light, This Light's N·L) should read the same bent normal. An image
  property taking the model's own normal map then lets one toon material serve every model. The
  outline stays on the shape. (Done on `feature/standard-lit-node`: the Lit Surface node, and a
  Normal on the Custom Lighting Output that every light node reads; `docs/graphs.md`.)
- **Object Reflections leftovers:** where the object's middle cannot see, the fill is a guess (a
  faint wedge and a 1-px line where it meets the floor's reflection); some reflected edges wobble
  by 1-2 px with 4x MSAA; the Inspector's note does not mention that a chosen object keeps its
  pictures until another shows 1.25 times larger. (Done on `fix/render-gaps`: the Inspector's note,
  and the fill guessed where the ray meets the surface taken as flat, so the lighter wedge beside a
  cube's reflection is gone. Left open: just below a cube's top, where three points beside the
  outline are not one surface, the fill keeps the old guess; a ray that goes behind a cube's top
  with the sky past it shows the sky's reflection where the floor behind would be; the 1-px line
  is the floor at the cube's foot as the pictures show it, tinted by the floor's own reflection of
  the cube; and reflected edges still step in and out by a pixel where a ray meets a shape at its
  outline or passes it, a yes-or-no per pixel, which the pictures' MSAA shares do not cause. Tried on
  `fix/leftover-gaps` (a6bdbaf2, taken out again by the commit after it): where a ray meets a shape
  within two pixels of its outline, four looks at the pictures beside the point it met find how far
  off the outline is, and the shape fades into what they show past it. The stepping is all but gone
  on edges seen straight on (steps of over half a pixel from row to row: 22 before, 1 after) and
  softer on slanted ones, whose outline waves by the pictures' texels. But every mirroring pixel
  pays for the four looks: 0.9 ms of 10.4 and 2.7 ms of 16.3 a frame at 1920 by 1080 where mirrors
  fill the view, measured on one laptop. A second whole ray in place of the pictures' colour past
  the outline cost more and looked no better. To take it up again, find first which pixels are near
  an outline without looking (kept in the pictures when they are drawn). For the fill below a cube's
  top, taking the third point on the other side when the first is another surface changed nothing
  that shows in three views.)
- **Hierarchy row controls in fixed columns.** The Active checkbox sits in a column pinned to
  the left edge of the Hierarchy for every object, not after the indent and the fold arrow, so
  the boxes line up, as the Hidden in Scene View eye already does. Above the list, a menu chooses which of these columns show, since more will come; the
  choice is kept with the editor layout, and each control stays reachable by keyboard and named
  for screen readers. (Done on `fix/editor-gaps`: Active switches in a column after the eyes; the
  Hierarchy Columns menu, kept with the editor's settings.)
- **Material variants:** a change to a variant's values has no undo step; the variant's Inspector
  edits only values, its base graph needs Open Base. (The undo step is done on `fix/editor-gaps`:
  `material.variant.set` is an undo step that puts the file back, a drag one step. The rest is as
  meant: its base and its values are all a variant has, and its base's graph opens from it with Open
  Base, or a double-click or Enter in the Project panel, then again on the base. Done on
  `fix/leftover-gaps`: values the base no longer takes are said, with Remove, and the notes on a
  variant's values speak of the variant and its base, not of an object.)
- **`scene.component.get`**: no command reads one component; agents use `scene.object.inspect`.
  (Done on `fix/engine-gaps`.)
- **Images in materials** ignore a model's glTF texture transform and second UV set. (Done on
  `fix/render-gaps`: model maps, and Material Graph from Model, read both; the Texture
  Coordinates node has a Set. And on `fix/leftover-gaps`: a material graph's normal map bends the
  surface along the set it is read with, as a model's own does.)
- **Game interfaces:** focus sync for interfaces standing in the world is untested; `aspectRatio`
  cannot take the image's own proportions. (Done on `fix/engine-gaps`: tested, a script's or a
  command's focus gives the panel the gamepad; `aspectRatio: image`; and text limited by `maxWidth`
  is as tall as its lines.)
- **Active switch:** Cutscene Players and Keyframe Animations of objects off when play starts do
  not start when switched on later. (Done on `fix/engine-gaps`.)
- **Data files:** text was limited to 1024 bytes with an error that did not say so, and a map's
  default had to be `{"map": {}}`. (Done on `fix/engine-gaps`: 64 KiB, errors that name the value
  and the reason, plain arrays and objects taken.)
- **Files changed on disk:** terrain height maps and plugin files saved with the scene, and
  intermediate nested prefabs, are not checked. (Done on `fix/editor-gaps`: `edit.changedOnDisk`
  lists them as `terrain`, `pluginFile` and `prefab` with a `depth`; scene and prefab saves refuse
  them unless forced.)
- **Script cost:** a field change, spawn or destroy every step still rebuilds the scripts' whole
  view (needs a per-object component-change log); `raycast` tests every collider (needs a spatial
  index); other play systems still walk every object each step.
- **Stopped unfinished on 2026-12-20, not merged or checked:** `fix/script-cost` (a per-object
  component-change log, rays and areas through a tree, play systems skipping a walk when no object
  has their component, a busy-mode example; its changelog line, measurements and checks were not
  done).
- **Baked light:** a scene naming its bake file from the wrong folder (baked before the
  relative-path fix) is not found; it needs a rebake or a rename. Ambient Light is not darkened by
  screen-space ambient occlusion. (Done on `fix/render-gaps`: such a name is mended when the scene
  opens and saved with it; Ambient Light follows ambient occlusion.)
- **Camera Pictures:** the Inspector showed Every when the refresh did not use it, and an interface
  standing in the world showed a picture as black. (Done on `fix/leftover-gaps`: Every shows only
  with Every Few Frames, and world-space panels show the picture as it is, in the Scene and Game
  views, the player and `scene.render`.)
- **Plugin cards** of an isolated plugin that is not built yet did not react. (Done on
  `fix/leftover-gaps`: their fields edit the component as any card's; buttons, values and lists,
  which need the plugin's code, are shown as not available with the reason, also in
  `plugin.card.show` and `plugin.panel.show`.)

## Later

Large enough to need their own design before they are planned:

- **Networked games** (a module): objects and values shared between players, a host and clients,
  prediction and correction for movement, lobbies.
- **Virtual and mixed reality** through OpenXR, if wgpu's support allows it.
- **Consoles**, which need their makers' agreements and tools first.
- **Scenes loaded on top of another** (additive loading), to think about some day. Several scenes
  open at once for editing is not planned (decided 2026-12-15).
