# Script ABI, version 1

A game script is a WebAssembly module (`wasm32`, no WASI). An object carries a list of scripts (the
`scripts` component); the inspector shows each as its own component, named after its module file
(`player_controller.wasm` -> "Player Controller"). Every script on every object gets its own instance,
so module-level state belongs to that one script slot. Any language that compiles to WebAssembly can implement this ABI. The Rust SDK is
`crates/script-sdk`, and visual scripts (`.bscript`, see `docs/graphs.md`) compile to the same ABI when they are loaded.

## Exports (the script provides)

| Name | Signature | Required | Called |
|---|---|---|---|
| `memory` | linear memory | yes | the host reads and writes strings and transforms here |
| `bayleaf_abi` | `() -> i32` | yes | at load; must return `1` |
| `bayleaf_init` | `() -> ()` | no | once, when the object is ready: scripts loaded together (a scene when play starts, a placed prefab) all run `bayleaf_init` before any runs `bayleaf_start` |
| `bayleaf_start` | `() -> ()` | no | once, after every script loaded with it ran `bayleaf_init`: when play mode starts, or after a hot reload |
| `bayleaf_update` | `(dt: f32) -> ()` | no | every simulation step; `dt` is in seconds |
| `bayleaf_message` | `(value: f32) -> ()` | no | for each message sent to this object or to every object, after the step; `message_name` or `message_is` tell which |
| `bayleaf_call` | `(function: i32) -> i32` | no | when another script calls one of this script's functions through its component (see *Calling another script's function*): `function` is its place in the description's `functions`; returns `1` when the script ran it, `0` when it does not answer it |
| `bayleaf_draw` | `() -> ()` | no | each time the Scene view draws, when `bayleaf_describe` says `"draw": true`: in the editor outside play too (see *Drawing*) |
| `bayleaf_draw_selected` | `() -> ()` | no | as `bayleaf_draw`, only while the object is selected, when `bayleaf_describe` says `"drawSelected": true` |
| `bayleaf_describe` | `() -> i64` | no | when the editor or play mode loads the module; returns `(ptr << 32) \| len` of UTF-8 JSON `{"properties": [["speed", 90.0], ["label", "Hi", "text"], ...], "menu": "Light/Flicker"}`: the properties the editor shows, each a name (1 to 64 bytes, no `:`), a default and a type (`number` when left out; `whole`, `bool`, `vector`, `color`, `text` or `object`; the default is a number, a whole number, `true`/`false`, three numbers (a colour from 0 to 1), text, or `""` for an object). A type `list:<type>`, `map:<type>` (text keys) or `map:<key type>:<type>` makes the property a list or map of that type, its default an array or an object of such values (at most 1,024; a map's keys always written as text: `3`, `true`, `1,2,3`, an object's name); it fills the list or map of that name that the `list_*` and `map_*` functions keep, with what the object sets in the scene (saved as `{"list": [...]}` or `{"map": {...}}`) or else the default. `"variables"` lists, the same way, the lists and maps a visual script's variables start with. And optionally where Add Component lists the script (1 to 4 names of up to 64 characters separated by `/`; without it, under Scripts), and `"alone": true` for a script that runs by itself when updates run on several threads (see *Updates on several threads*); `"draw": true` and `"drawSelected": true` for a script with the drawing events (see *Drawing*); at most 64 KiB |

### How properties show in the Inspector

The description may also say how the Inspector lays the properties out, as `"inspector": [items]`.
The editor draws it with its own widgets; no script code runs in the editor. Each item is an
object with exactly one of these keys:

