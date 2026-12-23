# Graphs: materials, visual scripts, animation states and behaviour trees

Materials, visual scripts, animation states and behaviour trees are all node graphs. They use the same model (`crates/graph`), the same
file format, the same `graph.*` commands and the same editor panel (the **Graph** tab beside the
scene view). What differs is the set of node kinds and what the graph compiles to:

| Domain | File | Compiles to | Node kinds and compiler |
|---|---|---|---|
| `material` | `.bmaterial` | a WGSL `surface` function in the mesh shader, or the sprite shader for a sprite | `crates/render/src/material.rs` |
| `script` | `.bscript` | a WebAssembly module with script ABI v1 | `crates/script/src/visual.rs` |
| `animation` | `.banim` | animation states: states, motions and transitions an object runs | `crates/animation/src/states.rs` |
| `behaviour` | `.bbehaviour` | a behaviour tree an object runs in play mode | `crates/behaviour` (catalog, compiler and runner); play in `crates/engine/src/behaviour.rs` |

## Model

A graph is nodes joined by links. Each node kind has typed input and output pins, and may have
settings (values that are not pins, such as a key name). An input without a link uses the value
stored on the node, or its default.

Pin types: **Flow** (the order of actions in visual scripts), **Number**, **Vector**, **Color**,
**True/False**, and **Number or Vector** for math nodes, which take their type from what is
linked. A number can feed a vector or colour input (all three parts get it). Vectors and colours
convert into each other. A vector cannot feed a number input: use Split Vector or Vector Length.

A math node's Number or Vector output gives what its inputs make it, and the editor shows it so (its
colour and name): a vector when one of its number-or-vector inputs is a vector, linked or typed in;
else, in visual scripts, a whole number when every number input is whole (Sine and Square Root give
a number even then); else a number. A link is checked by that type, so a vector cannot go into a
number input through Add, and a new link that would turn an output further on into one is refused.
A file saved with such a link still opens; its compiler names the node to mend. `graph.get` gives
the same types as `outputTypes`.

The model keeps every graph valid:
- A link joins an output to a compatible input on another node.
- A data input has at most one link, and so does a flow output. A new link replaces the old one.
- There are no loops.
- Some kinds, such as Material Output, appear only once.

What can only be known when compiling (a math node that turns out to be a vector feeding a number
input) is reported as a problem on that node. The editor lists problems under the canvas, and
`graph.get` returns them.

### Node kinds as data

Each node kind is described as data (`NodeDef` in `crates/graph`): its pins (name, type, default),
its settings (`SettingDef`: a type with its default, and for an editor the range a number keeps to,
the unit it is shown in, and the extensions of the files a text setting names), its category and
search words (the Add Node search finds them), how its pins follow its settings (`variant`), and a
version with an upgrade step. A node keeps the version of its kind it was made at; opening a graph
runs the kind's upgrade on older nodes, and a node newer than the engine knows is refused. The
compile step stays code, per domain.

A domain's catalog is its own kinds plus those modules register into it while the engine starts
(`bayleaf_graph::register` with a `KindSet`: the domain, the owning module, the kinds and the
domain's `KindStep` that compiles them; `registered` gives the catalog with them). Plugins register
theirs while a project's plugins load (`bayleaf_plugin_api::nodes::register`, through
`bayleaf_graph::replace`, so a plugin read again brings its kinds as they are now), named after the
plugin (`example.spinner.pulse`, `docs/plugins.md`). The
Splines module's Point on Spline and Spline Length come this way. A kind's id may not clash with
the domain's or another module's. When the project turns a module off, its kinds are not offered,
`graph.node.add` refuses them, and nodes of them already in a graph are kept and reported as
problems (as components of a module that is off are) until it is on again. `check_kinds` runs the
checks every kind passes (it is described well, a node of it saves and reads back, and hostile values
are refused or kept valid); the engine runs them, and compiles each kind alone, over every domain's
catalog with the modules' kinds in it.

## Files

Pretty JSON:

```json
{
  "format": "bayleaf.graph",
  "version": 3,
  "domain": "material",
  "nodes": [
    { "id": 1, "kind": "output", "position": [360, 40], "values": { "roughness": 0.3 } },
    { "id": 2, "kind": "color", "position": [40, 40], "values": { "color": [0.9, 0.2, 0.1] } }
  ],
  "links": [ { "from": { "node": 2, "pin": "color" }, "to": { "node": 1, "pin": "baseColor" } } ]
}
```

Limits: 2000 nodes, 8000 links, text values of 256 characters.

A graph may also have `comments`: boxes on the canvas with a note, drawn behind the nodes. They do
not change what the graph compiles to. Each has an `id`, `text` (at most 2000 characters), a
`position` (its top-left corner) and a `size` of at least 120 × 60. A graph without comments leaves
the field out. Limit: 500 comments.

A visual script may also have `variables`: each with a `name`, a `type` (`number`, `wholeNumber`, `vector`,
`trueFalse`, `text`, `object`, `color`, or since graph version 11 a file type: `prefab`, `sound`,
`material` or `data`) and a `start` value that fits the type (text of at most 256 characters; `null`
for an object; for a file type the path of a file of that kind in the project, at most 512 bytes, or
`""` for none). A graph without them leaves the field out.
Limit: 256 variables. Version 1 files, which have no variables, still open.

A visual script may also have a `menu`: where Add Component lists it, folders then its name
(`Light/Flicker`, 1 to 4 parts); without it the script is under Scripts. Version 2 files kept it in a
Menu Path node; opening one moves the node's path into `menu`.

## Materials

A mesh uses a material when its `material` field names a `.bmaterial` file, relative to the project folder (or, for a scene outside any project, the scene's
folder). In the Inspector, pick it from the Mesh card's Material list, or drag a `.bmaterial` from the
Project panel onto that list. The **Object Color** node reads
the mesh's colour, so one material can be tinted per object. A material whose opacity is linked, or
set below 1, is drawn as transparent. Materials that use **Time** animate in the scene view.

A sprite uses one the same way, by its Sprite card's Material (`sprite.material`): the same compiled
`surface` runs in the 2D path's sprite shader (`crates/render2d/src/shaders/sprite_material.wgsl`),
and what both shaders compile against is in `crates/render/src/shaders/material.wgsl`. There
**Object Color** reads the sprite's colour times its image, **Texture Coordinates** run across the
sprite, and the base colour takes the light of 2D lights as a plain sprite's colour does, with the
emission added; metallic and roughness do nothing, and Custom Lighting Output shows its colour as
it is. **Main Light**, **Other Lights**, **All Lights**, **Each Light Sum**, **Ambient Light** and **Lit Surface** read 3D lights, which
sprites do not take: a sprite whose material uses them is drawn without it, and the Inspector and
`scene.render` say why.
The **Image** node reads a PNG or JPEG file (relative to the project folder) by the surface's texture
coordinates; **Texture Coordinates** gives them as a vector, to scale or move them: its **Set** is the
model's **First** set (the default) or its **Second** (the first again on a model without one; a
still shape reading the second is not lit by a light map, which takes it). A material may
use up to 4 images. Its **Wrap** says what lies past 0 and 1: the image again (**Repeat**, the
default), its edge pixels (**Clamp**: a colour table read at u = 0 or 1 keeps its own end, where
Repeat blends in the other end) or the image mirrored (**Mirror**). Its **Filter** blends between
pixels (**Linear**, the default) or takes the nearest one (**Nearest**: hard steps, no smoothing up
close or far away, for colour tables and pixel art). Nodes made before graph version 18 have neither
and read as Repeat and Linear, as they did.

How samplers are bounded: the six ways to read an image (three wraps by two filters) are six fixed
samplers, made once and bound in every image group (group 2: Repeat and Linear is the group's own
sampler at binding 4, which an image's sharp import setting can make nearest; the other five are at
bindings 7 to 11). A material's shader declares only those its Image nodes use. A texture slot is an
image and the way it is read, so each slot is read through one sampler: an image read two ways takes
two of the 4 slots. OpenGL and WebGL 2 count each texture and sampler read together as one of their
16 texture units, so the units a material uses stay at most its 4 slots, as before; the samplers
add five to the fragment stage's count of samplers, well inside the 16 every backend allows.

**Value to Color** gives a colour with alpha for a value from 0 to 1, along its **Color Stops**
(1 to 16, each a position from 0 to 1 and a colour with alpha): below the first stop its colour,
above the last the last one's. **Interpolation** says how it goes from one stop to the next:
**Linear** evenly, **Smooth** easing in and out, **Constant** keeping each stop's colour up to the
next one (hard bands). The stops are the material's values, so moving or recolouring one needs no new
shader; adding or removing one, or changing Interpolation, does. In files and commands the stops are
`stops`, `[{"position": 0.4, "color": [r, g, b, a]}, ...]` in any order (the compiler takes them in
order of position, equal ones in the order given), and `interpolation` is `"Linear"`, `"Constant"`
or `"Smooth"`; graph version 18 added them. On its node the stops show as a bar of the colours, with
a marker under it for each stop and the chosen stop's position, colour, Remove and Add under that;
the Inspector shows the same, larger (see Using the editor).

