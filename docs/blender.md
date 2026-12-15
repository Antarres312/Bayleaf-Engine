# Bringing art from Blender

Bayleaf reads what Blender's glTF exporter writes: a `.glb` file (or a `.gltf` with its `.bin` and
images beside it). It never reads `.blend` files. This page says which exporter settings to use for
each kind of art and what each part of a Blender scene becomes in the editor. It is our own
account, written from what the engine reads; where it names an exporter setting it gives the label
as Blender shows it, which can move between Blender versions.

Save the exported file inside the project folder. The editor notices a file exported over an
older one and loads it again, so the usual loop is: change it in Blender, export over the same
file, look in the editor.

## Settings for every export

| Exporter setting | Use | Why |
|---|---|---|
| Format | glTF Binary (`.glb`) | One file to keep in the project; glTF Separate works too |
| Include > Limit to: Selected Objects | on, when the Blender file holds more than this asset | Only what you mean to export |
| Include > Custom Properties | on | Custom properties set up colliders, bodies, tags and scripts (below) |
| Transform > +Y Up | on (the default) | The engine's up is Y. With it off, set the model's import setting Up Axis to Z |
| Data > Mesh > Apply Modifiers | on | The engine draws the mesh as Blender shows it, not the mesh under the modifiers |
| Data > Mesh > UVs, Normals | on | Textures and smooth shading need them |
| Data > Compression | off | Meshes compressed with Draco are refused, with a message that names this setting |
| Data > Material > Materials | Export | Colours, images and the rest of the material come along |

Blender works in metres and so does a scene unit, so a model keeps its size. A model made at
another scale takes the import setting Scale (0.01 for centimetres) in the Inspector.

## A single model

A prop, a rock, a building: one object or a few, exported together.

- Placed in a scene it becomes one object with a Mesh that draws every part of the file.
- Its materials come along: base colour, metallic, roughness, the normal map, emission and its
  strength, occlusion, vertex colours, a second set of UVs, the alpha mode (opaque, cut out at a
  threshold, or blended) and whether both sides show. A material that only uses the Principled
  BSDF's inputs, with images plugged straight into them, comes over as it looks; node setups
  beyond that are baked into images first, as glTF has no place for them.
- The Mesh card's Material Graph from Model turns the model's material into a material graph to
  change further in the editor.
- Levels of detail: name the meshes `Rock_LOD0`, `Rock_LOD1` and so on; the engine draws the
  simpler ones as the model gets smaller on screen. A mesh without such a name shows at every level.

## A character with actions

- Export the armature and its meshes together, with Data > Armature and Data > Skinning on.
- Animation > Animation mode Actions exports every action; each becomes a clip of the model, under
  the action's name. Keep the actions you want in the file (a fake user keeps an action that no
  object uses at the moment).
- Shape keys export with Data > Shape Keys on and become the model's morph targets, weighted by
  its clips, by the Mesh card's rows and by scripts.
- Characters that share one skeleton (the same bone names) share clips in the Animation panel, so
  an action exported once plays on all of them.

## A level

A level made in Blender comes in as objects: turn on the model's import setting Place as Objects
(or tick it when placing). Each Blender object becomes an object of the same name, in the same
hierarchy and place. The level stays linked to its file, like a prefab: export again, and the
objects follow, keeping what was changed on them in the editor (components added, values set),
matched by name. Renaming an object in Blender loses its changes.

Custom properties on a Blender object (Object Properties > Custom Properties) set up its object:

| Property | Value | Becomes |
|---|---|---|
| `collider` | `box`, `sphere`, `capsule`, `convex` or `mesh` | A Collider fitted around the object's mesh |
| `trigger` | `1` or `yes` | The collider notices bodies instead of stopping them |
| `friction`, `restitution` | numbers | The collider's |
| `body` | `dynamic`, `kinematic` or `static` | A Rigid Body; `mass` gives its mass |
| `tags` | text, tags parted by commas | Tags |
| `prefab` | a `.bprefab` path in the project | That prefab placed under the object |
| `script` | a `.wasm` or `.bscript` path in the project | A script; the object's other properties set its property values |

An object whose name ends in `_collider` (before Blender's `.001`) is a collider only and draws
nowhere: model a simple shape around a detailed one and name it `Wall_collider`.

Lights and cameras come along too when placed as objects: point, spot and sun lights (Blender's
watts and the exporter's units are turned into the engine's) and cameras. Turn on Include >
Punctual Lights and Cameras in the exporter.

A model with armatures or shape keys is placed as one object, whatever the setting, as its parts
move together.

## 2D art rendered in Blender

Blender can draw sprites: a character modelled and lit in 3D, rendered from the side or from above
into images, frame by frame.

1. Use an orthographic camera (Camera > Lens > Type: Orthographic) looking along the side or down,
   and a transparent background (Render > Film > Transparent).
2. Render the animation as PNG images with alpha (Output > File Format: PNG, Color: RGBA). Blender
   numbers them: `walk_0001.png`, `walk_0002.png` and so on. Render each action into its own name.
3. For light from Light 2D, also render a normal pass as images of their own named with `_normal`
   (`walk_normal_0001.png` or `walk_0001_normal.png`), the same size as the colours.
4. In the editor, choose one frame and Make Sprite Sheet in the Inspector (or `asset.sequence.import`).
   The frames are trimmed of the empty border they share and packed into one sheet with a tile set
   and a clip for each sequence; the normal images are packed into a sheet of their own beside it.
   Placing the tile set makes a sprite that plays it. Render again and use Update from Frames.

### Pixels per unit

A sprite's size in the scene comes from its pixels per unit: how many pixels of the image make one
scene unit. An orthographic camera in Blender sees a fixed width of the world, its Orthographic
Scale, across the longer side of the render. So:

- pixels per unit = the render's width in pixels ÷ the camera's Orthographic Scale (for a render wider
  than tall; use the height for one taller than wide).

A 512 pixel wide render through a camera of Orthographic Scale 4 gives 128 pixels per unit, and the
sprite stands as tall in the scene as the character stood in Blender. Give the sheet the scale
directly as View Width (`viewWidth`, here 4) and the engine works the pixels per unit out, or give
the pixels per unit itself (`pixelsPerUnit`). Keep the camera and the render size the same for every
action of a character, so its sprites match.

## What does not come over

- Blender's own shader nodes beyond the Principled BSDF's inputs: bake them into images.
- Modifiers left unapplied, particle systems, physics settings, constraints and drivers: apply or
  bake them into the mesh and its actions first.
- Draco and meshopt compression: turn compression off.
- Text, curves and metaballs: convert them to meshes (Object > Convert > Mesh).

Not yet: test files exported from Blender itself (to check these settings against what the engine
reads, in `tests/files/`) are put off until Blender is part of the build machines.