| Item | Options |
|---|---|
| `{"property": "speed"}` | `label`, `hint` (said on hover and to screen readers), `range: [low, high]` (numbers; the field shows a bar filled to where the value sits in it), `slider: true` (needs a range), `overridable: true` (needs a range: dragging and the slider keep to it, but a value typed in may go past it, and the field says so), `readOnly: true`, `choices: ["Walk", "Run"]` (a whole number by place, 0 first, or a text), or `choicesFrom: "data/difficulty.benum"` (an enum of the project, whose names are the choices; not with `choices`; of an enum of flags, a whole number holds the sum of the names' bits, 1 for the first, 2, 4 and on, and a text their names joined by `, `) |
| `{"group": "Movement", "items": [...]}` | `closed: true` starts it folded; groups nest 4 deep |
| `{"button": "Jump now", "message": "jump"}` | `hint`; while the game plays it sends the object's scripts the message (value 0), as `play.message` does |
| `{"note": "Keep it low"}` | `warning: true` marks it as a warning |

Any item may take `showIf: ["mode", 1]`: shown only while that property has that value. A property is
placed at most once; those the layout does not place follow it, one row each. Each name is a declared
property, labels and names have 1 to 64 characters, hints and notes up to 512, a layout up to 256
items. A layout that breaks these rules stops the module loading, with the reason. In Rust,
`Script::INSPECTOR` lists `Layout` items (`Layout::property("speed").slider(0.0, 20.0)`,
`Layout::property("health").range(0.0, 100.0).overridable()`,
`Layout::foldout`, `Layout::button`, `Layout::warning`, `.when("mode", Is::Whole(1))`); visual
scripts set each property's options in their panel.

## Imports (module `bayleaf`, the host provides)

| Name | Signature | Meaning |
|---|---|---|
| `log` | `(ptr: i32, len: i32)` | writes UTF-8 text to the editor console |
| `transform_get` | `(out: i32)` | writes 9 little-endian `f32`: position xyz, rotation xyz (degrees), scale xyz |
| `transform_set` | `(ptr: i32)` | reads 9 `f32` in the same layout; non-finite values are an error |
| `property` | `(key_ptr: i32, key_len: i32) -> f32` | the property's value: the one set in the scene (when it fits the declared type), else the declared default, else `NaN`; a whole number reads as a number and true/false as 1 or 0 |
| `property_whole` | `(key_ptr: i32, key_len: i32) -> i32` | a whole-number or true/false property (1 or 0), or a number rounded; `0` when there is none |
| `property_vector` | `(key_ptr: i32, key_len: i32, out: i32) -> i32` | writes a vector or colour property as 3 `f32` at `out`; `1` when there is one, else `0` (and zeros) |
| `property_text` | `(key_ptr: i32, key_len: i32, out: i32, cap: i32) -> i32` | copies at most `cap` bytes of a text or object property (the object's name) to `out` and returns its whole length; `cap` 0 only asks for the length |
| `property_set` | `(key_ptr: i32, key_len: i32, x: f32, y: f32, z: f32) -> i32` | sets this script's property on this object for the rest of play: a number takes `x`, a whole number `x` rounded, true/false `x` non-zero, a vector or colour all three (a colour kept within 0 to 1); `1` when set, `0` when there is no such property of those types. Non-finite numbers are an error |
| `property_set_text` | `(key_ptr: i32, key_len: i32, text_ptr: i32, text_len: i32) -> i32` | sets a text property, or an object property to an object's name (empty for none), for the rest of play; `1` when set, `0` when there is no such property or the text is longer than 1024 bytes |
| `property_object` | `(key_ptr: i32, key_len: i32) -> i32` | the handle of the object an object property names, or `0` for none. The name is looked for nearest the script's object: first among the object and its descendants, then in the prefab copy the object is part of (the nearest copy first), then in the whole scene, the first in hierarchy order each time; so each copy of a prefab points at its own objects. Object items of list and map properties are found the same way |
| `time` | `() -> f64` | seconds since play mode started |
| `key_down` | `(name_ptr: i32, name_len: i32) -> i32` | `1` while the key is held (names like `W`, `Space`, `ArrowUp`; the modifiers are `Shift`, `Ctrl`, `Alt` and, for macOS's Command, `Meta`, either side), else `0` |
| `pointer` | `(out: i32) -> i32` | writes 2 `f32`: the pointer over the game view, from -1 to 1 (x right, y up); returns `1` when it is over the view, else `0` (and writes zeros) |
| `mouse_down` | `(button: i32) -> i32` | `1` while the button is held: `0` left, `1` right, `2` middle |
| `self_handle` | `() -> i32` | the handle of this script's object |
| `find` | `(name_ptr: i32, name_len: i32) -> i32` | the handle of the first object with that name, in hierarchy order, or `0` |
| `name_of` | `(handle: i32, out: i32, cap: i32) -> i32` | writes up to `cap` bytes of the object's UTF-8 name (as the step began) and returns its full length; `0` for no object |
| `object_ref` | `(handle: i32) -> i32` | a number for the object that stays the same from step to step (handles do not): `1` and up, `0` for no object. One script keeps at most 4096 objects; more is an error |
| `object_of` | `(ref: i32) -> i32` | the object's handle in this step, or `0` when the number is not one `object_ref` gave or the object is gone |
| `find_with` | `(kind_ptr: i32, kind_len: i32, index: i32) -> i32` | the handle of the `index`-th object (from 0, in hierarchy order, as the step began) that has a component (by its name or label: `pointLight`, `Point Light`), a tag, or runs a script (by its file name without the extension, or the name the Inspector shows); case, spaces, `_` and `-` are ignored. `0` when there is none |
| `count_with` | `(kind_ptr: i32, kind_len: i32) -> i32` | how many objects `find_with` can find for that kind |
| `component_get` | `(handle: i32, c_ptr: i32, c_len: i32, f_ptr: i32, f_len: i32, out: i32) -> i32` | writes 3 `f32`: a field of a component (by its name or label, as for `find_with`; the field by its name in scene files, such as `intensity`), as the step began: a number in the first, true/false as `1` or `0`, a vector or colour in all three. Returns `1` when the object has that component and field, else `0` (and writes zeros). An empty field asks whether the object has the component. The components are those visual scripts list (`visual::COMPONENTS`), or a script on the object by its name (as for `find_with`), whose properties are numbers. A field that is a choice of names reads as its name's place: a Camera Picture's `refresh` is `0` Every Frame, `1` Every Few Frames, `2` When Asked (its `on` is true/false, `every` the frames apart) |
| `component_set` | `(handle: i32, c_ptr: i32, c_len: i32, f_ptr: i32, f_len: i32, ptr: i32) -> i32` | reads 3 `f32` and asks to set the field after the step, the way `component_get` reads it (a colour keeps its alpha, a whole number is rounded, a choice takes the name at the place given and refuses one past the last). `1` when asked; `0` when the object has no such field, the component is Rigid Body, Collider or Character (physics reads them when play starts), or this call already asked 64 times; when the object lacks the component or field, or the component is read only, the console says so once for that object, component and field. A script's property is set on every script of that name on the object that declares it, when the step ends. Non-finite numbers are an error |
| `transform_get_of` | `(handle: i32, out: i32)` | like `transform_get`, for any object |
| `transform_set_of` | `(handle: i32, ptr: i32)` | like `transform_set`, for any object; applied when the call ends |
| `position_get_of` | `(handle: i32, out: i32)` | writes 3 little-endian `f64`: the object's local position in double precision, as this call last set it, else as the step began |
| `position_set_of` | `(handle: i32, ptr: i32)` | reads 3 `f64` and sets the position, keeping rotation and scale; applied when the call ends; non-finite values are an error |
| `parent_of` | `(handle: i32) -> i32` | the handle of the object's parent, or `0` for an object at the top of the hierarchy or no object. Rust: `Object::parent` |
| `child_count` | `(handle: i32) -> i32` | how many children the object has (`0` for no object). Rust: `Object::child_count`, `Object::children` |
| `child_of` | `(handle: i32, index: i32) -> i32` | the handle of the object's child at `index` (from 0, in hierarchy order), or `0` past the last. Rust: `Object::child` |
| `world_transform_of` | `(handle: i32, out: i32) -> i32` | writes 9 `f32`: where the object is in the world, from its transform and its parents' as this call reads them (what it set comes in): position xyz, rotation xyz in Euler degrees (as `transform_get`), scale xyz (under a parent scaled unevenly and turned, the nearest scale without a slant). `1`, or `0` with zeros for no object. Rust: `Object::world_transform`, `world_position`, `world_rotation` |
| `world_axes_of` | `(handle: i32, out: i32) -> i32` | writes 9 `f32`: the object's right (+X), up (+Y) and forward (-Z) in the world, each of unit length, as `world_transform_of` reads it. `1`, or `0` with zeros for no object. Rust: `Object::right`, `up`, `forward` |
| `world_place_of` | `(handle: i32, ptr: i32) -> i32` | reads 6 `f32`, a world position xyz and a world rotation xyz in Euler degrees, and sets the object's local transform so that, under its parents as this call reads them, it is there and turned so, keeping its scale; applied when the call ends, like `transform_set_of`. Under a parent scaled unevenly and turned, the rotation is as near as a local transform comes. `1`, or `0` for no object or a parent scaled to nothing. Non-finite numbers are an error. Rust: `Object::set_world_place`, `set_world_position`, `set_world_rotation` |
| `spawn` | `(path_ptr: i32, path_len: i32, x: f32, y: f32, z: f32) -> i32` | asks for a copy of a `.bprefab` file (relative to the project folder) at a world position, after the step; `1` when asked, `0` when this call already asked 64 times |
| `particles_play` | `(handle: i32) -> i32` | starts the object's Particle Emitter after the step (a new cycle, with its burst); `1` when asked, `0` when this call already asked 64 times; Rust: `Object::play_particles` |
| `particles_stop` | `(handle: i32) -> i32` | stops it starting particles (those alive live out their lives); as `particles_play`; Rust: `Object::stop_particles` |
| `particles_burst` | `(handle: i32, count: i32) -> i32` | starts `count` particles at once (as many as it has room for); as `particles_play`; Rust: `Object::burst_particles` |
| `animation_play` | `(handle: i32, clip_ptr: i32, clip_len: i32, fade: f32, looping: i32) -> i32` | plays the clip of that name on the whole skeleton of the object's model after the step, fading from what played over `fade` seconds (0 to 60, else an error), looping when `looping` is not 0; a clip the model lacks is reported in the console; `1` when asked, `0` when the call already asked too much. Rust: `Object::play_clip` |
| `animation_stop` | `(handle: i32, fade: f32) -> i32` | fades the model to its rest pose over `fade` seconds after the step; as `animation_play`. Rust: `Object::stop_clips` |
| `animation_number` | `(handle: i32, name_ptr: i32, name_len: i32, value: f32) -> i32` | sets a number parameter of the object's animation (mixes and animation states read them); non-finite is an error. Rust: `Object::set_animation_number` |
| `morph_set` | `(handle: i32, name_ptr: i32, name_len: i32, weight: f32) -> i32` | holds the morph target of that name of the object's model at `weight` (-100 to 100, else an error) after the step, over its animations and the file: the Mesh's `morphs`. A morph the model lacks is reported in the console; `1` when asked, `0` when the call already asked too much. Rust: `Object::set_morph` |
| `morph_clear` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | gives the morph target back to the model's animations and the file after the step; as `morph_set`. Rust: `Object::clear_morph` |
| `animation_flag` | `(handle: i32, name_ptr: i32, name_len: i32, value: i32) -> i32` | sets a true/false parameter (not 0 is true). Rust: `Object::set_animation_flag` |
| `animation_trigger` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | sets a trigger, used up by the first transition it lets through. Rust: `Object::trigger_animation` |
| `animation_state` | `(handle: i32, out: i32, cap: i32) -> i32` | copies at most `cap` bytes of the name of the animation state the object is in (as of the last step) to `out` and returns its whole length; `-1` when it runs no animation states. Rust: `Object::animation_state` |
| `limb_weight` | `(handle: i32, joint_ptr: i32, joint_len: i32, weight: f32) -> i32` | sets how much the limb of the object's Inverse Kinematics that ends at the named joint reaches (0 as animated, 1 all the way; else an error) after the step; a limb it lacks is reported in the console; `1` when asked, `0` when the call already asked too much. Rust: `Object::set_limb_weight` |
| `limb_target` | `(handle: i32, joint_ptr: i32, joint_len: i32, target: i32) -> i32` | sets the object (a handle, `0` for none) that limb reaches for, after the step; a handle that names no object is an error; as `limb_weight`. Rust: `Object::set_limb_target` |
| `limp_set` | `(handle: i32, limp: i32) -> i32` | turns the object's Skeleton Bodies limp (not 0) or back to following its animation, after the step; an object without them is reported in the console; as `limb_weight`. Rust: `Object::set_limp` |
| `joint_transform` | `(handle: i32, name_ptr: i32, name_len: i32, out: i32) -> i32` | writes 9 `f32` at `out`: where the named joint of the object's model is in the world (position xyz, rotation xyz in degrees, scale xyz) as the last step posed it; `1` when found, else `0` (and zeros). Rust: `Object::joint` |
| `tree_number` | `(handle: i32, name_ptr: i32, name_len: i32) -> f64` | the value so named (up to 256 bytes) of the object's behaviour tree as the last step left it (while the object's own tree calls the script with Run Function, as the tree holds it now): a number, a whole number, or true or false as `1` or `0`; `0` when it has no such value. Rust: `Object::tree_number` |
| `tree_vector` | `(handle: i32, name_ptr: i32, name_len: i32, out: i32) -> i32` | writes the tree's vector value so named as 3 `f32` at `out`; `1` when it has one, else `0` (and zeros). Rust: `Object::tree_vector` |
| `tree_object` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | the handle of the object the tree's value so named holds; `0` for none. Rust: `Object::tree_object` |
| `tree_set_number` | `(handle: i32, name_ptr: i32, name_len: i32, value: f64) -> i32` | sets a number, whole number (rounded) or true-or-false (not `0`) value of the object's tree after the step; a value the tree does not have, or of another type, is an error in the console. `1` when asked. A value that is not finite faults. Rust: `Object::set_tree_number` |
| `tree_set_vector` | `(handle: i32, name_ptr: i32, name_len: i32, x: f32, y: f32, z: f32) -> i32` | sets a vector value of the object's tree after the step. Rust: `Object::set_tree_vector` |
| `tree_set_object` | `(handle: i32, name_ptr: i32, name_len: i32, target: i32) -> i32` | sets an object value of the object's tree to the object with handle `target` (`0`: none) after the step. Rust: `Object::set_tree_object` |
| `tree_text` | `(handle: i32, name_ptr: i32, name_len: i32, out: i32, cap: i32) -> i32` | writes up to `cap` bytes of the tree's text value so named at `out` (a file value gives its path in the project, empty for none); its whole length in bytes, `-1` when the tree has no such text or file value. Rust: `Object::tree_text` |
| `tree_set_text` | `(handle: i32, name_ptr: i32, name_len: i32, text_ptr: i32, text_len: i32) -> i32` | sets a text or file value of the object's tree after the step (at most 1024 bytes; a longer text faults). A file value takes only a path of its kind of file (a prefab value one ending `.bprefab`), or empty for none; another is an error in the console. Rust: `Object::set_tree_text` |
| `tree_list_len` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | how many items the tree's list value so named holds; `-1` when the tree has no such list. Rust: `Object::tree_list` |
| `tree_list_get` | `(handle: i32, name_ptr: i32, name_len: i32, index: i32, out: i32) -> i32` | writes the item at `index` (from 0) of the tree's list value so named at `out`, as 16 bytes as `event_send` lists values (a number list's items are numbers, a whole number list's whole numbers, and so on; a text or file item gives its length, its bytes come from `tree_list_text`; an object item its handle, `0` for none); `1` when there is one, `0` past the end |
| `tree_list_text` | `(handle: i32, name_ptr: i32, name_len: i32, index: i32, out: i32, cap: i32) -> i32` | the bytes of the text item at `index`, up to `cap` of them at `out`; its length, `0` for none |
| `tree_list_put` | `(handle: i32, name_ptr: i32, name_len: i32, op: i32, index: i32, value_ptr: i32) -> i32` | changes the tree's list value so named after the step with the value at `value_ptr` (16 bytes, as `event_send` lists values; not a list or map): `op` `0` adds it at the end, `1` inserts it at `index`, `2` puts it in place of the item at `index`; another `op` faults. The item is kept as the list's type holds it (a number rounds in a whole number list); an item of another kind, an index past the end, a full list (1,024 items) or a value that is not a list is an error in the console. `1` when asked, `0` for a negative index. Rust: `Object::tree_list_add`, `tree_list_insert`, `tree_list_set` |
| `tree_list_remove` | `(handle: i32, name_ptr: i32, name_len: i32, index: i32) -> i32` | takes the item at `index` out of the tree's list value after the step, the items after it moving back; past the end is an error in the console. `1` when asked, `0` for a negative index. Rust: `Object::tree_list_remove` |
| `tree_list_clear` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | takes every item out of the tree's list value after the step. Rust: `Object::tree_list_clear` |
| `tree_map_count` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | how many keys the tree's map value so named holds (a tree's maps have text keys); `-1` when the tree has no such map. Rust: `Object::tree_map` |
| `tree_map_key` | `(handle: i32, name_ptr: i32, name_len: i32, index: i32, out: i32, cap: i32) -> i32` | writes up to `cap` bytes of the key at `index` (from 0, in the keys' order: by their bytes) at `out`; its whole length, `-1` past the last |
| `tree_map_get`, `tree_map_text` | `(handle, name_ptr, name_len, index, out: i32) -> i32`, `(…, out, cap: i32) -> i32` | as `tree_list_get` and `tree_list_text`, for the value under the key at `index` |
| `tree_map_put` | `(handle: i32, name_ptr: i32, name_len: i32, key_ptr: i32, key_len: i32, value_ptr: i32) -> i32` | keeps the value at `value_ptr` (16 bytes, as `event_send` lists values; not a list or map) under the key (text, at most 1024 bytes; a longer one faults) in the tree's map value so named after the step, in place of what it held there. The value is kept as the map's type holds it; a value of another kind, a full map (1,024 keys) or a value that is not a map is an error in the console. `1` when asked. Rust: `Object::tree_map_set` |
| `tree_map_remove` | `(handle: i32, name_ptr: i32, name_len: i32, key_ptr: i32, key_len: i32) -> i32` | takes the key and its value out of the tree's map value after the step; a key it does not hold is an error in the console. Rust: `Object::tree_map_remove` |
| `tree_map_clear` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | takes every key out of the tree's map value after the step. Rust: `Object::tree_map_clear` |
| `tree_load` | `(handle: i32, name_ptr: i32, name_len: i32, into_ptr: i32, into_len: i32, map: i32) -> i32` | for visual scripts: makes the list (`map` `0`) or map (not `0`) this script keeps under the name at `into_ptr` (see `list_put`) a copy of the tree's list or map value so named; how many items or keys it copied, or `-1` (and an empty one) when the tree has no such list or map |
| `tree_store` | `(handle: i32, name_ptr: i32, name_len: i32, from_ptr: i32, from_len: i32, map: i32) -> i32` | for visual scripts: sets the tree's list or map value so named, after the step, to a copy of the list (`map` `0`) or map this script keeps under the name at `from_ptr`, as `tree_set_*` sets a value; a map with keys that are not text faults. `1` when asked |
| `tree_finish` | `(handle: i32, succeeded: i32) -> i32` | finishes the Run Function task the object's tree waits on (Finishes: When the Script Says) as succeeded (not `0`) or failed, after the step; nothing when none waits. While the object's own tree calls the script with Run Function, this, the `tree_set_*`, `tree_list_*`, `tree_map_*` and `tree_store` changes count at once: the tree goes on with them in the same tick. Rust: `Object::finish_tree_task` |
| `ui_set_text` | `(handle: i32, name_ptr: i32, name_len: i32, text_ptr: i32, text_len: i32) -> i32` | sets the text of the element named so (up to 64 bytes) in the object's Interface after the step, up to 4096 bytes; `1` when asked, `0` when this call already asked 64 times; a name no element has changes nothing. Rust: `Object::set_interface_text` |
| `ui_set_value` | `(handle: i32, name_ptr: i32, name_len: i32, value: f64) -> i32` | sets an element's value after the step: a toggle's state (0 or 1), a slider's number, a progress bar's fill (0 to 1); a value that is not finite is a fault; as `ui_set_text`; Rust: `Object::set_interface_value` |
| `ui_value` | `(handle: i32, name_ptr: i32, name_len: i32) -> f64` | the value of the element named so in the object's Interface as it shows (a toggle's 0 or 1, a slider's number, a progress bar's fill, a bound game value, a list's scroll); NaN when it has no such element. Rust: `Object::interface_value` |
| `ui_text` | `(handle: i32, name_ptr: i32, name_len: i32, out: i32, cap: i32) -> i32` | writes up to `cap` bytes of the element's text as it shows (what the player typed into a text field, too) and returns its full length; `-1` when there is no such element. Rust: `Object::interface_text` |
| `ui_add` | `(handle: i32, into_ptr: i32, into_len: i32, what_ptr: i32, what_len: i32, name_ptr: i32, name_len: i32) -> i32` | after the step, adds an element named so (1 to 48 bytes, no `:`) into the element named by `into` (empty for the root): `what` is a kind (`button`, `text`, `progress`...) or a layout file (`.bui`, up to 512 bytes) used as a part, whose elements are then named `<name>/<element>`; one that cannot be made is logged. `1` when asked, `0` when this call already asked 64 times. Rust: `Object::add_interface_element` |
| `ui_remove` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | after the step, removes the element named so, with what it holds; as `ui_add`; Rust: `Object::remove_interface_element` |
| `ui_show` | `(handle: i32, name_ptr: i32, name_len: i32, visible: i32) -> i32` | shows (`1`) or hides (`0`) an element after the step, or the whole interface when the name is empty; as `ui_set_text`; Rust: `Object::show_interface` |
| `ui_set_style` | `(handle: i32, name_ptr: i32, name_len: i32, property_ptr: i32, property_len: i32, value_ptr: i32, value_len: i32) -> i32` | after the step, sets one style property (up to 64 bytes, as style files name it: `background`, `borderColor`...) of the element named so to the value (up to 128 bytes), over what its layout and style files say; an empty value puts back what they say. A property or value that does not read is an error in the console. As `ui_set_text`; Rust: `Object::set_interface_style` |
| `ui_class` | `(handle: i32, name_ptr: i32, name_len: i32, class_ptr: i32, class_len: i32, mode: i32) -> i32` | after the step, takes the class (1 to 64 bytes, no spaces) off the element (`mode` `0`), adds it (`1`) or makes it the element's only class (`2`; none when the class is empty), so the style rules of that class apply to it or stop; another mode faults, a class that is not one is an error in the console. As `ui_set_text`; Rust: `Object::add_interface_class`, `remove_interface_class`, `set_interface_class` |
| `ui_focus` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | after the step, moves the keyboard and gamepad focus of the object's Interface to the element named so; the object's scripts hear `focused:<name>` with the next messages, as when the player moves the focus. As `ui_set_text`; Rust: `Object::focus_interface` |
| `sound_play` | `(handle: i32) -> i32` | plays the object's Audio Source after the step; `1` when asked, `0` when this call already asked 64 times |
| `sound_stop` | `(handle: i32) -> i32` | stops the sounds the object plays, after the step; `1` or `0` as above |
| `timeline_play` | `(handle: i32) -> i32` | plays the object's Keyframe Animation (its `.btimeline` file, on the parts of the prefab it is the root of) from its start, after the step; `1` or `0` as above. Rust: `Object::play_keyframes` |
| `timeline_stop` | `(handle: i32) -> i32` | stops the object's Keyframe Animation where it is, after the step; `1` or `0` as above. Rust: `Object::stop_keyframes` |
| `cutscene_play` | `(handle: i32) -> i32` | plays the cutscene of the object's Cutscene Player from its start, after the step; the object's scripts hear `cutsceneStarted`. `1` or `0` as above. Rust: `Object::play_cutscene` |
| `cutscene_stop` | `(handle: i32) -> i32` | stops it where it is, after the step: the scene's own camera shows again and the sounds it started stop; no `cutsceneFinished`. Rust: `Object::stop_cutscene` |
| `cutscene_pause` | `(handle: i32, paused: i32) -> i32` | pauses it where it is (not `0`), keeping its camera, or goes on with it (`0`), after the step. Rust: `Object::pause_cutscene` |
| `cutscene_seek` | `(handle: i32, seconds: f32) -> i32` | moves it to `seconds` from its start (below 0 is 0, past its end its end), after the step; a value that is not finite faults. Going forward sends the messages and calls of its event tracks it passes, in order, and plays none of its sounds; going back sends nothing. Rust: `Object::seek_cutscene` |
| `cutscene_playing` | `(handle: i32) -> i32` | `1` while its cutscene plays, as of the last step; `0` once stopped, paused or at its end (also while it holds its last moment). Rust: `Object::cutscene_playing` |
| `sound_play_at` | `(path_ptr: i32, path_len: i32, x: f32, y: f32, z: f32, volume: f32) -> i32` | plays a sound file (relative to the project folder) once from a world position after the step, at a volume from 0 to 4; `1` or `0` as above |
| `scene_load` | `(path_ptr: i32, path_len: i32, additive: i32) -> i32` | asks to load a `.bscene` file (relative to the project folder) after the step, once the content packs it needs are there (see *Content packs*): in place of the playing scene (every script starts again with the game's state kept; physics starts over), or, when `additive` is not `0`, its objects join the playing scene and their scripts init and start. `1` when asked, `0` when this call already asked 64 times |
| `scene_unload` | `(path_ptr: i32, path_len: i32) -> i32` | asks to remove, after the step, the objects of the scenes added from that file while playing; `1` or `0` as above |
| `destroy` | `(handle: i32) -> i32` | asks to delete the object and its children after the step; `1` or `0` as for `spawn` |
| `send` | `(handle: i32, name_ptr: i32, name_len: i32, value: f32) -> i32` | sends a message (a name of 1 to 64 bytes and a finite number) to the scripts of the object, or of every object when `handle` is `-1`; `1` when sent, `0` when this call already sent 64 |
| `message_is` | `(name_ptr: i32, name_len: i32) -> i32` | during `bayleaf_message`, `1` when the message has this name, else `0` |
| `message_name` | `(out: i32, cap: i32) -> i32` | during `bayleaf_message`, writes up to `cap` bytes of the message's name and returns its full length; `0` outside it |
| `event_send` | `(handle, name_ptr, name_len, values_ptr, count: i32) -> i32` | triggers an event: a message named `name` with values, to the object with `handle` (`-1` every object), after this step; `values_ptr` lists `count` values of 16 bytes each, a kind then three words: `0` number (`f32`), `1` whole number (`i32`), `2` true/false (`i32`), `3` vector (three `f32`), `4` text (pointer and length), `5` object (handle, `0` none), `6` a list and `7` a map this script keeps (its name's pointer and length; the host copies it as it is then). At most 16 values and 4096 bytes of text each. `1` when sent, `0` when this call sent too many |
| `event_number`, `event_whole`, `event_flag`, `event_object` | `(index: i32) -> f32 / i32` | during `bayleaf_message`, value `index` of the event being delivered: a number (a whole number converts), a whole number, `1` for true, an object's handle (`0` once it is gone); zero for a value of another kind or none |
| `event_vector` | `(index, part: i32) -> f32` | part `0`, `1` or `2` of vector value `index` |
| `event_text` | `(index, out, cap: i32) -> i32` | writes up to `cap` bytes of text value `index` and returns its full length |
| `script_component` | `(handle, name_ptr, name_len: i32) -> i32` | the place plus one of the first script named `name` (as the Inspector shows it) on the object with `handle`, else of the first that derives from it (see `component_is`): with the handle, a *component*; `0` for none |
| `component_count` | `(handle: i32) -> i32` | how many scripts the object with `handle` has, so its components are places `1` to that number; `0` for none and for a handle that names no object. Added after `component_is`: modules that do not import it load as before |
| `self_component` | `() -> i32` | this script's place plus one among its object's scripts |
| `event_send_to` | `(handle, script, name_ptr, name_len, values_ptr, count: i32) -> i32` | as `event_send`, to that one script of the object (`script`: its place plus one); nothing when the component is none or gone |
| `event_subscribe`, `event_unsubscribe` | `(handle, script, name_ptr, name_len: i32) -> i32` | from now on, this script hears event `name` whenever it happens on the component, until it unsubscribes; it arrives in `bayleaf_message` as `<the component's script>/<name>`, with the event's values |
| `event_source`, `event_source_component` | `() -> i32` | while a subscriber hears an event, the handle of the object it happened on and its script's place plus one; `0` otherwise |
| `event_keep` | `(index, map, name_ptr, name_len: i32) -> i32` | while an event is delivered, makes the list (`map` `0`) or map (`1`) it brings as value `index` one this script keeps under `name`, in place of one of that name (empty when the value is not one); visual scripts keep each one under a name no variable has, as their On Event begins |
| `list_put` | `(name_ptr, name_len, op, index, value_ptr: i32) -> i32` | the list `name` this script keeps (made the first time it is named: empty, or as the list property or variable of that name starts; at most 64 lists and maps per script) gets the value at `value_ptr` (16 bytes, as `event_send` lists values): `op` `0` at the end, `1` inserted at `index`, `2` in place of the item at `index`. `1` when it changed, `0` for an index past the end. A list of 65,536 items, or a name that is a map's, stops the script |
| `list_remove` | `(name_ptr, name_len, index: i32) -> i32` | takes the item at `index` out; `1` when there was one |
| `list_clear`, `list_len` | `(name_ptr, name_len: i32)`, `-> i32` | empties the list; how many items it holds |
| `list_get` | `(name_ptr, name_len, index, out: i32) -> i32` | writes the item at `index` to `out` as 16 bytes (a text gives its length, its bytes come from `list_text`); `1` when there is one, `0` past the end |
| `list_text` | `(name_ptr, name_len, index, out, cap: i32) -> i32` | the bytes of the text item at `index`, up to `cap` of them at `out`; its length, `0` for none |
| `list_find` | `(name_ptr, name_len, value_ptr: i32) -> i32` | the index of the first item equal to the value at `value_ptr`; `-1` for none |
| `map_put` | `(name_ptr, name_len, key_ptr, value_ptr: i32) -> i32` | the map `name` keeps the value at `value_ptr` under the key at `key_ptr`, both 16 bytes as `event_send` lists values (a key of any type but a list or map: text keys are ordered by their bytes, numbers by size, objects by id), in place of what was there; as for lists, at most 65,536 keys, and a name that is a list's stops the script. An object key that is none puts nothing (`0`) |
| `map_remove` | `(name_ptr, name_len, key_ptr: i32) -> i32` | takes the key out; `1` when it was there |
| `map_clear`, `map_count` | `(name_ptr, name_len: i32)`, `-> i32` | empties the map; how many keys it holds |
| `map_get`, `map_text` | `(name_ptr, name_len, key_ptr, out: i32) -> i32`, `(…, out, cap: i32) -> i32` | as `list_get` and `list_text`, for the value under the key |
| `map_next`, `map_next_text` | `(name_ptr, name_len, after_ptr, out: i32) -> i32`, `(name_ptr, name_len, after_ptr, out, cap: i32) -> i32` | the map's first key in key order (`after_ptr` below 0), or the first key after the one at `after_ptr`: written at `out` as a 16-byte value (`1`; `0` when there is none), a text key giving its length; `map_next_text` gives a text key's bytes, up to `cap` at `out`, and its length. Going on from a key, not by place, keeps a walk through the map right when keys come and go on the way |
| `math_pow` | `(base: f32, exponent: f32) -> f32` | `base` to the power of `exponent`, for visual scripts' Power (WebAssembly has no instruction for it); Rust scripts use `f32::powf` |
| `wheel` | `() -> f32` | mouse wheel notches turned since the last step over the game view, +up (away from the player); `0` while the pointer is outside the view or over an interface element that takes it. Rust: `wheel()` |
| `pointer_lock` | `(on: i32) -> i32` | asks to lock the pointer to the game (`1`: hidden and held over the game view, for looking around by the mouse) or to free it (`0`), after the step. The editor holds it only while the Game view has the focus, the player while its window has; Esc always frees it, and the game has to ask again. `0` when this call already asked too much. Rust: `set_pointer_lock(on)` |
| `pointer_locked` | `() -> i32` | `1` while the pointer is locked to the game (as the step began). Rust: `pointer_locked()` |
| `pointer_motion` | `(out: i32) -> i32` | writes 2 `f32`: how far the mouse itself moved since the last step, in about pixels (+Y up), unclamped and also while the pointer is locked; zeros while the pointer is outside the view and not locked. Returns `1` while locked. While locked the movement bindings (`mouse:MoveX+` ...) follow this motion across the view, as the pointer would have moved. Rust: `pointer_motion()` |
| `pointer_over_interface` | `() -> i32` | `1` while the pointer is over an interface element that takes it (its mouse buttons then read `0` here); Rust: `pointer_over_interface()` |
| `apply_impulse` | `(handle: i32, x: f32, y: f32, z: f32) -> i32` | pushes the object's dynamic physics body by an impulse in world space, after the step; `1` when asked, `0` when this call already asked 64 times |
| `set_velocity` | `(handle: i32, x: f32, y: f32, z: f32) -> i32` | sets the body's velocity (world units per second) after the step; `1` or `0` as above |
| `action` | `(name_ptr: i32, name_len: i32) -> f32` | an input action's value by its kind: a trigger `1` in the step it goes down, held `1` while down, value how far it is pressed, 0 to 1 (the strongest of its key, mouse, gamepad button and stick bindings; sticks past a dead zone of 0.15; a mouse movement binding, `mouse:MoveX+` to `mouse:MoveY-`, counts fully when the pointer moves 0.05 of its -1 to 1 range in a step; `mouse:WheelUp` and `mouse:WheelDown` read 1 in a step the wheel turns that way; `mouse:DeltaX` and `mouse:DeltaY` read the mouse's own motion as `pointer_motion` does, signed and unclamped, and the binding farthest from 0 wins). Name it `Jump` for the active map or `Player/Jump`; an action of a map that is not active, or an unknown one, reads `0`. The script's object's own Input Map (an Input Map component) answers before the project's |
| `action_state` | `(name_ptr: i32, name_len: i32) -> i32` | how an input action stands, whatever its kind, in bits: `1` held (a value action past half), `2` went down in this step, `4` came up in this step; `0` for an action of a map that is not active, or an unknown one. Rust: `action_down`, `action_pressed`, `action_released` |
| `input_map_set` | `(handle: i32, name_ptr: i32, name_len: i32) -> i32` | makes a map active: the project's Input Map (`handle` 0) or an object's own; `1` when it has that map, else `0`. Only the active map's actions read |
| `data_get` | `(file_ptr: i32, file_len: i32, field_ptr: i32, field_len: i32, out: i32) -> i32` | writes 3 `f32` of a field of a data file (see Data files): a number, whole number or true/false in the first, a vector or colour in all three. `1` when the file has that field holding one value of those types, else `0` (and zeros) |
| `data_text` | `(file_ptr, file_len, field_ptr, field_len, out: i32, cap: i32) -> i32` | copies at most `cap` bytes of a text field (text, an object's name, a file's path) and returns its whole length; `-1` when there is no such text field |
| `data_len` | `(file_ptr, file_len, field_ptr, field_len) -> i32` | how many items a list field has, or entries a map field; `-1` for none |
| `data_item` | `(file_ptr, file_len, field_ptr, field_len, index: i32, out: i32) -> i32` | as `data_get`, for item `index` (from 0) of a list field |
| `data_item_text` | `(file_ptr, file_len, field_ptr, field_len, index: i32, out: i32, cap: i32) -> i32` | as `data_text`, for item `index` of a list field |
| `data_key` | `(file_ptr, file_len, field_ptr, field_len, index: i32, out: i32, cap: i32) -> i32` | as `data_text`, the `index`-th key (in order) of a map field, as the scene writes keys (`3`, `true`, `1,2,3`, text) |
| `data_entry` | `(file_ptr, file_len, field_ptr, field_len, key_ptr: i32, key_len: i32, out: i32) -> i32` | as `data_get`, for the value under a key of a map field |
| `data_entry_text` | `(file_ptr, file_len, field_ptr, field_len, key_ptr: i32, key_len: i32, out: i32, cap: i32) -> i32` | as `data_text`, for the value under a key of a map field |
| `character_walk` | `(handle: i32, x: f32, y: f32, z: f32) -> i32` | sets the object's Character walking velocity (world units per second) after the step; it keeps walking until changed. `1` when asked, `0` when this call already asked 64 times |
| `character_jump` | `(handle: i32, speed: f32) -> i32` | makes the Character jump with an upward speed after the step, if it stands on something |
| `character_drop_through` | `(handle: i32, seconds: f32) -> i32` | lets the Character 2D drop down through the one-way colliders and one-way tiles it stands on or meets, for `seconds` after the step (at most 5; once inside one it goes on through). As `character_walk` for the result. Rust: `Object::drop_through` |
| `gravity` | `(out: i32) -> i32` | writes 3 `f32`: the gravity physics uses (the project's Physics setting), in world units per second squared; returns `1`, or `0` with zeros when no physics world runs (physics off, or neither physics module on). Rust: `gravity()` |
| `character_grounded` | `(handle: i32) -> i32` | `1` while the Character stands on something (as the step began), else `0` |
| `character_velocity` | `(handle: i32, out: i32) -> i32` | writes 3 `f32`: the velocity the Character carries from step to step (what jumps, gravity and pushes gave it, without its walking), as the step began; returns `1`, or `0` with zeros when the object is not a Character. Rust: `Object::character_velocity` |
| `character_set_velocity` | `(handle: i32, x: f32, y: f32, z: f32) -> i32` | sets the velocity the Character carries after the step, in any direction, in the air or not (upward speed lifts it off the ground); gravity keeps adding to it, and the part going into something that stops it (a ceiling, a wall, the ground) ends there. A 2D Character keeps X and Y. Rust: `Object::set_character_velocity` |
| `character_push` | `(handle: i32, x: f32, y: f32, z: f32) -> i32` | as `character_set_velocity`, but adds to what the Character carries: pushes in one step add up. Rust: `Object::push_character` |
| `nav_move_to` | `(handle: i32, x: f32, y: f32, z: f32) -> i32` | sends the object's Navigation Agent to the point (world space) along a path on the baked ground, after the step; it walks round other agents and crosses open links. `1` when asked, `0` when this call already asked 64 times; an object without a Navigation Agent says so in the console. Rust: `Object::move_to` |
| `nav_stop` | `(handle: i32) -> i32` | stops the object's Navigation Agent after the step; it slows to a halt where it is (in the middle of a jump, where it lands). As `nav_move_to` for the result. Rust: `Object::stop_moving` |
| `nav_status` | `(handle: i32) -> i32` | where the object's Navigation Agent stands with its last `nav_move_to`, as the step began: `0` idle (or not an agent), `1` moving, `2` arrived, `3` no path there (also when a door or link on its way shuts and no other way is left; while one is left it goes that way, still `1`). No such object is a fault. Rust: `Object::navigation` |
| `nav_path` | `(at: i32, out: i32, cap: i32) -> i32` | finds a path on the baked ground: reads 6 `f32` at `at` (from xyz, to xyz), gives how many corners the path has (the start, each turn, each link's ends, the end) and writes up to `cap` of them as 3 `f32` each at `out`; `-1` when there is no path (no baked ground near either point, or no way between). Paths keep an agent's radius (the area's Agent Radius) from walls. Points that are not finite, or a `cap` below 0 or over 4096, is a fault. Rust: `find_path` |
| `velocity_of` | `(handle: i32, out: i32) -> i32` | writes 3 `f32`: the body's velocity as the step began; returns `1` when the object has a body, else `0` (and writes zeros) |
| `spline_sample` | `(handle: i32, distance: f32, out: i32) -> i32` | writes 10 `f32`: where the object's Spline is `distance` world units along it from its first point (round again on a closed spline, held at the ends of an open one), in world space as the step began: the point xyz, the direction it runs there xyz (unit length), its up xyz (unit length, square to the direction, as near to +Y as that allows), then the whole spline's length; returns `1` when the object has a Spline and the project's Splines module is on, else `0` (and writes zeros). A distance that is not finite is a fault. Rust: `Object::spline_at`, `Object::spline_length`; visual scripts: Point on Spline, Spline Length |
| `raycast` | `(ox, oy, oz, dx, dy, dz, max: f32, out: i32) -> i32` | the handle of the first collider a ray from the origin along the direction hits within `max` world units (this script's object is left out), or `0`; writes 4 `f32`: distance and hit point xyz. Rays meet colliders only, as physics does: a Collider's shape (a Mesh Collider's model triangles, a Convex Collider's convex shape around its model, a box of its size when the model cannot be read), a Character's capsule, a Collider 2D's shape and a Tile Map's solid tiles. Triggers, and meshes and sprites without a collider, are left out. Objects are as the step began |
| `sweep` | `(in: i32, out: i32) -> i32` | as `raycast` for a ball moving along the ray: reads 8 `f32` at `in` (origin xyz, direction xyz, radius, max) and gives the handle of the first object the ball touches, or `0`; writes 4 `f32`: how far its centre went and the point where it touched. A ball that starts touching a shape hits it at 0; 2D colliders, endless along Z, meet it as a circle; a Mesh or Convex Collider meets it as the box around its model. A radius of 0 is the ray `raycast` casts; a radius or distance below 0, or a direction of zero, is a fault |
| `overlap` | `(kind, layers, in, out, cap: i32) -> i32` | the colliders on the `layers` (one bit a layer, `-1` all; see `layer_mask`) an area touches or holds: reads 9 `f32` at `in` (centre xyz, size xyz, rotation xyz in degrees as a transform's); `kind` `0` is a ball (size x its radius), `1` a box (size its whole size), `2` an upright capsule before it is turned (size x its radius, y its whole height). Gives how many objects there are and writes up to `cap` of their handles (`i32`) at `out`, in hierarchy order. Only colliders count: a Collider (not a trigger), a Character's capsule, a Tile Map's solid tiles; a mesh or sprite without one does not, nor this script's own object. 2D colliders, endless along Z, are met at any depth. Objects are as the step began. A kind not listed, a size of 0 or less, numbers that are not finite or a `cap` below 0 is a fault |
| `raycast_all` | `(in, layers, out, cap: i32) -> i32` | every collider on the `layers` (as `overlap` counts them) a ray meets, or a ball moving along it: reads 8 `f32` at `in` as `sweep` does (origin xyz, direction xyz, radius, max). Gives how many there are and writes up to `cap` hits of 20 bytes at `out`, nearest first, each the handle (`i32`) then the distance, and the hit point xyz (`f32`) where the ray or ball first meets it. Faults as `sweep` does, and for a `cap` below 0 |
| `layer_of` | `(handle: i32) -> i32` | the layer the object is on as the step began, 0 to 31 (0, Default, for one without a layer); no such object is a fault |
| `layer_set` | `(handle: i32, layer: i32) -> i32` | puts the object on a layer after the step; `1` when asked, `0` when this call already asked 64 times. Physics meets only the layers Project Settings > Layers says meet. A layer outside 0 to 31, or no such object, is a fault |
| `active_of` | `(handle: i32) -> i32` | `1` when the object's own Active switch is on, `0` when it is off, as the step began; no such object is a fault. Rust: `Object::active`; visual scripts: Is Active (Active) |
| `active_in_world` | `(handle: i32) -> i32` | `1` when the object is on in the world (it and every object above it switched on), else `0`, as the step began; no such object is a fault. Rust: `Object::active_in_world`; visual scripts: Is Active (Active in World) |
| `active_set` | `(handle: i32, on: i32) -> i32` | switches the object on (`on` not 0) or off after the step, and everything under it with it; `1` when asked, `0` when this call already asked 64 times. A handle found while the object is off (by name, kind or tag, or kept from before) switches it on again. No such object is a fault. Rust: `Object::set_active`; visual scripts: Set Active |
| `sprite_image` | `(handle: i32, ptr: i32, len: i32) -> i32` | shows another image on the object's Sprite after the step, all of it: a PNG or JPEG relative to the project folder (`\` reads as `/`; at most 512 bytes), or empty for none; the scene's file does not change. In a game exported with its sprites' images packed into sheets, an image that was packed shows from its sheet, its Region set to its part of it (the export writes where each image went to `sheets/index.json`); in the editor, and for an image that was not packed, the sprite shows the image itself. `1` when asked, `0` when this call already asked 64 times; an object without a Sprite says so in the console. Another kind of file, or no such object, is a fault. Rust: `Object::set_sprite_image`; visual scripts: Set Sprite Image |
| `picture_refresh` | `(handle: i32) -> i32` | asks the camera on the object to draw its Camera Picture again at the next frame drawn, as `picture.refresh` does: for a picture drawn When Asked (pictures drawn every frame or every few frames are drawn then anyway). `1` when asked, `0` when this call already asked 64 times; an object whose camera has no Camera Picture that is on and names a file says so in the console. No such object is a fault. Added after `sprite_image`: modules that do not import it load as before. Rust: `Object::refresh_picture`; visual scripts: Draw Camera Picture Again |
| `layer_named` | `(ptr, len: i32) -> i32` | the number of the project's layer with this name (letter case aside), or `-1` when it has none. Layers 0, 1 and 2 are always Default, Player and Triggers |
| `layer_name` | `(layer, out, cap: i32) -> i32` | copies at most `cap` bytes of a layer's name and returns its whole length; `0` for a layer the project has not named |
| `layer_mask` | `(ptr, len: i32) -> i32` | the bits of the layers named in a comma-separated list, for `overlap` and `raycast_all`; `-1` (every layer) for an empty list. A name the project has not given is a fault that says which |
| `lighting_get` | `(f_ptr: i32, f_len: i32, out: i32) -> i32` | writes 3 `f32`: a value of the scene's lighting as the step began, the way `component_get` writes a field: `skyColor`, `horizonColor`, `groundColor`, `sunColor` (colours), `ambient`, `fogDistance`, `sunIntensity` (numbers), `showSky`, `sun` (true/false) or `sunRotation` (the sun's direction as an object's rotation, in degrees). The lighting is the scene's lighting asset (or, in scenes not moved to one, its first Environment, without a sun) until a script changes it. `1` for one of these names, else `0` (and zeros) |
| `lighting_set` | `(f_ptr: i32, f_len: i32, ptr: i32) -> i32` | reads 3 `f32` and asks to set that value after the step, the way `lighting_get` reads it; it lasts until play stops, and the asset does not change. A value out of its range (as the lighting file takes it) is refused with a line in the console. `1` when asked; `0` for another name or after 64 asks in one call. Non-finite numbers are an error |
| `pad_connected` | `() -> i32` | `1` while a gamepad is connected (the first one), else `0` |
| `pad_axis` | `(index: i32) -> f32` | `0` left stick x, `1` left stick y, `2` right stick x, `3` right stick y (-1 to 1, y up), `4` left trigger, `5` right trigger (0 to 1); `0` without a gamepad or for another index |
| `pad_button` | `(index: i32) -> i32` | `1` while the button is held: 0 South, 1 East, 2 West, 3 North, 4 LeftBumper, 5 RightBumper, 6 LeftTrigger, 7 RightTrigger, 8 Select, 9 Start, 10 LeftStick, 11 RightStick, 12 Up, 13 Down, 14 Left, 15 Right |
| `state_get` | `(scope: i32, handle: i32, name_ptr: i32, name_len: i32, out: i32) -> i32` | reads a value of the game's state (`scope` 0), a player's (`scope` 1: the player object's handle, `0` for the first player, `-1` for none) or a saved one (`scope` 2, `handle` 0): writes one `f64` and returns `1` when it is set, else `0` (and writes 0). The game's and players' state start empty when play starts; saved values come from the project's `saves/progress.json` |
| `state_set` | `(scope: i32, handle: i32, name_ptr: i32, name_len: i32, value: f64) -> i32` | sets a value at once, seen by every script; `1` when set, `0` for an empty name, a number that is not finite, a state already holding 1024 values, or no such player (handle `-1`, or an object without Player Control); a name over 64 bytes is a fault. Saved values are written to the project when play stops or the game ends |
| `game_end` | `(won: i32) -> i32` | ends the game, won (`1`) or lost (`0`); `1` when this ended it, `0` when it had already ended. Every script then gets the message `gameWon` or `gameLost` |

### Data files

A data file (`.bdata`) holds values that scripts and scenes share instead of copying them into
every object: an enemy type's settings, a weapon's numbers, a level's list of waves. Its shape
(`.bshape`) declares the fields, each with a name, a type (the property types below, lists and maps
of them) and a default, and how the Inspector shows it (a label, a hint, a group, a range, a slider,
and `overridable` as in a script's layout, shape version 4); the file keeps the values that differ
from the defaults. The `data_*`
imports name a data file by its path from the project folder (`data/goblin.bdata`; `\` reads as
`/`) and a field by its name. Every data file of the project is read when play starts, as it was
saved; a field the file does not set, or sets to a value that no longer fits it, reads as the
shape's default. Play never writes data files, and a file changed while playing is read at the next
start. A file the project lacks, or a field its shape lacks, reads as nothing (`0`, `-1`). A text of
a data file (a text field, or a text item of a list or map, and a field's default) holds up to
65536 bytes (64 KiB), longer than a script property's 1024, so a file can keep a dialogue's lines;
a map's keys and objects' names keep 1024 bytes, and a whole file at most 4 MiB (data file version
2 and shape version 5; older files still read). The `data_*_text` imports give the whole text's
length, so a script asks again with room for all of it. Rust:
`data(path)` and `property_data(name)` give a `Data`, whose `number`, `whole`, `flag`, `vector`,
`text`, `data`, `len`, `number_at`, `text_at`, `key_at`, `number_for` and `text_for` read fields.

### Game text

The game's own words in its languages live in text tables (`.btext`): keys such as `menu.start`,
each with a text per language code. Play reads every table of the project when it starts, and a
key means the same text whichever table holds it. The game plays in one of the project's languages
(the Game Text panel's Languages): the player's choice from an earlier play, else the system's
language (or one of its family) when the project offers it, else the default language.

| Import | Signature | What it does |
| --- | --- | --- |
| `text_get` | `(key_ptr: i32, key_len: i32, out: i32, cap: i32) -> i32` | writes up to `cap` bytes of the key's text in the language the game plays in (else the default language's, else the key itself) and returns its full length. Placeholders (`{name}`) are left as written. A key over 128 bytes is a fault. Rust: `game_text`, `game_text_with` (fills placeholders, as interfaces do) |
| `text_count` | `(key_ptr: i32, key_len: i32, count: i32, out: i32, cap: i32) -> i32` | as `text_get`, for a counted text: the key of the plural form the language uses for `count` (`apples.one`, `apples.few`, … by our own table of each language's rule; `zero`, `one`, `two`, `few`, `many`, `other`), else the key's `.other`, else the key itself, tried in the language the game plays in and then in the default language, with `{count}` filled in. A key over 128 bytes is a fault. Rust: `game_text_count`; visual scripts: Game Text by Count |
| `language_get` | `(out: i32, cap: i32) -> i32` | writes up to `cap` bytes of the code of the language the game plays in (`en`, `pt-BR`) and returns its full length. Rust: `language` |
| `language_at` | `(index: i32, out: i32, cap: i32) -> i32` | the project's language at `index` (0 up, in Project Settings' order), as `language_get` writes it; `-1` past the last. Rust: `languages` |
| `language_set` | `(ptr: i32, len: i32) -> i32` | plays in that language from now on (game text and interfaces follow at once, and the game keeps the choice for its next plays); `1` when the project offers it (in any letter case), else `0` and nothing changes. A code over 35 bytes is a fault. Rust: `set_language` |

### Sound groups

Every sound plays into one of the project's sound groups (Project Settings > Sound: Master, and
Music, Effects and Voices in it, and the project's own). A game's settings menu changes their
volumes: the sounds follow at once, and the game keeps the volumes in the project's
`saves/sound.json` for its next plays.

| Import | Signature | What it does |
| --- | --- | --- |
| `sound_group_volume` | `(ptr: i32, len: i32) -> f32` | the group's volume as the game's settings have it, from 0 to 1; `-1` when the project has no group so named (letter case counts). A name over 128 bytes is a fault. Rust: `group_volume` (`None` for no such group). Visual: Group Volume (0 for no such group) |
| `sound_group_set_volume` | `(ptr: i32, len: i32, volume: f32) -> i32` | sets the group's volume (clamped to 0 to 1) from now on; `1` when the project has the group, else `0` and nothing changes. A name over 128 bytes, or a volume that is not finite, is a fault. Rust: `set_group_volume`. Visual: Set Group Volume |

### Content packs

An exported game's files are in content packs (Project Settings > Packs): the base pack is always
there, and a named pack is loaded when a scene that lists it loads (`scene_load` waits for its
packs, the scene playing going on until they have arrived) or when a script loads it ahead. A
pack loads on a worker thread; a pack loaded by hand stays until a script unloads it (and, when
another pack loaded by hand builds on it, until that one is unloaded too), and one a loaded scene
uses stays while the scene does. The scenes of packs installed after the game (extra content)
are listed by `added_scene`, and load by their path as any scene does. Every script gets the message `packLoaded` (value
0) when a pack has arrived. The packs a script reads are those of the game as the step began, by
name (letter case counts). Packs load only in an exported game and in the editor's Play with
packs as exported; elsewhere every file is there, and every pack the project names reads as
loaded (loading and unloading then do nothing, and the console says so once).

| Import | Signature | What it does |
| --- | --- | --- |
| `pack_load` | `(ptr: i32, len: i32) -> i32` | after the step, starts loading the pack (and those it builds on), held by hand until `pack_unload`; `1` when asked, `0` for a pack the game does not have, during a drawing event, or after 64 asks in one call. A name over 256 bytes is a fault. Rust: `load_pack`. Visual: Load Pack |
| `pack_unload` | `(ptr: i32, len: i32) -> i32` | after the step, lets go of the pack loaded by hand; it is unloaded once nothing else holds it. While a loaded scene uses it, it stays and the console names the scene. `1` or `0` as `pack_load`. Rust: `unload_pack`. Visual: Unload Pack |
| `pack_progress` | `(ptr: i32, len: i32) -> f32` | how far the pack is loaded, from 0 to 1 (1 only once it is); `-1` for a pack the game does not have. A name over 256 bytes is a fault. Rust: `pack_progress`, `pack_loaded`. Visual: Pack Progress (0 for no such pack) |
| `scene_load_progress` | `() -> f32` | while a `scene_load` waits for its packs, how far they are, from 0 to 1, for a loading screen; `-1` while none waits. Rust: `scene_load_progress`. Visual: Scene Load Progress |
| `added_scene` | `(index: i32, field: i32, out: i32, cap: i32) -> i32` | the scenes of the packs installed after the game (added to it, or newer versions of packs it was exported with), as the game found them as it started, pack by pack in name order: with `index` below 0, how many there are. Otherwise writes up to `cap` bytes of a field of the scene at `index`: `field` 0 its path in the game (for `scene_load`, which loads its pack with it), 1 the pack holding it, and returns its full length; `-1` past the last. Another field is a fault. None in the editor and in a browser. Rust: `added_scenes`. Visual: Added Scenes |

### Save games

A save slot keeps the state of the playing game under a name, in the project's
`saves/slots/<name>.bsave` (an exported game's own folder, beside its saved values). An object with
a **Saved Object** is kept: its components (all, or those it names; never its Saved Object or its
scripts), its scripts' properties (all, or those it names; lists and maps are not kept), and how
fast its body moves. A copy of a prefab placed while playing is kept, and placed again on a load
with the ids it had, when its top object has a Saved Object that keeps placed copies; an object
of the scene whose Saved Object says so stays removed once it is. The game's and players' values
are kept too; saved values (`state_*` scope 2) are not, as they last between plays anyway.

A slot name is 1 to 64 bytes of letters, digits, spaces, `-`, `_` and `.`, starting with a letter
or digit and not ending in a space or `.`; names such as `CON` that a system keeps for itself are
refused. Saves, loads and deletes happen after the step, in the order asked. Loading starts the
slot's scene again (as it was when play started, if it is that scene), gives its objects the state
kept, and then every script gets the message `gameLoaded` (value 0). The slots a script lists are
those of the project as the step began, newest first; a slot saved or deleted in a step is listed
from the next.

| Import | Signature | What it does |
| --- | --- | --- |
| `save_slot` | `(name_ptr: i32, name_len: i32, label_ptr: i32, label_len: i32, flags: i32) -> i32` | asks to save the game to the slot after the step, over one of that name, with a label for a list of saves to show; flags bit 0 adds a small picture of the game (160 x 90). `1` when asked; `0` for a name that cannot be a slot's, a label with a control character, or after 64 asks in one call. A name over 64 bytes or a label over 256 is a fault. Rust: `save_game`, `save_game_with_picture` |
| `load_slot` | `(ptr: i32, len: i32) -> i32` | asks to load the slot after the step; `1` when asked, `0` for a slot not listed (in any letter case). A name over 64 bytes is a fault. Rust: `load_game` |
| `delete_slot` | `(ptr: i32, len: i32) -> i32` | asks to delete the slot after the step, as `load_slot` asks. Rust: `delete_save` |
| `list_slots` | `(index: i32, field: i32, out: i32, cap: i32) -> i32` | with `index` below 0, the number of slots. Otherwise writes up to `cap` bytes of a field of the slot at `index` (newest first): `field` 0 its name, 1 its label, 2 when it was saved (RFC 3339 in UTC, `2026-12-15T10:30:00Z`), and returns its full length; `-1` past the last slot. Another field is a fault. Rust: `save_slots` |

Besides number, whole, bool, vector, color, text and object, a property (and a field) may be of
type `prefab`, `sound`, `material` or `data`: a path from the project folder of a file of that kind
(`.bprefab`, a sound, `.bmaterial`, `.bdata`), or `""` for none. Scripts read it as text
(`property_text`); the Inspector chooses it from the project's files of that kind. Rust:
`Property::Prefab`, `Property::Sound`, `Property::Material`, `Property::Data`.

### Touch

Fingers on the game view (a touch screen, or the web player on a phone) are read as they were when
the step began, at most 10, in the order they went down, each from -1 to 1 (x right, y up) with a
number that stays its own while it is down. Each step also tells the gestures they made:

- a **tap** (a finger down and up within 0.3 s, moving at most 12 points), and a **double tap** (a
  second tap within 0.35 s and 40 points of the first), each in the step it lifts;
- a **long press** (a finger resting 0.5 s), once, in the step it is reached;
- a **drag** (one finger moving: how far this step, in the view's units) and a **swipe** (one finger
  moving 60 points or more within 0.5 s and lifting: its main way);
- a **pinch** (two fingers: how far apart they are now over the last step, above 1 spreading) and a
  **two-finger turn** (radians this step, counterclockwise).

Input Map bindings read them too: `touch:Touching`, `touch:Tap`, `touch:DoubleTap`,
`touch:LongPress`, `touch:SwipeLeft` (`Right`, `Up`, `Down`), `touch:DragX+` (`X-`, `Y+`, `Y-`;
a drag counts fully at 0.05 of the view in a step, as mouse movement does), `touch:PinchOut`,
`touch:PinchIn`, `touch:RotateLeft` and `touch:RotateRight`. On-screen controls (interface sticks and
buttons) are bound by element name: `screen:Jump` reads a button held (or a stick touched),
`screen:Move/X+` (`X-`, `Y+`, `Y-`) how far a stick leans. Fingers that start on an on-screen
control drive it, and scripts do not see them. The Input Map's `touch` settings say whether a finger
also moves the pointer and presses the left mouse button (`mouseFromTouch`, on unless turned off)
and whether the left mouse button acts as a finger (`touchFromMouse`, off unless turned on, for
trying touch games with a mouse).

| Import | Signature | What it does |
| --- | --- | --- |
| `touch_count` | `() -> i32` | how many fingers are on the game view. Rust: `touch_count()` |
| `touch_point` | `(index: i32, out: i32) -> i32` | writes 2 `f32` at `out`: where the finger at `index` is (0 the first down), and returns its number; zeros and `0` past the last. Rust: `touches()` |
| `gesture` | `(kind: i32) -> f32` | this step's gesture value: `0` tap, `1` double tap, `2` long press (each `1` or `0`), `3` swipe (`1` left, `2` right, `3` up, `4` down, `0` none), `4` and `5` drag x and y, `6` pinch (`1` when there is none), `7` turn, `8` dragging (`1` or `0`); another kind reads `0`. Rust: `tapped`, `double_tapped`, `long_pressed`, `swiped`, `drag`, `pinch`, `two_finger_turn` |
| `gesture_at` | `(out: i32) -> i32` | writes 2 `f32` at `out`: where this step's gesture happened (the finger, or the middle of two), and returns `1`; zeros and `0` when no finger made one. Rust: `gesture_position()` |

### Rebinding

Players may change the bindings of the project's Input Map from the game's own menu, and those of
an object's own Input Map (its Input Map component): a script on an object with its own map
rebinds that map, any other the project's, as `action` reads them. What they choose is kept in the
project's `saves/input.json` (an exported game's own folder; an object's map is kept by its file,
so every object with that file gets it), read when play starts, and overrides the Input Map's; the
Input Map's own stay the defaults to go back to. An
action is named `Jump` (the active map) or `Player/Jump`. While rebinding listens, no action reads
(they read `0` up to the step after it ends); the next key, mouse button, gamepad button, or stick
or trigger leaning past half becomes the binding, what was held when it began counts only once it
is let go, and Esc cancels. Two actions of a map with the same binding is a conflict: allowed, and
told, for the game to show.

| Import | Signature | What it does |
| --- | --- | --- |
| `binding_listen` | `(ptr: i32, len: i32, slot: i32) -> i32` | starts listening for the action's binding at `slot` (0 the first; one past the last adds one). `1` when it listens; `0` for an unknown action, a slot further on, or no Input Map (the object's own, else the project's). Rust: `rebind_action` |
| `binding_cancel` | `() -> i32` | stops listening; `1` when it was. Rust: `cancel_rebind` |
| `binding_listening` | `() -> i32` | `1` while listening. Rust: `rebinding` |
| `binding_reset` | `(ptr: i32, len: i32) -> i32` | gives the action (an empty name: every action) the Input Map's bindings again, and keeps that; `1` when done, `0` for an unknown action. Rust: `reset_bindings` |
| `binding_get` | `(ptr: i32, len: i32, index: i32, readable: i32, out: i32, cap: i32) -> i32` | with `index` below 0, how many bindings the action has. Otherwise writes up to `cap` bytes of the binding at `index`, as written (`key:Space`) or, with `readable` not `0`, as players read it (`Space`, `Left Mouse Button`, `Gamepad South`, `Double Tap`), and returns its full length; `-1` past the last or for an unknown action. Rust: `bindings`, `binding_names` |
| `binding_conflicts` | `(ptr: i32, len: i32, out: i32, cap: i32) -> i32` | writes up to `cap` bytes of the actions (`map/action`, separated by `, `) of the same map that share a binding with this one, and returns the full length; `-1` for an unknown action. Rust: `binding_conflicts` |

A name over 129 bytes is a fault for each of them.

### Gamepad vibration

| Import | Signature | What it does |
| --- | --- | --- |
| `pad_can_vibrate` | `() -> i32` | `1` when a gamepad is connected and can vibrate here (the editor and the native player on Windows; the web player where the browser offers gamepad vibration; other systems may not). Rust: `pad_can_vibrate()` |
| `pad_vibrate` | `(strong: f32, weak: f32, seconds: f32) -> i32` | asks the gamepad to vibrate after the step: its strong (low, heavy) and weak (high, light) motors, each 0 to 1, for up to 10 s (each kept in its range); a new vibration replaces the one before, and strengths of 0 stop it. `1` when asked, `-1` when no gamepad can vibrate here (nothing happens), `0` when this call already asked too much. A number that is not finite is a fault. Rust: `vibrate_pad` (`Vibration::Asked`, `NotSupported`, `TooMany`) |

### Drawing

A script draws lines, shapes and labels for one frame, in world space, which the Scene view draws
over the scene (its view palette's Script Drawings overlay, Shift+D) and, while the game plays, the
Game view where its Script Drawings toggle is on. They help while building and debugging: a patrol
route, a sight cone, a trigger's reach. A game never shows them: the player keeps no drawings, on
the desktop and on the web, and has no switch to show them (they are for the editor's views);
there drawing calls answer `0` and the drawing events never run.

The drawing events are `bayleaf_draw` and `bayleaf_draw_selected`, called only when
`bayleaf_describe` says `"draw": true` or `"drawSelected": true`, so scripts without them cost
nothing per frame. They run in the editor outside play too: the editor loads each script with a
drawing event only to draw, without its `bayleaf_init` or `bayleaf_start`, again when the scene's
objects or components change or its module file does. They see the scene as it is, and change
nothing: a transform they set, properties, messages, events, spawns, writes to the game's state and
other requests are dropped (`property_set` and the like answer `0`), so nothing records undo or
marks the scene changed. Draws made in other calls (an update, a message) show for the frame that
follows, until the next step.

| Import | Signature | What it does |
| --- | --- | --- |
| `draw` | `(kind: i32, ax, ay, az, bx, by, bz, size, red, green, blue, alpha: f32) -> i32` | a shape: kind `0` a line from a to b, `1` a ray from a along b, `2` an arrow from a to b, `3` a wire box lined up with the world's axes (a its centre, b its full size), `4` a wire sphere (a its centre, size its radius), `5` a wire circle (a its centre, b its normal, size its radius), `6` a point (a, size pixels across at any distance; `0` the usual size). The kind's low 8 bits are the shape and the bits above them its line style (`kind = shape \| style << 8`, see below; `0`, what modules built before styles give, is the default). Sizes count by their absolute values; the colour is kept between 0 and 1. `1` kept, `0` not (past the limit, or drawings off). Another shape, or a number that is not finite, is a fault |
| `draw_text` | `(ptr, len: i32, x, y, z, red, green, blue, alpha: f32) -> i32` | a text label at a point, facing the view; at most 256 bytes are kept. As `draw` |

A shape's line style says how its lines show where a surface covers them in the Scene view: `0`
Dashed When Hidden (the default: solid where seen, fainter and dashed where covered), `1` Solid
(never dashed; still fainter where covered, so covered and seen differ), `2` Dashed (always dashed,
fainter where covered). A point is hollow where its style would dash a line. A style number the host
does not know draws as `0`. Text has no style: it always shows whole, so it stays readable. The style
was added to the kind, with no new import, so modules built before it run unchanged.

One script of one object keeps at most 1,024 shapes in a step, and again in each drawing; past that
the calls answer `0`, and the console says so once, naming the object and the script. `scene.drawings`
gives agents what scripts draw (`docs/automation.md`). Rust: `Script::DRAWS` and `DRAWS_SELECTED`,
`Script::draw` and `draw_selected`, and the `draw` module (`draw::line`, `ray`, `arrow`, `wire_box`,
`wire_sphere`, `wire_circle`, `point`, `text`, each with a colour as red, green and blue; the same
shapes but text through a `draw::Pen` in a `draw::LineStyle`: `draw::styled(LineStyle::Solid).line(...)`).
Visual scripts: On Draw, On Draw Selected and the Draw nodes, with their Line Style (`docs/graphs.md`).

### Messages

A script declares its events in `bayleaf_describe` as `"events": [{"name": "Damaged", "params":
["amount:number", "by:object"]}]`, so the editor offers them to other scripts and the interface; an
event arrives in `bayleaf_message` under its name like any message (value `0`), its values read with
`event_*`. In the Rust SDK `trigger_event` sends one and `event::number(0)` and the others read it. Every
script, Rust or visual, is a *component* of its object: in the Rust SDK `Object::component(name)`
and `Component::this()` give one, `trigger_event`, `subscribe` and `unsubscribe` act on it,
`event::source()` says where a subscribed event happened, and `Script::EVENTS` declares a Rust
script's events as visual scripts declare theirs.

A script lets others call its functions by listing them in `bayleaf_describe`: `"functions":
[{"name": "hurt", "inputs": ["amount:number"], "outputs": ["left:number"], "invoke": true, "tree":
false}]` (at most 64; a name of 1 to 64 letters, digits or `_`, once; inputs and outputs `name:type`
as a visual script's function keeps them, at most 16 each, none when left out; `invoke` true and `tree`
false when left out). With `invoke`, a visual script's Call Function on the script's component
calls it, and a Rust script's `Component::call`: the host runs it at once through `bayleaf_call`
and gives back its outputs (see *Calling another script's function*). Only a function whose inputs
and outputs are each one value (not a list, a map or a component) is called so. With `tree`, a
behaviour tree's Run Function lists it and calls it with the message `call:` and the name, after
the step. Visual scripts list their own functions and answer both themselves; a Rust script
answers what it lists. In the Rust SDK, `Script::FUNCTIONS` lists them (`Function { name, inputs,
outputs, invoke, tree }`, the values as `Event`'s), `Script::call` runs one another script calls,
`Script::message` gets a tree's `call:`, and `Script::BASE` names the script it derives from.

### Calling another script's function

A script calls a function another script lists with `invoke` and gets its outputs back in the same
call: the host runs the called script's `bayleaf_call` (or `bayleaf_call_slot`) at once, nested in
the caller's call, and copies the values between the two modules' memories. The called script may
be the caller's own object's or another's, a visual script or a Rust one.

| Import | Signature | What it does |
|---|---|---|
| `call_function` | `(handle, script, name_ptr, name_len, args, count, out, wanted: i32) -> i32` | runs the function `name` of the script at place `script` (plus one) on the object with `handle` (a component, as `event_send_to` names one), with the `count` inputs at `args` (16 bytes each, as `event_send` reads them), and writes its outputs to the `wanted` places at `out` (16 bytes each, at most 16). Before the call, the first word of each place says what the caller wants there: a kind (`0` number, `1` whole number, `2` true or false, `3` vector or colour, `4` text, `5` object), the output converted to it as an event's values are (`0`, false, none or empty when the function gave less), or `0xFFFFFFFF` for the output as given (then a kind `0xFFFFFFFF` where it gave none). A place is written as `event_send` reads one, but a text's place holds its byte length in its second word and its bytes come from `call_text`; an object is its handle in this step. The answer below |
| `call_text` | `(index, out, cap: i32) -> i32` | copies the text output at `index` of the last `call_function` into the caller's memory at `out`, at most `cap` bytes; answers the text's byte length (`0` for an output that is not a text). The texts are kept until the next `call_function`, so the caller copies those it keeps |
| `call_return` | `(ptr, count: i32) -> i32` | for a script answering `bayleaf_call`: gives back the function's `count` outputs at `ptr` (16 bytes each, as `event_send` reads them; a text is copied at once). `1`; `0` outside such a call |

The answer of `call_function`:

| Answer | Meaning |
|---|---|
| `1` | the function ran; the places hold its outputs |
| `0` | no component: the handle names no object, the place no script, or the script does not run (it stopped, or has not started) |
| `-1` | the script declares no such function with `invoke`, or did not answer it |
| `-2` | the script declares it but exports no `bayleaf_call` (a Rust script built before such calls) |
| `-3` | calls do not run here: in a drawing event (`bayleaf_draw`) |

With any answer but `1` the places hold the zero of each kind asked for. The called script reads
its inputs as an event's values (`event_number(0)` is the first, `event_text`, `event_object` and the
others), as if a message had brought them.

Rules:

- The called function sees the objects as the caller's step began, as any script call does, and its
  own object's transform there. What it changes (transforms, properties, spawns, messages, events
  and other requests) goes with the caller's call and happens when that ends, in the order it was
  asked. Its log lines come before the caller's later ones, under its own script.
- It runs on the caller's instructions ("fuel"), and uses them up.
- Calls nest up to 16 deep (`MAX_CALL_DEPTH`). A deeper call is a fault.
- A script that is running further up the chain, the caller itself included, is not called again: a
  call into it is a fault (a module running many objects runs each object that calls others in an
  instance of its own, so another object's script of the same file may be called).
- One call of the host (an update, a message, a start) makes at most 1,024 calls of other scripts'
  functions, all depths together (an update of all: that many per object). More is a fault.
- A fault in a called function, or in the call, stops the script whose call the host made, with the
  chain in its reason: `call_function: Hero/Caller -> Boss/Health.hurt: …`.
- A module that imports `call_function` runs alone when a step runs on several threads (see
  *Updates on several threads*). A native script that calls others declares `ALONE`; one that does
  not stops with a fault when it calls in a stage of several threads.
- Calls run in play mode and in the exported game. Nothing they do records an undo step.

In the Rust SDK, `Component::call(name, &[EventValue])` gives `Ok(Outputs)` (read with `number(i)`,
`whole`, `flag`, `vector`, `text`, `object` or `get`) or a `CallError` (`NoComponent`, `NoFunction`,
`NotCallable`, `NotHere`); `Script::call(name)` answers, reading the inputs with `event::` and giving
back `Some(vec![CallValue::…])` in the order the function declares its outputs. Visual scripts:
Call Function with a component linked (`docs/graphs.md`).

A script may derive from another, by name: `"base": "Mover"` in `bayleaf_describe` (1 to 64
characters, none of them `<`, `:`, `,` or `/`). Its components are then of the base's type too:
visual scripts link them into pins of that type, and `component_is` (below) says so while the game
plays, following each script's base through the scripts loaded.

| Import | Signature | What it does |
|---|---|---|
| `component_is` | `(handle, script, name_ptr, name_len: i32) -> i32` | `1` when the script at place `script` (plus one) on the object with `handle` is the script named `name` or derives from it (through the `base` each loaded script declares, at most 16 deep); `0` otherwise, and for none |

In the Rust SDK, `Script::BASE` names the base; `Object::components()` gives every script on an
object as a component (`component_count`), `Object::component_of("Interactable")` the first, in the
Inspector's order, that is that script or derives from it, and `Component::is("Pickup")` asks one
(`component_is`). So a game finds every interactable thing without listing the scripts that are.
Visual scripts do the same with Get Component naming the base and the As nodes (`docs/graphs.md`).

In a build with physics, contacts arrive as messages to both objects' scripts after the physics
step: `collision` and `collisionEnd` when colliders start and stop touching, `triggerEnter` and
`triggerExit` when one of them is a trigger. The value is the other object's handle. In the Rust SDK the names are
`contact::TRIGGER_ENTER` and the others, and `Object::from_message(value)` gives the other object. When the game ends (`game_end`, or
the time limit of the scene's Game Rules), every object's scripts get `gameWon` or `gameLost` once,
with the value 0. After a save game is loaded they get `gameLoaded` (Rust: `GAME_LOADED`).

An object switched off (its Active switch, or one of an object above it) is left out of the running
game: its scripts get no calls (no `bayleaf_update`, messages, contacts, drawing), rays and areas
pass through it, it has no physics body, and it is not drawn or heard. Finding by name, kind or tag
still gives its handle, so a script can switch it on. When an object comes on in the world during
play its scripts get `activated` (value 0) before their next update; when it goes off they get
`deactivated` (value 0) at the start of the next step, the last call until it comes on again (Rust:
`ACTIVATED`, `DEACTIVATED`; visual scripts: On Activated, On Deactivated). A script of an object off
when play starts waits for its `bayleaf_init` and `bayleaf_start` until the object first comes on, then
gets `activated`. These are messages rather than exports of their own, so a module built for an
older host still loads, and one that does not listen for them misses nothing it relied on.

An Interface sends its object's scripts `pressed:<name>` when the player presses one of its buttons
(value 0), and `changed:<name>` when a toggle, slider or text field changes (the new value; a text
field's length in characters). They arrive at once, between steps (`docs/interface.md`).

Messages are delivered after every script's update in the step, in the order sent. Each script of
the target object that exports `bayleaf_message` gets the call, with the same limits as any other
call. A message sent while handling one is delivered after the next step, so scripts that answer
each other cannot run forever. Messages sent from `bayleaf_start` arrive after the first step. The
Rust SDK calls `Script::message(name, value)`; `Object::send` and `send_to_all` send.
Its `game_value`, `set_game_value`, `player_value`, `set_player_value`, `saved_value`,
`set_saved_value` and `end_game` use the game state. `action`, `action_held`, `set_input_map` and
`Object::set_input_map` use the input maps, and `Script::MENU` names where Add Component lists the
script.

### Other objects

A handle names an object for one step: it is the object's place in the scene as the step began,
plus one (`0` means none). During a step every script sees the objects as they were when it began,
except for the transforms its own call has set. Using a handle that names no object stops the
script with a reason. Spawns and destroys happen after the step, in the order asked; a spawned
copy's scripts start at once and run from the next step. Play mode puts everything back on stop.
These imports came after the first ABI release; a module that uses them needs an engine that has
them, and fails to load on an older one with a message naming the missing import.

The transform is the object's local transform, relative to its parent; `parent_of`, `child_of` and
the `world_` imports reach the hierarchy and where objects are in the world, so a script need not
put a camera's ray together from its parents' transforms. In a module that runs many objects, the
object's own transform counts there as its frame entry gave it, until the call ends.

Positions are kept in double
precision; `transform_get` gives them rounded to `f32`, and a `transform_set` that leaves the
position as it was read keeps the exact one. Far from the world's centre (beyond about 10 km), move
objects with `position_get_of` and `position_set_of`, as visual scripts' Move By does.

### Updates on several threads

The engine may run a step's updates in stages (`ScriptHost::set_parallel`; off by default), on
several threads where the build has a thread pool and on one where it has none (a browser), with
the same results either way. Within a stage, updates of different objects run at once:

- An update reads the objects as the stage began, apart from what the updates of its own object
  set before it (an object's scripts run in turn, in load order, so a second script still sees the
  transform the first set) and what its own call set.
- What it changes reaches the others when the stage ends, in the order the step lists the scripts,
  as with one thread: transforms (a later write to the same object wins), spawns, messages and
  other requests, property writes, and writes to what every script shares: `state_set`, `game_end`
  and `input_map_set` wait too, and `state_get` reads the state as the stage began, apart from the
  call's own waiting writes. `state_set` answers `1` for a valid name and number; one that would
  not fit in a full state is refused when the stage ends. `game_end` answers `1` when the game had
  not ended as the stage began and the call had not asked already; the first in the step's order
  ends it.
- Modules that run many objects run in a stage after the modules of their own, as with one thread;
  modules that share an object run in turn. Each such module is split across up to 8 instances,
  each running the objects whose ids fall to it (the same split for every module, so modules on the
  same objects line up): `bayleaf_update_all` is called once per instance, and the instances run at
  once. What a module keeps for all its objects together (a `static` in Rust, or an `update_many`
  that looks at every object at once) then sees only the objects of its instance.
- A script whose `bayleaf_describe` says `"alone": true` ends the stage before it and runs by
  itself, seeing what every update before it set, as with one thread (a Rust script sets
  `const ALONE: bool = true`); its module is never split. It is for a script that must read, in
  the same step, what scripts of other objects set (their transforms, or the game's state), or that
  works on all its objects together.

### Trace points (visual scripts in the editor)

Play mode in the editor and the CLI compiles visual scripts with trace points, for debugging them
(`docs/graphs.md`). Such a module exports a mutable `i32` global `bayleaf_debug`, `0` at first, and
calls these imports only while the host has set it to `1` (the host does so for the files watched
or with breakpoints); otherwise each trace point costs one test of the global. Exported games and the
player compile without them, and the host does not offer them to a module that does not import them.
`at, len` is the node's pin name in the module's memory.

| Import | Signature | What it does |
|---|---|---|
| `debug_node` | `(node: i32, from: i32) -> ()` | node `node` runs, its flow coming from node `from` (`-1`: an event or function starts there) |
| `debug_number` | `(node, at, len, part: i32, value: f32) -> ()` | the input pin read `value`: one number (`part` `-1`) or a vector's `x`, `y`, `z` (`0` to `2`) |
| `debug_whole` | `(node, at, len, kind: i32, value: i32) -> ()` | the input pin read a whole number (`kind` `0`), true or false (`1`) or an object's handle (`2`) |
| `debug_text` | `(node, at, len: i32, text: i64) -> ()` | the input pin read a text (`text` packs its address and length, as visual scripts keep texts) |

## Modules that run many objects

A module may run every object of its file in one instance, so a step is one call for all of them
instead of one per object. It says so by exporting `bayleaf_update_all`; then the host gives each
object a *slot* (0, 1, 2, … in the order the objects load) and calls these instead of
`bayleaf_init`, `bayleaf_start`, `bayleaf_update` and `bayleaf_message`:

| Export | Signature | Called |
|---|---|---|
| `bayleaf_attach` | `(slot: i32) -> ()` | an object comes to the module, before its init |
| `bayleaf_detach` | `(slot: i32) -> ()` | the object goes (it is destroyed, or its script loads again); the slot is not used again |
| `bayleaf_init_slot`, `bayleaf_start_slot` | `(slot: i32) -> ()` | as `bayleaf_init` and `bayleaf_start`, for that object |
| `bayleaf_update_all` | `(dt: f32) -> ()` | every step, once for all the module's objects |
| `bayleaf_message_slot` | `(slot: i32, value: f32) -> ()` | as `bayleaf_message`, for that object |
| `bayleaf_call_slot` | `(slot: i32, function: i32) -> i32` | as `bayleaf_call`, for that object |
| `bayleaf_draw_slot`, `bayleaf_draw_selected_slot` | `(slot: i32) -> ()` | as `bayleaf_draw` and `bayleaf_draw_selected`, for that object |

| Import | Signature | What it does |
|---|---|---|
| `slot_select` | `(slot: i32) -> i32` | makes that object the one every other import is about ("this object": its transform, properties, logs, lists and maps, subscriptions); `0` when it does not run (its object stopped or went), `1` when it does, `2` when its properties changed since last asked (another script or the Inspector set one) |
| `frame_get` | `(out, cap: i32) -> i32` | how many slots the module has; when `cap` slots fit, writes for each, at `out + slot × 64`, its transform (nine `f32`, as `transform_get`), at byte 36 a word whose low four bits are flags (`1` it runs, `2` its properties changed since last asked) and whose other bits are the object's handle, and at byte 40 its position in double precision (three `f64`) |
| `frame_set` | `(ptr, count: i32) -> ()` | takes back `count` such entries: each whose flags have `4` (changed) set becomes its object's transform, as `transform_set` would make it. A module sets `8` on the entry of the object it is updating, so an error is reported on that object even when it made no call for it; when several entries have it, the last one is that object |
| `world_stamp` | `() -> i64` | a number that stays the same while handles name the same objects (it changes when an object comes or goes, is renamed or moved in the hierarchy, or a component changes), so a module may keep a handle from step to step until it does |

Within `bayleaf_update_all` the module selects each object before a call about it (`slot_select`; the SDK does it only before a call that needs it); the host
gives its calls the fuel of one call per object. An error in it stops the module, and every object
it runs, with one fault, on the object selected when it stopped. A transform the module writes
through the frame reaches the host when `frame_set` gives it back, so within the step other imports
still see the object where the step began. Rust scripts built with `bayleaf-script-sdk` run this
way: `script!` keeps each object's value by slot, reads the frame before the update of all and
writes it back after it, and keeps each object's number properties and the play time as last read,
so `Transform::get`, `set`, `property` and `time` need no host call during it. Before the update
of all, each object whose properties changed (or that set one itself) runs `read_properties`; the
update of all is the script's `update_many`, which by default selects each object and runs its
`update`. A script's own `update_many` takes the frame's entries for its items instead
(`Many::iter_mut`) and marks each item it gives out `4` and `8`; the imports it calls meanwhile are
about the object of the item given out last. Nor do `Object::this`, a kept object's handle (`Kept::object`, kept until `world_stamp` changes) and another object's transform after the module first reads it in a step (four are kept, until the module sets one). Visual scripts run this way too, unless one keeps more than 4 KB per object (each text variable keeps 1 KB): their variables, timers and the places of their loops are kept per object in the module's memory and loaded before that object's code runs. During the update of all the frame says which objects run and whose properties changed, and the host is asked to select an object only before a call that needs it (every import but `slot_select`, the frame's, `world_stamp`, `time` and `math_pow`). Their own transform and position, number, whole-number and vector properties, and the time come from the frame and from what each object last read, as for Rust scripts (a property is read again when the host says it changed, or when the script set one). Other objects' transforms they read are kept for the update of all too, four at a time, until the module sets one; the object's own handle comes from its frame entry, and the object an object variable names is kept per object until `world_stamp` changes.

## Limits

- Each call may run about 10 million WebAssembly instructions ("fuel"); a module that runs many
  objects gets that much for each of them in its update of all. A project sets another limit in
  Project Settings > Scripts > Longest call (`settings.game.scriptFuel` in `project.settings.set`,
  project format 14), from 100 thousand to 1 billion; play mode and the exported game read it when
  they start. A script that runs out, traps, panics, or reads or writes outside its memory is
  stopped for the rest of play mode. The error, naming the limit, is reported in the console and in
  `play.status`. Other scripts keep running.
- Linear memory may grow to 64 MiB.
- Scripts reach the world only through these imports: no files, network or clock beyond `time`.
- The editor interprets scripts (wasmi). A game exported in the mode "Compiled to machine code"
  compiles each module with wasmtime when the game starts, then runs it with the same imports, fuel
  and memory limits and faults; the script tests run against both.

## Scripts in Rust

In the editor, Project panel, + > New Script makes `<name>/` in the open folder: a crate with
`Cargo.toml` and `src/lib.rs` from a template that uses `bayleaf-script-sdk`. The editor builds it
at once, in the background, into `<name>.wasm` beside the folder (build files go to `.build/` in the
project); right-click the folder, Build Script, to build again. Building needs Rust and the target:
`rustup target add wasm32-unknown-unknown`. A script that is already running reloads when its
`.wasm` changes.

The new crate names the SDK by its folder (in the project's `Cargo.toml` when it joins the project's
workspace): `BAYLEAF_SDK_DIR` when it is set and holds the SDK, else a `script-sdk` folder beside
the program (as an installed engine ships it), else `crates/script-sdk` in the engine's source named
by `BAYLEAF_SOURCE_DIR`, and only last the source folder the program was built from. When the folder
looks temporary (inside the system's temporary folder, a tool's worktree such as
`.claude/worktrees`, or a linked git worktree), `script.new` warns in its `warnings` and the console:
the project's scripts stop building once that folder goes. A workspace whose SDK path no longer
holds the SDK gets the folder chosen now when the next script joins it.

**Names `Script` keeps.** A script's own method named like one of `Script`'s, called as
`self.name()`, may run `Script`'s instead, with no error and no warning: Rust picks a trait method
whose `self` fits before an inherent one whose `self` must be borrowed differently, so a helper
`fn draw(&self)` called inside `update(&mut self)` runs `Script::draw(&mut self)` (which does
nothing unless the script overrides it). The names are `read_properties`, `init`, `start`, `update`,
`update_many`, `message`, `call`, `draw` and `draw_selected`, and the constants `PROPERTIES`,
`MENU`, `INSPECTOR`, `EVENTS`, `FUNCTIONS`, `BASE`, `ALONE`, `DRAWS` and `DRAWS_SELECTED`. Name
helpers otherwise (`draw_health_bar`), or call one as `Self::draw(self)`, which takes the type's
own. Clippy's `same_name_method` lint finds such a method: put `#![warn(clippy::same_name_method)]`
at the top of the script's `src/lib.rs` and run `cargo clippy --target wasm32-unknown-unknown`.
The example scripts in `scripts/` keep the lint on.

Two parts of `Script` are there for speed when a script runs on many objects. `read_properties`
reads the properties the script uses into its own fields: it runs before `init`, and again before
the script next runs whenever they may have changed (set in the Inspector during play, by another
script or by the script itself), so `update` reads fields instead of looking a property up by name
every step. `update_many` runs once a step for every object of the script, in place of `update`:
`Many::iter_mut` gives each running object's script and transform with no host call, and the step
keeps each transform it gave out. Inside it, `Transform::get` and `Transform::set` are about where
the object was when the step began; the item's transform is the one that counts.

```rust
fn read_properties(&mut self) {
    self.speed = property("speed").unwrap_or(90.0);
}

fn update_many(objects: &mut Many<'_, Self>, dt: f32) {
    for (spin, t) in objects.iter_mut() {
        t.rotation[1] = (t.rotation[1] + spin.speed * dt) % 360.0;
    }
}
```

## Native scripts

A game exported in native mode builds its Rust scripts into its own player: the same crates, built
for the computer instead of WebAssembly, run as machine code with **no sandbox**. Such a script can
do anything a program can, and a fault in one (a panic, in a player built to unwind) stops it with
its reason; built to abort, it stops the game. Fuel and the memory limit do not apply to it.

Off WebAssembly, `script!` gives `bayleaf_native()` instead of the exports above, and the game's
player registers it under the module it stands for (`scripts/mover.wasm`). Each object gets its own
value of the script, as each gets its own instance in WebAssembly; a `static` in the crate is shared
by every object, unlike in WebAssembly. Host calls are the same imports: the SDK copies their texts
and numbers through a small exchange module that imports every host function, so each check and
fault applies as for a WebAssembly script. Modules without a crate beside them, and visual
scripts, stay compiled WebAssembly. A native script asks `slot_select(0)` before each of its
functions, to know whether to run `read_properties`; its `update_many` gets its one object.

The export writes a Cargo workspace in `.build/native/<platform>/` in the project (the player,
copies of the script crates, the engine's patches and `Cargo.lock`) and builds it with the engine's
source (`BAYLEAF_SOURCE_DIR`, else the folder the editor was built from) and cargo. The first build
takes several minutes; later ones reuse its output. On Windows keep the project in a short path:
build files nest deep, and paths over 260 characters fail to link.

## Hot reload

While play mode runs, the host checks each module file for changes about twice a second. A changed
module is loaded again and its instances restart: module state is lost and `bayleaf_start` runs
again. The scene keeps the play-mode changes made so far.