The Material Output's **Normal** turns the surface the way a normal map says, in the surface's own
frame: x along its texture's right, y up it, z out of it (`[0, 0, 1]`, the default, is flat). The
**Normal Map** node gives it from a normal map's colour, read by an Image whose import settings read
it as plain numbers, with a Strength (above 1 tilts more, 0 is flat). Left unlinked and unset, the
surface keeps its own normal. Meshes are lit along the turned normal; a sprite with the material
takes the light of 2D lights by it, as a sprite's own normal map turns it (the frame comes from how
the surface and its texture coordinates change across the screen, so no tangents are stored).
Right and up are those of the texture coordinates the map is read with: an Image that Texture
Coordinates with Set at Second leads to bends the surface along the second set, and an image
property that takes the model's own map along the set that map reads. Normal maps read with
different sets each keep their own direction when blended.

**Local Position** is where the pixel is in the object's own space, from its origin and before its
rotation and scale, so a pattern made from it stays on the object as it moves, turns and grows;
**Object Position**, **Object Rotation** (degrees about X, Y and Z, as the Transform gives them) and
**Object Scale** read the object itself (on a sprite, Object Scale is its width and height in the
world).

Patterns are made from a position (the surface's place in the world unless one is linked) or texture
coordinates: **Checker**, **Noise**, **Fractal Noise** (noise in layers: Smooth, Ridged or Billowy, with
Detail, Roughness and Lacunarity), **Voronoi** (cells round scattered points: Distance, Edge and a
Cell Value, with Randomness), **Waves** (Bands or Rings, with Distortion), **Gradient** (Linear,
Quadratic, or Spherical and Radial round the middle of texture coordinates) and **Random** (white
noise, as a number and a colour). **Edge Glow** is bright where the surface turns away from the eye.

For a stylised look (cel shading, say), **Main Light** gives the main light at the point (the
direction towards it, its colour, and how much of it the shadows let through), **Other Lights** the
light the others give, added up (smoothly: each one's colour times N·L and its falloff, past its
shadow), **All Lights** the same for every light, the main one included, with its Strength (its
brightness as one number, to cut into bands), **Ambient Light** the light from all around that the
engine's own lighting gives a matte surface there facing its normal (the sky's light, brighter from
above, or the image of the surroundings'; inside a Baked Light Area the light baked there, which
knows what walls and roofs hide; on a still shape with a light map its own texels), with its
Strength, and **View Direction** and **Screen Position** where
the point is seen from. **Dot Product**, **Normalize**, **Step**, **Smooth Step**, **Posterize** (flat bands),
**Remap**, **Power**, **Square Root**, **Vector Length**, **Clamp 0 to 1**, **Lerp** (from A to B by a factor),
**Inverse Lerp** (where a value lies from A to B, 0 to 1), **Split Vector** and
**Make Vector** shape them; **Value to Color** turns the light's angle into bands of chosen
colours, and an **Image** read at a computed coordinate (with Wrap Clamp, and Filter Nearest for hard
bands) does the same from a picture. A **Custom Lighting Output** in place of the
Material Output shows its colour as it is: the graph does the lighting. A colour times Ambient
Light is that colour as the engine's lighting shows it in the shade, so a shadow band made so is
dark in a closed tunnel and bright under the open sky, where a fixed shadow colour is as bright in
both. Ambient Light is the same for every light, so it cannot lead into an Each Light Output (the
compiler says so on the node); add it to the Each Light Sum instead. The screen's ambient
occlusion darkens the share of the colour that Ambient Light gives, as it darkens the engine's own
light from all around: the shader works the colour out a second time with Ambient Light at zero (in
the pass the screen effects read, and only for a material that reads it), and what that takes away
is what occlusion may darken.

**Lit Surface** lights a surface as the engine does with a Material Output, from its **Base Color**,
**Metallic**, **Roughness**, **Emission** and **Occlusion** (which darkens only the light from all
around), to work on in a Custom Lighting Output: its **Color** (the light from all around, each
light with its shadow, the reflections of the surroundings, and the emission added), the light it
sends back evenly (**Diffuse**) and the light it mirrors (**Specular**) apart, and **Strength**: how
bright the light reaching it is, as one number (what a white matte surface there would show), to
cut into bands. Its Color alone, with a flat Normal, is the surface as the Material Output draws it
(fog is the output's). It runs the engine's own lighting in the material (`bl_lit_surface` in
`crates/render3d/src/shaders/mesh.wgsl`, the function the mesh shader's own lighting is), so it
costs as much as that lighting again; it cannot lead into an Each Light Output. Sprites take 2D
lights only: on them it gives its Base Color unlit.

The Custom Lighting Output has a **Normal**, as the Material Output has: linked or set (a Normal
Map node's), it turns the surface before anything else reads which way it faces, so **Main Light**,
**Other Lights**, **All Lights**, **Ambient Light**, This Light's **N·L** in an Each Light Output,
Lit Surface and the **Normal** node all follow its bumps, and a toon material bands a normal-mapped
surface. The normal is one for the surface, at the output, rather than an input of Lit Surface:
the light nodes and every Lit Surface then read the same bent normal, and a toon graph made of the
light nodes alone can bend it too. The compiler makes what leads into it a function of its own,
`bl_surface_normal(s)`, which the shader runs before the lights; so it reads the surface unbent and
no light (a Lights node or Lit Surface there is refused, naming the node), and its images are the
material's (the same slots). Shadows still test the shape's own normal. Either output has an outline
option (Outline Width in world units, up to 1, and Outline Color), and Outline Around says what it
goes round:

- **Visible Edges** (the default): the shape's back faces, grown along the mean of the normals at
  each corner, draw a rim round the edges the camera sees, also where the shape passes in front of
  itself. Where another shape cuts it (a cube standing half in the floor), the grown faces are
  inside that shape, and the outline stops there.
- **Visible Part**: a band round the part of the shape that shows on screen, so it also runs along
  the floor where the shape enters it and along the edge of anything in front of it. The shapes are
  drawn into a mask (only their pixels the scene's depth lets through), and a pass after the scene
  paints the band on the pixels just outside the mask, over what is there, at the outline's width
  seen at that distance (up to 24 pixels), leaving the shape's own pixels as they are.
- **Whole Shape**: the same band round all of the shape, also the parts others hide (and those
  inside the floor), shown over what stands in front: an outline seen through walls.

The band modes outline the outer edge only (not where the shape passes in front of itself), cost
three full-screen passes in frames that have them, and do not follow an Opacity cutoff's holes.

To band or colour each light on its own, a material describes how one light becomes colour with
an **Each Light Output**: what leads into it is run again for every light that reaches the pixel
(the main light, the other lights of every point, and those of the point's cluster), and an **Each
Light Sum** in the rest of the graph reads what it gave, added up (and its Strength), for either
output. There **This Light** gives the light in turn: **N·L** (how much the surface faces it, −1 to
1, before any clamping), its **Falloff** with distance and cone (0 to 1, 1 for a sun), its
**Shadow** (1 lit, 0 in shadow), its **Color** (colour times intensity), the **Direction** towards
it, and **Main Light** (1 for the main light, 0 for the others). A Step on N·L times the light's
colour gives each point light a hard band in its own colour, and One Minus Main Light leaves the
main light to the Main Light node. The compiler turns that part into a WGSL function,
`bl_each_light(s, light)`, which the mesh shader's light loop calls once for each light, so it takes
every light the engine's own lighting takes, past the first 8 too. The part may read the pixel
(Normal, View Direction, positions, Object Color, Time, numbers, and the math and pattern nodes) and
This Light, but not images (they are read once a pixel, outside the loop) or the other Lights nodes;
This Light works only there. Either way round, the compiler refuses the graph and names the node,
as it does an Each Light Output that no Each Light Sum reads and an Each Light Sum without one. The
3D path only: sprites take 2D lights.

All Lights, This Light and Main Light take the shadows the engine draws: the sun's cascades, and
the shadow maps of the spot and point lights that cast shadows; lights past the first 8 (those
of the clusters) cast none, as in the engine's own lighting.

`examples/demo/materials/toon.bmaterial` puts them together: the main light in three bands that
run, as the surface turns away from it or into its shadow, down to the object's colour times Ambient
Light (so its shade is dark where little light comes from around), every other light in three bands
of its own colour through an Each Light Output, and an outline.

While a material is open in the graph editor, the scene view shows its unsaved changes, and a
preview in the canvas corner shows it on a sphere (Hide puts it away; Show Preview in the toolbar
brings it back). A material
that does not load or compile is reported in the Inspector, and `scene.render` lists it in
`warnings`. Its meshes are drawn with their own colour, metallic and roughness.

### Material properties

One material can serve many objects that each want their own colours and maps. A material graph
declares **properties**: values that each object, and each material variant, may set in place of
the material's own. A property has a name (letters, digits and `_`), a type and a default:

- **Number**, with an optional range the Inspector's slider keeps to (and Overridable, which lets a
  typed value past it);
- **Vector** (three numbers) and **Color** (three numbers from 0 to 1);
- **Image** (a PNG or JPEG of the project). An image property may take its image **from the model**:
  its Base Color, Normal, Roughness/Metallic or Emission map, from the material of the model part
  being drawn. One material on several imported models then shows each model's own maps with no
  setup, and each part of a model with several materials shows its own part's. Where the model has
  no such map the property's default is used, and without one a neutral image: white for Base Color
  and Roughness/Metallic, a flat normal (`[0.5, 0.5, 1]`) for Normal and black for Emission. An
  object's own image, or a variant's, goes before the model's map; an own value of `""` asks for the
  neutral image. Read at the surface's texture coordinates (nothing linked into its UV), the
  model's map reads them as the model's own material does: the second set when the map names it,
  moved, turned and scaled by the model's texture transform (`KHR_texture_transform`) when that
  moves the set (`bl_model_uv` in `material.wgsl`). The material's other images read the first set
  as it is. **Material Graph from Model** (`scene.mesh.materialGraph`) builds the same into the
  graph: each image's Texture Coordinates node reads the set the model names, through the nodes
  that move it.

The **Property** node reads one, by its **Name**; its output follows the property's type (a number,
a vector, a colour, or for an image a colour and alpha read at the surface's texture coordinates,
or at the UV linked in, with the Image node's Wrap and Filter). The graph editor's side panel lists
the properties: their name, type, default (an image's From Model and the default used without
one), a number's range, **Get**, which places a Property node reading it, and **Remove**, after
which its nodes are marked until a property takes the name again. Changing a property's type makes
its nodes follow, and drops links that no longer fit.

How they reach the GPU: a number, vector or colour property takes one slot of the material's
values (the uniform array numbers and colours already use, at most 64 slots), so an object's own
value is a copy of the compiled material with that slot changed and needs no new shader or pipeline.
Objects that set the same values share one set of values and still draw together (instancing and
merged shapes group by the shader and the values); objects with different values draw in their own
draws with the same shader. An image property takes a texture slot (one for each way its nodes read
it, Wrap by Filter) and its image is chosen for each draw, so the shader is shared too; image
properties count towards the material's 4 images, and a graph needing a fifth is refused (OpenGL
and WebGL 2 stay within their 16 texture units, as before). Image properties are not read inside
an Each Light Output's part, as images are not.

A Mesh keeps its own values in `materialValues` (`{"tint": [1, 0, 0], "baseMap": "wood.png"}`, scene
version 84); the Mesh card shows each property of its material under **Material Properties**,
muted where it takes the material's value, with **Reset** where the object has its own. A prefab
copy that sets its own values keeps them as an override of its Mesh, as any other field. A value
for a property the material no longer declares, or of another type, is kept but not used, and
`scene.mesh.materialProperties` lists it under `unused`. Changing the material graph changes every
object that uses it, as before.

**Material variants.** A `.bmaterial` file may instead be a variant: it names a **base** material
(relative to the project folder, inside it) and gives values of its own, so "Wood" and "Metal" are
one graph with two sets of values:

```json
{ "format": "bayleaf.materialVariant", "version": 1, "base": "materials/toon.bmaterial",
  "values": { "tint": [0.55, 0.35, 0.2], "baseMap": "textures/wood.png" } }
```

A variant is used anywhere a material is (a mesh's or a sprite's Material) and draws with its base's
shader. Its base may itself be a variant: the values of the variant nearest the object win. A
variant made from itself, or a chain more than 8 deep, is refused with a message saying so, and the
objects using it draw as without a material. A variant shows in the Inspector, not as a graph (a
click on it, or Open in Graph Editor): its Base, Open Base, and the base's properties with the
variant's values over the base's, each with Reset. A value kept from before the base changed (it no
longer declares that property, or as another type; `unused` in `material.variant.get`) is said there
with Remove; a mesh's own values are said the same way on its card. A double-click on a variant in the Project panel,
or Enter on it, selects its base there instead (its own base, when that is a variant too): the
base's folder opens with it in view and the keyboard on it, the Inspector shows it, and a
double-click on it opens its graph. A base that is missing or outside the project is said in the
status bar, and the variant stays selected; `material.variant.get` gives an agent the base. Create
Material Variant, in a material's menu in the Project panel, makes one beside it.

| Command | Params | Undo |
|---|---|---|
| `graph.property.add` (material) | `{name, type, shape?, default?, fromModel?}`: `type` is `number`, `vector`, `color` or `image`; `fromModel` is `baseColor`, `normal`, `metallicRoughness` or `emission` | yes |
| `graph.property.set` (material) | `{name, rename?, type?, default?, inspector?, fromModel?}`; `inspector` takes `label`, `hint`, `range`, `slider` and `overridable`; `fromModel: null` stops taking the model's map | yes |
| `graph.property.remove` (material) | `{name}` | yes |
| `scene.mesh.materialProperties` | `{id}`: the mesh's material's properties, `{material, properties: [{name, type, default, value, set, fromModel?, range?}], unused}` | no |
| `scene.component.set` | `{id, component: "mesh", value}` with `materialValues`, as any field | yes |
| `asset.create` | `{kind: "materialVariant", folder, name, base}` | no |
| `material.variant.get` | `{path}`: `{base, bases, values, properties, unused}`, `bases` the chain of bases nearest first | no |
| `material.variant.set` | `{path, base?, name?, value?}`: a new base, or a value (`null` gives back the base's); a change that would make the variant its own base is refused and the file left as it was | yes: written to the file at once, and undo puts the file back (none in play mode, or for a change that leaves the file as it was) |

## Animation states

Animation states (`.banim`, domain `animation`) say what a model plays and when it changes: **State**
nodes, each named and playing the **Motion** linked into it (at rest when none is), and
**Transition** nodes from one state (From; left empty, from any other) to another (To) while their
When input is true, fading over Fade seconds (0 to 60). Transitions are tried in the order they were
placed; one from any state never goes to the state already playing, and only one is taken a step.
**Start State** names where the object starts (the first state without one).

Motions come from **Clip** (one of the model's clips by name, at a speed from 0 to 10, Loop or
Once), **Mix** (A and B by where By lies from At A to At B, both in step; a Mix linked into A or B
mixes more), **Mix on a Plane** (Motion 1 to 8, each at its point of a plane, by where X and Y
lie among the points; graph version 13 keeps the points as `points`, `[[x, y], ...]`, which the
editor's panel beside the graph sets while the node is selected; see `docs/animation.md`) and
**Layer** (Top over Base on the joint named Joint and every joint under it, by Weight). A motion's
number (By, X, Y, Weight) is typed in or comes from a **Number Parameter**.
Conditions come from **True/False Parameter**, **Trigger Parameter** (true once a script triggers
it, until a transition it lets through uses it up), **Compare** (Greater, Less, At Least, At Most,
Equal, Not Equal, of numbers typed in or from a Number Parameter or **Time in State**: its Seconds,
and Runs, the times the state's motion has played through) and **And**, **Or** and **Not**. A
parameter's name holds one kind: the same name as a number and as a trigger is a problem.

Motion pins (**Motion**) link only to motion inputs. The compiler (`crates/animation/src/states.rs`)
names what is wrong on its node: a state or transition naming no state, two states of one name, a Mix
or Layer missing a motion, a Mix on a Plane with none, a clip node without a clip. A Model Animation component names the file in
its States field; in play mode the object then runs it, and `animation.get` (its `state`) and `animation.state.set`
read and change its state (see `docs/animation.md`). `cargo test -p bayleaf-animation` builds a graph
with every node kind and runs it.

## Behaviour trees

A behaviour tree (`.bbehaviour`, domain `behaviour`) decides what an object does. An object runs one
with a **Behaviour Tree** component (Add Component, Gameplay): Tree names the file and Rate how many
times a second it decides (1 to 240; 0 every step). It runs in play mode only, and starts again each
play.

**The tree.** Each tree node has a Parent input; a node's Children (or Child) output links to the nodes
under it. A node has one parent and its children run in their order on the canvas, top to bottom (then
left to right). **Root** is where the tree starts and takes one child; a Root with none is a problem,
since the tree would do nothing. Each time the tree decides (a tick), the nodes it reaches give
Running, Succeeded or Failed; a node still running is carried on from where it was at the next tick.

- *Flow*: **Sequence** runs its children in turn until one fails; **Selector** until one succeeds;
  **Parallel** runs them all at once and succeeds when all do (or, with Succeeds When One, when the
  first does), failing as soon as it can no longer succeed; **Random Choice** runs one child chosen at random;
  **Weighted Choice** chooses by the weights typed in (`3, 1, 1`, one per child in order).
- *Decorators* take one child: **Invert** swaps success and failure; **Repeat** runs its child Times
  times (0: for ever), at most once a tick, and fails when the child does; **Retry** runs it again
  after a failure, up to Tries times; **Cooldown** fails for Seconds after its child finished;
  **Time Limit** fails its child after Seconds; **Run Once** runs its child once a play and then
  gives what it gave; **Condition** runs its child while When is true and fails otherwise. Its Stops
  setting says what a change of When stops: This Branch (its own child, when When turns false), Lower
  Branches (under a Selector: the branches after it, when When turns true, so it takes over), Both or
  Nothing (it is checked only when the tree comes to it).
- *Tasks*: **Wait** (Seconds, plus up to Random Extra); **Move To** walks to an object (Target) or
  a place (Position) at Speed and succeeds within Arrive Within; it fails when the target goes. On
  navigation ground (a build with navigation, the module on, and a Navigation Area in the scene,
  baked or baked by play) it follows a path around walls: an object with a Navigation Agent is taken
  by its agent, at Move To's Speed, going around other agents and across Navigation Links; any other
  object walks the path's corners itself (it does not cross links). It finds a new way when the
  target has moved a quarter of the distance left (at least half a unit). Without navigation ground,
  on flat 2D ground, when there is no way, and for the last stretch after the path ends, it goes
  straight. An object with a Character walks (gravity and collisions as when a script walks it), any
  other object moves; it turns to face the way it goes. **Look At** turns the object about up to face
  a target or place at Turn Speed degrees a second (0: at once). **Play Animation** plays a clip of the object's model or goes to a state of its
  animation states, with a fade; **Play Sound** plays the object's Audio Source or a Sound File from
  it (or the sound a value linked into Sound Value holds), heard by trees within Heard Within; **Set
  Value** sets a tree value; **Send Event** sends a message (Event, with a number) to an object's
  scripts, heard within Heard Within when that is above 0; **Spawn** places a prefab (or the one a
  value linked into Prefab Value holds; it fails when that is empty) and keeps the new object in a
  value; **Run Function** asks the object's
  scripts to run a function (typed, or chosen from the list beside it: the functions a tree can
  call that the scripts on the objects running this tree declare, every project script's when none
  does; `graph.functions` with `object` gives agents the same): a visual script's function of that name, or a Rust script's answer to the
  message `call:` and the name. A visual script's function takes its inputs from the tree values of
  the same names (as the tree holds them when it calls; one the tree lacks is zero or none) and keeps
  what it gives back in the tree values named as its outputs (text, files, lists and maps too: a list
  or map is copied into one the script keeps under `tree:` and the input's name, and what it gives
  back is copied into the tree); a function with a map by keys other than text does not answer. A
  Rust script reads and sets the tree's values itself, lists and maps included, and a visual script
  can too, with Tree Value, Set Tree Value and Finish Tree Task (below). What a script sets or finishes while the tree calls it counts at once, so the
  nodes after Run Function see it in the same tick. With Finishes At Once it succeeds then; with When
  the Script Says it runs until a script calls `finish_tree_task` (Rust), `tree_finish` (the ABI) or an
  agent `behaviour.finish`.
  A script it calls (or one a Send Event reaches) that loads a scene in the playing scene's place stops
  the tree at once: nothing after the call runs in the new scene, where every tree starts over.
- *Senses*: **Sight** finds the nearest object it Looks For (by Tag, Name or Component, Named) within
  Range and Cone Angle in front of the object, from Eye Height, with nothing between: when physics
  runs, a ray from the eye stops at walls (any collider); without physics there are no walls. It
  looks at every object of the scene, with or without a collider. **Hearing** hears the latest sound or event within Range since
  the tree last listened, however long ago that was at a slow Rate, up to the latest 1024 (Listens
  For an event's name, or empty for any; a sound carries as far as its Heard Within, a script's
  sound from an object as far as its Audio Source's range, else 20). Both give Found, the object and
  where; Keep Seen In (Keep Heard In) and Keep Place In keep them in tree values.
- *Values*: **Tree Value**, **This Object**, **Find Object** (the nearest by tag, name or component),
  **Position Of**, **Distance**, **Compare**, **Compare Text** (Same, Not Same, Contains, Starts With,
  Ends With; Case: Matters or Ignored), **And**, **Or**, **Not** feed the inputs above.
- *Lists* work on a list tree value they name, their Value and items of the list's type: **Add to
  List** adds Value at the end; **Remove from List** takes out the item at Index; **Remove Value from
  List** takes out the first item equal to Value; **Clear List** takes out every item. These are
  tasks: the two Removes fail when there is nothing to take out, and Add to List when the list is
  full (1,024 items). **List Item** gives the item at Index and Found; **List Length** its number of
  items; **List Contains** whether Value is in it and at which Index (-1: not). Numbers and vectors
  count as equal when they differ by less than a millionth of their size.
- *Maps* work on a map tree value they name, by text Key, their Value of the map's type: **Set Map
  Value** keeps Value under Key, in place of what it held there; **Remove from Map** takes Key out;
  **Clear Map** takes every key out. These are tasks: Remove from Map fails when the map has no such
  key, and Set Map Value when a new key would pass 1,024. **Map Value** gives the value under Key
  and Found (whether the map holds one); **Map Count** its number of keys; **Map Keys** its keys in
  order as a list of text, for a list value or the list nodes.

**Tree values** are the graph's variables, kept per object: a number, whole number, true/false,
vector, object, text (up to 1024 bytes) or file (a prefab, sound, material or data file of the
project by its path, or none) each, or a list of one of those, or a map of them by text keys (keys
up to 1024 bytes, at most 1,024 of them). The tree's panel (left of the canvas) adds, renames and
removes them, changes their type and kind (one value, a list or a map) with the button by the name,
edits where they start (a list's items, a map's keys and values, a file chosen from the project's
files of its kind) and places their nodes (a list's or map's from Place Node); renaming one renames it on its
nodes and in the Keep settings. A value's nodes follow its type. Scripts read them (`tree_number`,
`tree_vector`, `tree_object`, `tree_text`, `tree_list_len`, `tree_list_get`, `tree_map_count`,
`tree_map_key`, `tree_map_get`; Rust: `Object::tree_number`, `Object::tree_text`,
`Object::tree_list`, `Object::tree_map`…) and set them (`tree_set_*`, `tree_list_put`,
`tree_list_remove`, `tree_list_clear`, `tree_map_put`, `tree_map_remove`, `tree_map_clear`; Rust:
`Object::set_tree_number`, `Object::tree_list_add`, `Object::tree_map_set`…) as of the last step
(`docs/script-abi.md`). A list or map changes in place: the tree copies it only when another value
shares it, and scripts get a new copy only after it changed.

**Watching it run.** While playing, the tree's panel shows the objects running the open file, the
chosen one's values now, and the canvas marks each node it reached: Running (a thick outline), or
what it gave the last time it ran (Succeeded, Failed), in words under the node and in its name for
screen readers. The Inspector's Behaviour Tree card shows the selected object's own values while it
plays. Agents read the same with `behaviour.get {id?}` (with each value's type) and change it with
`behaviour.value.set {id, name, value}` (text or a file's path as a string, a list as an array of
its items) and `behaviour.finish {id, succeeded}` (play mode only).
A tree that does not compile says why in the console when play starts, and its problems show on its
nodes in the Graph panel. `cargo test -p bayleaf-behaviour` builds a tree with every node kind and
runs it.

## Visual scripts

Add a `.bscript` file to an object like any script (Inspector, Add Component, Scripts). It runs like
a `.wasm` script: same limits, same console, same hot reload when the file is saved during play.

- **On Init** runs once when the object is ready. When play starts (or a prefab is placed), every
  script loads first, then every script runs On Init, then every script runs On Start, so On Init
  and On Start see all the others whatever the hierarchy order.
- **On Start** and **On Update** begin chains of actions joined by flow links. On Update's
  **Step Seconds** output is the step length.
- **Branch** continues with True or False.
- **Properties** are values the Inspector shows per object. The script declares each in its panel
  with a name, a type (number, whole number, true/false, vector, colour, text or object) and a
  default (graph version 5; older scripts' Property nodes move their defaults there when opened).
  A **Property** node reads one (for an object property, the object of the scene chosen per object,
  from a list or by dragging it from the hierarchy; Found is false while none is chosen; the name is
  looked for first under the script's object, then in its prefab copy, then in the whole scene, so
  each copy of a prefab points at its own objects), and a
  **Set Property** node sets it on this object for the rest of play. Each is one node for every
  type: its Value takes the type of the property it names.
- **Negate** turns the sign of a number, a whole number or a vector. **Power** raises a number, a whole
  number (staying whole) or each part of a vector; **Square Root** takes the root of a number or of each
  part (0 below 0); **Vector Length** says how long a vector is, and **Normalize** gives its
  direction at length 1 (a vector of length 0 stays 0), so a move made of two keys is as fast
  diagonally as straight. **Lerp** goes from A (factor 0) to B (factor 1) on a straight line, for
  numbers or each part of vectors, and **Inverse Lerp** says where a value lies from A to B (0 when
  they are equal). **Value to Color** gives a colour and an alpha for a value along its colour stops,
  as the material node of that name does (same settings, same colours; see Materials), say for a
  health bar's colour. Get Component and Set Component Values read and set another script's number,
  whole-number, true/false, vector and colour properties as pins of those types.
- **Set Variable** keeps a value under a name and **Variable** reads it: one node for every type,
  whose Value takes the type of the variable it names (a number, whole number, true/false, vector,
  colour, text or object). Text keeps up to 1024 bytes (longer text is cut at a character); an object
  variable's Variable also says Found: false before it is set and once the object is gone (unlike other
  object values it lasts from step to step). Choosing another variable on the node, or giving the
  variable another type, changes the pin and drops the links that no longer fit; the node stays.
  Before graph version 9 each type had nodes of its own (Vector Variable, Set Whole Number Property,
  …); opening such a script turns them into these, and the node search still finds them by those
  names. Each script on each object has
  its own variables. A variable declared in the script's Variables panel starts at its **Starts at**
  value; one only named on nodes starts at 0 (0, 0, 0 for a vector, false for true/false, empty text,
  white for a colour). An object variable always starts as none.
- **File types.** A variable or property may hold a file of the project by its path: a **Prefab**,
  **Sound**, **Material** or **Data File**. The panel's Starts at (or Default) and the Inspector
  offer the project's files of that kind, and take one dragged from the Project panel; nodes read the
  value as text, so it goes into a file input such as Spawn's or Play Sound's. A list holds files too;
  a map's keys are never files.
- **Action** gives an input action's value by its kind (a trigger 1 in the step it goes down, held 1
  while down, value how far it is pressed) and whether it is down; **On Action Pressed** runs once
  when it goes down. Name it `Jump` for the active map or `Player/Jump`; only the active map's
  actions read. **Set Input Map** makes another map active, in the project's Input Map or this
  object's own. Prefer actions to keys, so players can rebind them.
- **On Key Pressed** runs once when its key goes down; **On Timer** runs every given number of
  seconds of play.
- **Walk**, **Jump** and **On Ground** steer an object with a Character: it walks at the given velocity
  until changed, climbs steps and gentle slopes, slides along walls, and jumps from the ground.
- **Add Impulse**, **Set Velocity** and **Velocity** move physics bodies. **On Trigger Entered** and
  **On Trigger Left** run when another collider comes into or leaves a trigger (this object's, or one
  this object moves through), and **On Collision Started** and **On Collision Ended** when colliders
  start and stop touching; each gives the Other Object. (They are the `triggerEnter`,
  `triggerExit`, `collision` and `collisionEnd` messages, which On Message also takes.)
- **Game Value** reads a number the game keeps under a name; **Set Game Value** and **Change Game
  Value** write it, and every script sees it. Scope picks whose: Game, Player (the object named in
  Player, else the first player; a name that finds no player reads nothing and writes nowhere), This
  Object (the script's own object, when it has Player Control), or Saved (kept in the project from one
  play to the next, such as a best score). The state is empty when play starts (saved values aside):
  Value is 0 and Is Set is false until something sets it, and Change Game Value counts a name not set
  yet as 0. **End Game** ends the game won or lost;
  only the first ending counts, and every script then gets the message `gameWon` or `gameLost`.
- **Play Particles**, **Stop Particles** and **Burst Particles** (Count) drive a Particle Emitter.
- **Cast Ray** sends a ray and gives whether it hit another object's shape or sprite, how far, and where.
  With a Radius above 0 it moves a ball along the ray instead (2D colliders meet it as a circle):
  Hit Distance is how far the ball's centre went, Hit Point where it touched.
- **Interface** nodes work on an object's Interface (`docs/interface.md`): **On Interface Pressed**
  and **On Interface Changed** run when the player presses a button (or any element with On Click)
  or changes a toggle, slider or text field named in Element; **On Message** hears an element's own
  On Click message; **Set Interface Value** and **Show Interface**
  change an element (Show Interface with no Element shows or hides it all); **Add Interface
  Element** builds the interface while playing, adding an element of a kind or a part from a `.bui`
  file, named by its Name input, into the element named in Into; **Remove Interface Element** takes
  one away. **Interface Value** reads an element as it shows (Found says whether there is one).
  Both value nodes have a Type, Number or Text: a toggle's state, a slider's number or a progress
  bar's fill, or the text of a text, button or text field. When the element named is in a layout of
  the project, the editor sets Type from its kind, and the pin changes with it (graph version 12;
  older files' Interface Text and Set Interface Text open as these nodes of text, and the Add Node
  search still finds them by those names).
  **On Interface Focused** runs when the keyboard and gamepad focus moves to the element named in
  Element (by the player, a script or a command); **Focus Interface Element** moves it there after
  the step. **Set Interface Style** sets one style property (Property, as style files name it) of an
  element to its Value input over what the files say (an empty Value puts it back), and **Set
  Interface Class** adds the class in Class, takes it off, or makes it the element's only one
  (Change: Add, Remove, Only This), so a selected slot can be marked by a class rule.
- **Gamepad Stick**, **Gamepad Trigger** and **Gamepad Button Held** read the first connected gamepad
  (see `docs/script-abi.md` for the button names). **Vibrate Gamepad** makes it vibrate (Strong and
  Weak, 0 to 1, for Seconds), where **Gamepad Can Vibrate** says it can.
- **Touches** reads the fingers on the game view (Count, and the Position of the one at Index);
  **Gestures** what they did this step: Tapped, Double Tapped, Long Pressed, Swipe (1 left, 2 right,
  3 up, 4 down), Dragging and Drag, Pinch and Turn, and the gesture's Position.
- **Rebind Action** listens for the next input pressed as a binding of its Action (at Slot), for a
  game's controls menu; **Cancel Rebind** stops listening and **Reset Bindings** gives an action (or
  every one, with no Action) the Input Map's bindings again. **Action Bindings** reads an action's
  bindings as players read them (Count, Name of the one at Index), whether it is Listening, and the
  actions Shared With it. What players choose is kept between plays.
- **On Draw** runs each time the Scene view draws, for every object with the script, and **On Draw
  Selected** only while the object is selected; both run in the editor outside play too (without On
  Init or On Start), and what they change of the scene or the game does not happen. **Draw Line**,
  **Draw Ray**, **Draw Arrow**, **Draw Wire Box**, **Draw Wire Sphere**, **Draw Wire Circle**,
  **Draw Point** and **Draw Text** draw for the frame, in world space and their Color, over the Scene
  view and, while playing, the Game view where its Script Drawings toggle is on (`docs/script-abi.md`,
  Drawing). Used in other events (On Update), they show until the next step. A script with a drawing
  event runs each object in its own instance. Each Draw node but Draw Text has a **Line Style**
  setting (`style`), how its lines show where a surface covers them in the Scene view: **Dashed
  When Hidden** (the default: fainter and dashed there), **Solid** (fainter there, never dashed) or
  **Dashed** (always); a point is hollow where its style would dash a line, and text always shows
  whole. No graph format change: a node without the setting, as every node made before it, draws
  Dashed When Hidden.
- **Send Message** sends a message name and a number to the scripts of the first object with the
  given name, or of every object when no name is given. **On Message** runs when a message with its
  name arrives; its Value output is the number. Messages arrive after the step. A message sent
  while handling one arrives a step later.
- **Object** pins (diamonds) carry an object of the scene. **This Object** is the script's own;
  **Find Object Named** finds one by name; **Find Object With** finds one that has a component
  (`Point Light`, `Character`), a tag, or runs a script (by its name), with Index 0 for the first in
  hierarchy order; **Count Objects With** counts them; **For Each Object With** runs Each once per
  such object, with the object and its index, then Then. Searches see the scene as the step began and
  ignore case, spaces, `_` and `-`. Found is false when nothing matches. Their Component, Tag or Script is
  picked from a list of components, the project's scripts and the scene's tags, or set by dragging
  a script from the Project panel onto it.
- **Data File** reads a data file (`.bdata`, `docs/script-abi.md`): its File input is the file's
  path (typed, or linked from a text property or other text), and its outputs are the fields of
  the shape chosen in Shape, as the file was saved when play started (the shape's default where it
  sets none). The node keeps the fields in its `fields` setting (`name:type`), which the editor
  keeps in step with the shape; choosing a data file fills Shape with its shape. Lists and maps
  have no pin.
- **Get Component** shows the fields of the component named in Component (Point Light: Color,
  Intensity, Range, Shadows) as outputs, read from the linked object (else this object) as the step
  began; a missing component reads as zeros. **Try Get Component** adds Found. **Set Component
  Values** sets the values of the fields that have a link (the component itself stays), after the step; the others are left unchanged. Changing
  Component changes the pins and drops links to fields the node no longer has. The components are
  Transform, Mesh, Sprite, Camera, the lights, Environment, Rigid Body, Collider, Character, Player
  Control, Game Rules, Joint (its motor and limits) and Camera Picture (On; Refresh as a whole
  number, 0 Every Frame, 1 Every Few Frames, 2 When Asked; Every), with their number, vector, colour and true/false fields. Physics reads
  Rigid Body, Collider and Character when play starts, so Set Component Values refuses them.
  A script is a component too: pick it from the Scripts in the list, or drag it from the Project
  panel onto Component, and its properties become number pins (the node keeps their names in its
  `fields`, so the graph compiles on its own). While the graph is open, the editor updates those
  names when the script's properties change (one undo step; links to dropped properties go away);
  a script that does not build leaves them as they were. Reads see the other script's values as the step
  began; a set reaches it when the step ends.
- **Tree Value** reads a value of an object's behaviour tree, named in Name, of the type chosen in
  Type (Number, Whole Number, True/False, Vector, Object or Text; a file value reads as its path),
  and **Set Tree Value** sets one, after the step. Both work on the linked object, else this
  object; a value the tree lacks reads as zero, none or empty, and setting one is an error in the
  console. **Finish Tree Task** finishes the Run Function task this object's tree waits on (Finishes:
  When the Script Says), as succeeded or failed by Succeeded. While the tree calls the script with
  Run Function, all three count at once, so the tree goes on in the same tick. A tree's lists and
  maps reach a visual script as a Run Function's inputs and outputs (above), not through these
  nodes: Type would then have to say both the shape and what it holds.
- Position Of, Set Position Of, Send Message, Walk, Jump, Add Impulse, Set Velocity and **Destroy
  Object** take an Object input. Unlinked, they use the first object named in Object Name, else
  their own default (this object, or for Send Message every object).
  So do Get Component, Try Get Component, Set Component Values and the other nodes with an Object input:
  with nothing linked they work on this object (Position Of and Set Position Of need one). The
  pin's tooltip, and its name for screen readers, say so ("Not linked: works on This Object"). An
  object linked in that holds none, such as an empty object variable, stays none: Try Get
  Component's Found is then false, so a mistake shows instead of acting on this object.
- The hierarchy and the world: **Parent** gives the object's parent (Found is false at the top),
  **Children** how many children it has and the one at Index (from 0, in the hierarchy's order),
  **World Position** and **World Rotation** where it is and how it is turned in the world with its
  parents taken in, and **Forward** the way it faces (its -Z), its Right and its Up in the world,
  each of length 1, so a camera on a turned head gives a ray's direction without any maths.
- **Text** pins (squares) carry text; an unlinked one is typed in the node. **Text**, **Join Text**,
  **Text Length**, **Part of Text** (Start and Count in characters), **Find in Text** (the index in
  characters, -1 when missing), **Replace Text**, **Upper Case**, **Lower Case** and **Trim Text**
  work on it; **Same Text**, **Text Contains**, **Starts With** and **Ends With** compare it;
  **To Text** (any one value: a number, a whole number, a vector as (x, y, z), true or false, an object's name or "none") and **Text to Number** (with Valid) convert; **Name Of** gives an object's name.
  Characters are counted as written, so ż or ę count once; Upper and Lower Case change a to z only.
  **Log** writes its message, then its linked Text, then its linked Value (any one value, as To Text writes it); **Find Object Named**
  takes a linked Name. Text made while a script runs lives until that call ends: keep numbers, not
  text, in variables.
- **Conversions.** A link turns a value into the input's type on its own where nothing is lost:
  true/false into a whole number or a number (1 or 0), and a whole number or true/false into text
  (as To Text writes it); a whole number already goes into number inputs. What loses something or
  can fail takes a node: **To Whole Number** (a number, rounded as it says; true/false as 1 or 0),
  **To Number** (a whole number or true/false), **To True/False** (a number or whole number other
  than 0, text that is not empty, an object that is there), **To Text** and **Text to Number**.
  Only visual scripts convert on links; materials, animation states and behaviour trees keep their
  types apart. Inputs of type **Any Value** (Log, To Text and the conversions) take any one value.
- **Whole Number** pins (rings with a dot) carry 32-bit whole numbers: **Whole Number** types one,
  **To Whole Number** makes a number whole (Nearest, with halves away from zero; Down; Up; Toward
  Zero), and **Remainder** gives what is left after a whole division. A whole number also holds
  flags, one bit each (an enum of flags' names, 1, 2, 4 and on): **Add Flags** and **Remove Flags**
  turn some on or off, and **Has Flags** says whether every one of them is on. **Enum Value** gives
  a name of an enum of the project as the whole number a property choosing it holds: the name's place
  (0 first), or for an enum of flags the bits of the names ticked, added up; the node keeps that
  number, so renaming a name keeps it and reordering the names changes what it means. Add, Subtract, Multiply and
  Divide on two whole numbers stay whole (they wrap past the 32-bit range; Divide keeps the whole
  part and gives 0 for a divisor of 0); a whole number links anywhere a number does. Text Length,
  Find in Text, Count Objects With and For Each Object With's Index are whole numbers, and Log and
  To Text print whole numbers with every digit. **Set Variable** and **Variable** keep one in a whole
  number variable.
- **Load Scene** loads a scene file after the step: in place of the playing scene (every script
  starts again, physics starts over, the game's values stay), or with **Add to This Scene** its
  objects join the playing one and their scripts start; **Unload Scene** removes what was added from
  that file. Drag a `.bscene` (or, for Spawn Prefab, a `.bprefab`) from the Project panel onto the
  node's file field. Stop still brings back the scene as edited.
- **Play Sound** and **Stop Sound** play or stop the linked object's Audio Source (else this
  object's); **Play Sound At** plays a sound file once from a position, at a volume (drag a sound
  file onto its Sound File).
- Data nodes have no side effects. They are computed where an action needs them.
- **Functions** are actions a script runs from several places. A function has a name and typed
  inputs and outputs (the types of variables). Its **Function** node begins its actions and gives
  its inputs as values, which are read only on those actions; a **Return** node there ends it and
  gives back its outputs (a function that ends without one gives back zeros). **Call Function** runs
  it with its inputs and then goes on, with what it gave back as outputs. A function may call
  itself. The nodes' pins follow the function when its inputs or outputs change (graph version 4).
- **Calling another script's function.** Call Function has a Component input. Unlinked, it runs
  this script's function, as above. With a script's component linked (Get Component naming Health,
  a Health variable, As Health), its Function list holds the functions that script, and the
  scripts it derives from, let others call; choosing one names the script (`script`, with its
  `bases`) and the node takes the function's inputs. A component of any type linked lists every
  script's. The function then runs on that component at once, nested in this script's step, and
  the node goes on when it ends: its outputs are what the function gave back (a text copied into
  this script), and **Called** says whether it ran. A component that is none or gone, or a script
  that does not answer the function, gives Called false and zeros. The called function sees the
  objects as the step began, and what it changes happens after the step, as for any script. Calls
  nest 16 deep; a call into a script already running further up the chain (this one, say) stops
  this script, as does a function that faults, and the console names the chain. Its inputs and
  outputs are single values (no lists, maps or components). A visual script lets others call each
  of its functions whose inputs and outputs are single values, and lists them in its description
  (`"functions"`, `docs/script-abi.md`); `graph.functions` lists them for agents, and
  `graph.node.set` naming the script and then the function fills in the node's inputs and outputs.
  A Call Function naming a script with nothing linked calls the one on this object. A script that
  calls others' functions runs alone when a step runs on several threads. A Call Function from an
  older file, which had no outputs, gains Called; choosing its function again gives it the outputs.
- **Events** are named happenings an object's scripts answer, triggered by other scripts, by the
  interface or by the script itself. An event has a name and typed values (the types of variables)
  and is declared in the script that answers it (graph version 7, `events`). Its **On Event** node
  runs when the event is triggered on the script's object and gives the values, which are read only
  on its own actions. **Trigger Event** triggers it, with its values, on the linked object, else the
  first object named in Object Name, else every object; the On Event nodes run after the step. Under
  the hood an event is a message with values, so an interface element's **On Click** naming an event
  triggers it (its values read as zero), and On Message hears it too. `graph.event.add`, `.set` and
  `.remove` change the declaration; the nodes' pins follow it.
- **Components.** Every script on an object, a Rust script or a visual script alike, is a component of
  that object: it has a name (the one the Inspector shows), properties and events, which its
  description lists. A **Component** pin carries one: **Get Component** naming a script gives it
  (as well as its properties), **This Component** gives this script, and **Object of Component**
  the object it is on. **Trigger Component Event** triggers an event on one component only; its
  Event is picked from the list of the component's script (the script of the Get Component linked
  in, else every script's events). **Subscribe to Event** makes this script hear that event
  whenever it happens on the component, until **Unsubscribe from Event**; it arrives at **On
  Component Event**, with **Source** (the component it happened on) and the event's values. A
  subscription lasts while both scripts run; subscribing twice keeps one.
- **Component types.** A component pin may carry one type: a built-in component (Character, Point
  Light, Transform, Rigid Body, Collider…, named by their names without spaces: `Character`,
  `PointLight`, `Light2D`) or a script (`script.Spin`). Component is the root of every type, and a
  script may derive from another: a visual script names its **Base script** in its panel
  (`graph.base.set`, graph version 16, `base`), a Rust script says `"base": "Mover"` in its
  description (`docs/script-abi.md`). A component goes into a pin of its own type, of any type it
  derives from, or into a plain Component pin (any component goes there), and into an Object pin as
  the object it is on; from a base type to a derived one takes **As** (As Character, As Spin): it
  gives the component as one of its Type, and Found, false (and none) when it is not one. Get
  Component's Component output has the type of the component it names (a built-in component's too),
  and a node naming a script keeps the scripts it derives from in its `bases` (the editor keeps them
  in step with the scripts, as it does `fields`), so a graph checks its links on its own. A type's
  code is its id, then its bases' ids, joined by `<` (`script.Spin<script.Mover`). The built-in
  components derive from Component only.
- **A type's own nodes.** Each component type gives nodes of its own: for each field, **Get
  Field** and **Set Field** (`componentField`, `setComponentField`, with the type in `type`, the
  field in `field`, and a script's `fields` and `bases` as Get Component keeps them), shown as the
  type's (`Point Light Intensity`, `Set Point Light Intensity`, `Mover Speed`); and its actions,
  the nodes that work on such a component through their Object input (a Character's Walk, Jump, On
  Ground, Character Velocity, Set Character Velocity, Push Character and Drop Through; a Rigid
  Body's Add Impulse, Set Velocity and Velocity; a Sprite's Set Sprite Image; a Camera Picture's
  Draw Camera Picture Again, which asks a picture drawn When Asked to draw again at the next frame). A field node's
  Component input takes a component of its type or of a type derived from it, and means this
  object's when nothing is linked; a script answers for the scripts it derives from, so Mover Speed
  reads the speed of a Spin that derives from Mover (Get Component naming Mover finds it too). Set
  Field refuses Rigid Body, Collider and Character fields, as Set Component Values does: physics
  reads them when play starts. Dragging from a component pin into empty space (or Enter on it,
  then Add Node) offers its type's own nodes first, then those of each type it derives from, then
  the nodes that take any component; `graph.types` lists the same for agents, each with the
  `graph.node.add` values that make it and the input to link. Nothing is written per type: a
  built-in component's fields come from the components visual scripts read, a script's from what
  it declares, so a new component or script gets its nodes on its own.
- **Components as values.** A variable and a function's input or output may hold a component: of
  any type (`component`) or of one (`component/Character`, `component/script.Spin<script.Mover`
  as files keep it, the same in `graph.variable.add`, `graph.function.set` and the other commands'
  `type`). The panel's type menus list them under **Component**: Any Component, the built-in
  components, then the project's scripts. Its Variable and Set Variable nodes, and the function's
  pins, are of that type. A component variable starts as none and keeps its object by reference,
  so it is none again (Found false) once the object is gone. Properties, event values, and lists
  and maps do not hold components yet: a script declaring one says so instead of compiling (keep
  the object, and Get Component from it), and a function with a component input or output is not
  one a behaviour tree's Run Function can call.
- **Lists and maps.** A variable or property holds one value, a **list** of values of its type (in
  order, by index from 0) or a **map** of them (under keys of a type of their own, text unless its **Keys** field says another, in the keys' order: numbers by size, text by its characters): its *shape*
  (graph version 8, `shape`: `list` or `map`, left out for one value). Its **Type** and **Kind** fields in the panel
  (and **Keys**, for a map) change it at any time; the start or default stays where it still fits, else
  it goes back to the type's zero (an empty list or map), and its nodes follow: Get and Set nodes
  take the new type on their Value pins, list and map nodes take what it now holds, and links that no longer fit go.
  Each object running the script keeps its own lists and maps for the whole of play: a variable's
  start with what the panel says, a property's with what the Inspector sets for the object (each
  item edited there, or the default), objects found by name as play begins. List nodes: **Add to
  List**, **Insert into List**, **Set List Item**, **Remove from List**, **Clear List**, **List
  Item** (with **Found**), **List Length**, **Find in List** (`-1` when it is not there) and **For
  Each in List**; map nodes: **Set Map Value**, **Remove from Map**, **Clear Map**, **Map Value**
  (with Found), **Map Count** and **For Each in Map**. An index past the end, or a key the map lacks,
  changes nothing and reads as empty. Each node keeps the type code of what it holds (`item`), so its
  Value pin has that type; Get List and Get Map also keep the name of the one they give; Get and Set nodes do not work on a list or map,
  and a list and a map may not share a name between a variable and a property. A list or map starts
  with at most 1,024 items and holds at most 65,536; a script keeps at most 64.
- **List and map pins.** A list or map also goes through pins of its own type (**List of Number**, **Map from Text to Number**…), which link only to the same type; list pins are drawn as three rows, map pins as two columns of them, in the colour of what they hold. **Get List** and **Get Map** give one of the script's lists or maps, named in their List (or Map) setting; every other list and map node works only on the one linked into its List (or Map) input, and has no setting naming one: with nothing linked there, the script does not compile, and the problem names the node (graph version 15; an older file's node that named one gets a Get List or Get Map of it, linked in and placed to its left, as it opens). Dragging a list or map from the script's panel onto the canvas offers its nodes at the pointer, and **Place Node** in the panel offers the same: Get List (or Get Map) alone, or a node with a Get List (or Get Map) of it linked in, to its left, in one undo step (`graph.node.fromFile` with `{variable}`). A list or map node just placed holds numbers; linking a list of another type into it makes it that type's, in the same undo step, and changing what a list or map holds changes it on its Get List (or Get Map) and on the nodes that one feeds. A function's inputs and outputs and an event's values can be lists and maps (their **Kind** field says so): a function gets the list itself, so what it changes stays changed; an event brings a copy, as it was when triggered.

`bayleaf_describe` is generated from the Property nodes. `cargo test -p bayleaf-script` builds a
graph with every node kind and runs it.

## Commands

Several graphs can be open at once; the editor shows each in a tab of its own. The commands below
work on the graph **in use**: the one opened or activated last (or whose tab was last worked in).
Undo goes back through the steps of every open graph and the scene in the order they were made, and
a graph's step makes that graph the one in use again. Closing a graph takes its steps with it.

| Command | Params | Undo |
|---|---|---|
| `graph.catalog` | `{domain}`: every kind with its pins, its settings (`kind` with the default, and `range`, `unit` and `files` where set), its category, search words, version, the module that added it and whether the project has that module `off` | no |
| `graph.new` | `{domain}`: a new graph, then in use | no |
| `graph.open` | `{path}`: opens it, or brings it forward when it is open; a value kept for an input that no longer fits the input's type is dropped, said in `warnings`, and the graph is then unsaved | no |
| `graph.save` | `{path?, force?}`: refuses its own file when another program changed it since it was opened or saved, unless `force` (`docs/automation.md`, Files changed on disk) | no |
| `graph.close` | `{id?}`: the graph in use, or the open graph `id`; the one opened before it is then in use | no |
| `graph.list` | none: `{graphs: [{id, domain, path, dirty, inUse}]}` | no |
| `graph.activate` | `{id}` or `{path}`: that open graph is then in use | no |
| `graph.get` | none: the graph in use (`id`), its file, whether it changed, and its problems | no |
| `graph.node.add` | `{kind, position: [x, y], values?}`, returns `{node}`; `values` (`{name: value}`) are set as it is made, as `graph.node.set` sets them | yes |
| `graph.node.remove` | `{node}` | yes |
| `graph.node.move` | `{node, position}` | yes |
| `graph.node.set` | `{node, name, value}` (`null` restores the default) | yes |
| `graph.nodes.set` | `{nodes: [id], name, value}`: the same value on every node named, one undo step; all or none (a refusal names the node) | yes |
| `graph.link.add` | `{from: {node, pin}, to: {node, pin}}` | yes |
| `graph.link.remove` | `{node, pin}`: every link at that pin | yes |
| `graph.node.copy` | `{nodes: [id]}`, returns `{text}`: the nodes and the links between them | no |
| `graph.node.paste` | `{text, offset?}`, returns `{nodes, skipped}`: copies with new ids; a node a graph may have only once is skipped | yes |
| `graph.node.duplicate` | `{nodes: [id]}`, returns `{nodes, skipped}` | yes |
| `graph.comment.add` | `{position, size?, text?}`, returns `{comment}` | yes |
| `graph.comment.set` | `{comment, text?, position?, size?}` | yes |
| `graph.comment.remove` | `{comment}`; the nodes in it stay | yes |
| `graph.variable.add` | `{name, type, start?}`: declares a visual script variable, or a behaviour tree's value | yes |
| `graph.variable.set` | `{name, rename?, start?}`; a rename renames it on its nodes too | yes |
| `graph.variable.remove` | `{name}`; its nodes keep the name and start from zero | yes |
| `graph.property.add` | `{name, type, default?}`: declares a visual script property | yes |
| `graph.property.set` | `{name, rename?, default?}`; a rename renames it on its nodes too | yes |
| `graph.property.remove` | `{name}`; its nodes stay and read zero where no object sets it | yes |
| `graph.function.add` | `{name}`: declares a function with no inputs or outputs | yes |
| `graph.function.set` | `{name, rename?, inputs?, outputs?}`, inputs and outputs `[{name, type}]`; its nodes follow, and links to pins that went away go | yes |
| `graph.function.remove` | `{name}`; its nodes stay and say they name no function | yes |
| `graph.menu.set` | `{path}`: a visual script's menu path; empty puts it under Scripts | yes |
| `graph.base.set` | `{base}`: the script a visual script derives from, by name; empty for none | yes |
| `graph.functions` | `{script?, object?}`: the functions scripts let others call: the named script's and its bases', else those of the scripts on the object, else every project script's: `{functions: [{script, name, inputs, outputs, invoke, tree}]}`, `invoke` when Call Function calls it through a component, `tree` when Run Function does | no |
| `graph.types` | `{type?}`: the component types (built-in components, then the project's scripts), or the one named: `{types: [{id, code, label, bases, valueType, script?, nodes: [{label, kind, values, input}]}]}`, `nodes` being the nodes a component of it goes into as its own and its bases' | no |
| `graph.node.fileChoices` | `{path}` (a file of the project), `{object}` or `{variable}` (a list or map of the visual script): what the graph can make that uses it, the likeliest first, `{choices: [{index, label, kinds, note}]}` | no |
| `graph.node.fromFile` | `{path}`, `{object}` or `{variable}`, `{position, choice?}`: makes that choice's nodes, naming the file, object, list or map, linked; returns `{node, nodes, label}` | yes |
| `script.debug.watch` | `{file, object?}`: follows the visual script `file` (a `.bscript` of the project) on the object, in play mode by default the first object running it; `{file: null}` stops | no |
| `script.debug.breakpoint.set` | `{file, node, on}`: a breakpoint on a node that runs, kept for this user, not in the script; returns `{file, breakpoints}` | no |
| `script.debug.continue` | none: plays on from where play stopped (F5) | no |
| `script.debug.step` | none: Step to Next Node (F11) | no |
| `script.debug.state` | none: what is watched, where play stopped, the step's path, the nodes that ran and links that carried flow (`ago` in seconds) and each linked input's last value | no |

Graph edits share the undo history with scene edits. Opening or closing a graph drops that graph's
steps. Automation file access to graphs is confined like any other file (`docs/automation.md`).

## Using the editor

| Action | Mouse | Keyboard |
|---|---|---|
| Add a node | Right-click the canvas, or Add Node; click a category to open it | Add Node, type to search, Enter |
| Add a node linked to a pin | Drag from the pin into empty space | Enter on the pin, then Add Node |
| Link two pins | Drag from one pin to the other | Enter on one pin, then Enter on the other (Escape cancels) |
| Link to a new node | Drag from a pin into empty space | |
| Move a link | Drag it away from its input | |
| Remove links | Right-click a pin, Remove Links | |
| Move a node | Drag its title | Tab to its title, then the arrow keys (Shift: finer) |
| Delete a node | Right-click its title, Delete Node | Tab to its title, then Delete |
| Select several nodes | Ctrl + click their titles | |
| Edit a Value to Color's stops | Drag a marker under the bar; click the bar to add a stop there; the row under it sets the chosen stop's position and colour, − removes it, + adds one in the widest gap | Tab to a marker, then the arrow keys (Shift: finer) move it and Delete removes it; Tab on to the position field, the colour, − and + |
| Edit every setting of the selected nodes | Select them: the Inspector shows their settings, set together when they are of one kind; Show in Graph brings them back into view | |
| Copy, cut, paste, duplicate | Right-click a title, Copy or Duplicate | Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+D |
| Add a comment | Add Comment (around the selected nodes) | Add Comment, type the text, Enter |
| Move a comment and its nodes | Drag its title | Tab to its title, then the arrow keys |
| Resize a comment | Drag its bottom-right corner | Tab to its title, then Ctrl + arrow keys |
| Edit or delete a comment | Double-click its title; right-click it | Enter; Delete |
| Pan and zoom | Hold the right (or middle) button and drag, also over a node; the mouse wheel | Ctrl + Plus, Minus; Ctrl + 0 or Fit All shows every node |
| Select nodes in a box | Drag the left button over the background (Ctrl or Shift adds) | |
| Add a node for a file | Drag it from the Project panel onto the canvas (an object from the hierarchy too) | Its menu in the Project panel (Shift+F10), Add to Graph… |
| Set or clear a breakpoint (a visual script saved to a file) | Right-click a node that runs, Toggle Breakpoint | Tab to its title, F9 |
| Watch a visual script run | Watch Object, in the bar under the toolbar while the game plays | Tab to Watch Object |
| Go on from where play stopped | Continue, Step to Next Node in that bar | F5, F11 (anywhere in the editor) |
| Save the graph | Save in the toolbar | Ctrl+S while the graph is in use (a node, the canvas or the script panel has the keyboard, or the graph panel was clicked last); a graph never saved asks where |

**Files dropped on a graph.** A file dragged from the Project panel onto the canvas makes the node
that uses it, already naming it; where several fit, a menu at the pointer offers them, the likeliest
first (Tab and Enter choose, Escape closes). Dropped on a node's file field (Scene File, Prefab File,
Sound File, Image File, Shape, Enum) or file input (Spawn Prefab's, Play Sound At's and Set Sprite
Image's File), the file fills it instead. The Project panel's Add to Graph… reaches the same menu from
the keyboard, at the middle of the canvas. Each choice is one undo step (`graph.node.fromFile`):

| Dropped | In a visual script | In a material | In animation states |
|---|---|---|---|
| A script (Rust or visual) | Get Component naming it, with its properties as pins; Try Get Component; Set Component Values; for each of its events, Trigger Component Event and Subscribe to Event (with On Component Event), each fed by a Get Component | | |
| A prefab | Spawn Prefab | | |
| A sound | Play Sound At | | |
| A data file, a data shape | Data File, of the file and its shape, or of the shape | | |
| An enum | Enum Value, at its first name | | |
| A scene | Load Scene, Unload Scene | | |
| An interface layout or part | Add Interface Element adding it | | |
| Animation states | Set Animation Number, Set Animation Flag or Trigger Animation for each parameter, then Animation State | | |
| A keyframe animation | Play Keyframe Animation (it plays the object's own: the node names no file) | | |
| An Input Map | Set Input Map for each map, then Action, On Action Pressed and On Action Released for each action (`Map/Action`) | | |
| An image | Set Sprite Image | Image | |
| A model | | | a State playing each of its clips (a Clip linked into it) |
| An object from the hierarchy | Find Object Named with its name | | |
| A list or map from the script's panel | Get List (or Get Map) naming it, then each list (or map) node with a Get List (or Get Map) of it linked in | | |

A material, a model or a tile set makes no node of a visual script yet: Set Component Values sets only
number, vector, colour and true/false fields, so the editor says so and does nothing. Behaviour trees
take no files.

**Debugging visual scripts.** While the game plays, a visual script's graph has a bar under its
toolbar. **Watch Object** chooses the object whose script the graph follows (the first object
running it unless chosen: a script can sit on many). The nodes that script just ran light up and
fade, and the flow links it just took pulse; a linked pin's tooltip, and its name for screen
readers, tell the value it read last on that object (numbers, vectors, whole numbers, true or false,
objects by name, text; lists, maps and components are not shown). A **breakpoint** (F9 on a node's
title, or Toggle Breakpoint in its menu: a red dot on the node) stops play after the step in which
its node ran, on any object, which is then the one followed. A script cannot halt halfway through a
call, so the step finishes: the scene shows the world after the step, and the graph shows how far
the step's flow had got: the path to the node, the node marked **Stopped here** with the keyboard on
it, and the values as they were there; the bar says where play stopped, and screen readers hear it.
**Step to Next Node** (F11) moves to the next node of that step, then plays on in steps of 1/60 s
to the next node the script runs (up to 10 s); **Continue** (F5) plays on. Breakpoints are each
user's own: they are kept by file in the project's `.user/breakpoints.json` (new projects keep
`.user/` out of version control; folders starting with a dot are not exported), never in the
`.bscript`, so they need a saved script. Watching and breakpoints change nothing the game reads and
record no undo step.

How it works: play mode compiles visual scripts with trace points (`visual::compile_traced`). Before
each action runs, and as each linked input reads its value, the script tells the host, but only
while the host has set the module's exported global `bayleaf_debug`, which it does for the files
watched or with breakpoints. An unwatched script pays one test of that global per trace point.
Exported games keep their scripts compiled without trace points, and the player (desktop and web)
compiles them without, so there they cost nothing.

A visual script has a panel left of its canvas. **Variables** lists the script's variables: rename
one (its nodes follow), set where it **Starts at**, place a node that reads it (**Get**) or sets it
(**Set**), remove it, or **Add Variable** of a type. **Properties** lists the script's properties: rename
one (its nodes follow), set its **Default**, place a node that reads it (**Get**) or sets it while
the game plays (**Set**), remove it, or **Add Property** of a type, and under **How the Inspector
shows it** give it a label, a hint, a group, read-only, a range or slider (numbers) and whether a
typed value may go past them (**Overridable**: graph version 14, `inspector.overridable`), choices (whole
numbers and text, typed or, for one value, **Choices from** an enum of the project: graph version 10,
`inspector.choicesFrom`) and a property it shows only for (graph version 6, `properties[].inspector`;
`graph.property.set` takes them as `inspector` and refuses what a script's layout may not say); **Functions** lists the
functions with their inputs and outputs (**Add Function** declares one and places its Function and
Return nodes; **Add Input** and **Add Output** of a type; **Call** places a Call Function node),
**Events** lists the events with their values (**Add Event** declares one and places its On Event
node; **Add Value** of a type; **On Event** and **Trigger** place their nodes; **Other
Scripts' Events** lists the events other scripts of the project declare: **Trigger** places a Get Component for the script
and a Trigger Component Event, **Subscribe** a Get Component, Subscribe to Event and On Component
Event), and
**Script** has the **Menu path** field,
which keeps what is typed and says why while it does not read right yet. On a variable node, Name is a list of the script's variables that hold one value (and names
other nodes use without declaring them), and the node takes the type of the one chosen; **New Variable…**
declares a new one of the node's type and picks it. A property node lists the script's properties the
same way.

Every node, pin and field has a name for screen readers that includes its links ("Input Base Color
(Color) of Material Output 1, linked from Color 2"). Pins differ by shape as well as colour: flow
pins are arrows and object pins diamonds.
The labels of a node's settings and inputs end before one column, where their fields start. An
input whose field is a vector or text has a row of its own, below the outputs it would otherwise
sit beside, so its numbers are never cut; the other inputs at the top sit beside an output each.
