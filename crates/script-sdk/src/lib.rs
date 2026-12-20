//! Rust SDK for Bayleaf game scripts.
//!
//! A script is a type that implements [`Script`], registered with [`script!`], built for
//! `wasm32-unknown-unknown` as a `cdylib`. A game exported in native mode builds the same crate into
//! the game instead, with no sandbox: see [`native`].
//!
//! ```ignore
//! use bayleaf_script_sdk::{Property, Script, Transform, property, script};
//!
//! #[derive(Default)]
//! struct Spinner {
//!     speed: f32,
//! }
//!
//! impl Script for Spinner {
//!     // The Inspector shows Speed on each object; property("speed") reads it.
//!     const PROPERTIES: &'static [Property] = &[Property::Number("speed", 90.0)];
//!
//!     // Runs before init and whenever the properties may have changed, not every step.
//!     fn read_properties(&mut self) {
//!         self.speed = property("speed").unwrap_or(90.0);
//!     }
//!
//!     fn update(&mut self, dt: f32) {
//!         let mut t = Transform::get();
//!         t.rotation[1] += self.speed * dt;
//!         t.set();
//!     }
//! }
//!
//! script!(Spinner);
//! ```
//!
//! # Names `Script` keeps
//!
//! Do not give the script's own methods the names of [`Script`]'s: `read_properties`, `init`,
//! `start`, `update`, `update_many`, `message`, `call`, `draw` and `draw_selected`. A call
//! `self.draw()` may run [`Script::draw`] instead of the script's own `draw`, silently: inside
//! `update(&mut self)`, Rust takes the trait's `draw(&mut self)`, whose `self` fits as it is, before
//! an inherent `draw(&self)`, which would need `self` borrowed again. Name helpers otherwise
//! (`draw_health_bar`), or call one as `Self::draw(self)`, which takes the type's own. Clippy finds
//! such methods with its `same_name_method` lint:
//!
//! ```ignore
//! #![warn(clippy::same_name_method)]
//! ```
//!
//! at the top of the script's `src/lib.rs`, then `cargo clippy --target wasm32-unknown-unknown`.
//!
//! A script on many objects can run them all in one go instead, with [`Script::update_many`]:
//! [`Many::iter_mut`] gives each object's script and transform with no call to the host.
//!
//! [`Transform`] is an object's transform relative to its parent. [`Object::parent`],
//! [`Object::children`], [`Object::world_transform`] and [`Object::forward`] (with
//! [`Object::right`] and [`Object::up`]) reach the hierarchy and the world, and
//! [`Object::set_world_place`] puts an object somewhere in the world whatever its parents:
//!
//! ```ignore
//! // A ray from the camera on a turned head of a moving player, with no maths of its own.
//! if let Some(camera) = Object::find("Camera") {
//!     let hit = raycast(camera.world_position(), camera.forward(), 3.0);
//! }
//! ```

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod abi;
mod inspector;
pub use inspector::{Is, Layout};
mod many;
pub use many::Many;
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub use many::ready;
pub mod native;

/// ABI version this SDK implements; the host checks it at load.
pub const ABI_VERSION: i32 = 1;

/// The object's local transform: position, rotation (Euler degrees, X then Y then Z) and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Transform {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}

impl Transform {
    /// At the origin, not turned, at scale 1.
    pub const IDENTITY: Transform = Transform { position: [0.0; 3], rotation: [0.0; 3], scale: [1.0; 3] };

    /// Reads the object's transform.
    pub fn get() -> Self {
        Self::from_values(&abi::transform_get())
    }

    /// Writes the object's transform. Non-finite numbers stop the script with an error.
    pub fn set(&self) {
        abi::transform_set(&self.values());
    }

    /// From the nine numbers the host passes: position, rotation, scale.
    pub(crate) fn from_values(v: &[f32; 9]) -> Self {
        Self { position: [v[0], v[1], v[2]], rotation: [v[3], v[4], v[5]], scale: [v[6], v[7], v[8]] }
    }

    /// The nine numbers the host takes.
    pub(crate) fn values(&self) -> [f32; 9] {
        let [p, r, s] = [self.position, self.rotation, self.scale];
        [p[0], p[1], p[2], r[0], r[1], r[2], s[0], s[1], s[2]]
    }
}

/// Writes a line to the editor console.
pub fn log(text: &str) {
    abi::log(text);
}

/// Shapes a script draws for one frame, in world space and a colour (red, green, blue from 0 to 1),
/// which the Scene view draws over the scene and, while playing, the Game view too where its
/// toggle shows them. Draw in [`Script::draw`] and [`Script::draw_selected`], or in an update for
/// that step. Each call answers whether the shape was kept: not past the limit of
/// [`draw::MAX_SHAPES`] for one object in a step or a drawing, nor in a game, where nothing draws.
/// Numbers that are not finite are not drawn.
///
/// Where a surface covers a shape, its lines show fainter and dashed; [`draw::styled`] chooses
/// another [`draw::LineStyle`] for the shapes drawn through it:
///
/// ```no_run
/// use bayleaf_script_sdk::draw::{self, LineStyle};
/// draw::styled(LineStyle::Solid).wire_sphere([0.0, 1.0, 0.0], 2.0, [1.0, 0.5, 0.0]);
/// ```
pub mod draw {
    /// Most shapes one script of one object keeps in a step, and again in each drawing.
    pub const MAX_SHAPES: u32 = 1024;

    /// How a shape's lines show where a surface covers them in the Scene view.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum LineStyle {
        /// Solid where seen; fainter and dashed where a surface covers it (a point: hollow).
        #[default]
        DashedWhenHidden,
        /// Never dashed; fainter where a surface covers it, so covered and seen still differ.
        Solid,
        /// Always dashed (a point: hollow); fainter where a surface covers it.
        Dashed,
    }

    impl LineStyle {
        /// Its number in the ABI, which `draw`'s kind holds above its low 8 bits.
        const fn number(self) -> i32 {
            match self {
                LineStyle::DashedWhenHidden => 0,
                LineStyle::Solid => 1,
                LineStyle::Dashed => 2,
            }
        }
    }

    /// Draws shapes in a line style: `draw::styled(LineStyle::Dashed).line(from, to, color)`.
    /// The functions of this module draw as [`Pen::default`], in [`LineStyle::DashedWhenHidden`].
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Pen {
        style: LineStyle,
    }

    /// A [`Pen`] that draws in `style`.
    pub const fn styled(style: LineStyle) -> Pen {
        Pen { style }
    }

    impl Pen {
        /// The same pen, drawing in `style`.
        pub const fn style(self, style: LineStyle) -> Pen {
            Pen { style }
        }

        fn shape(self, kind: i32, a: [f32; 3], b: [f32; 3], size: f32, color: [f32; 3]) -> bool {
            crate::abi::draw(kind | self.style.number() << 8, a, b, size, [color[0], color[1], color[2], 1.0])
        }

        /// A line from one point to another.
        pub fn line(self, from: [f32; 3], to: [f32; 3], color: [f32; 3]) -> bool {
            self.shape(0, from, to, 0.0, color)
        }

        /// A line from a point, as long as `direction`.
        pub fn ray(self, from: [f32; 3], direction: [f32; 3], color: [f32; 3]) -> bool {
            self.shape(1, from, direction, 0.0, color)
        }

        /// A line with a head at `to`.
        pub fn arrow(self, from: [f32; 3], to: [f32; 3], color: [f32; 3]) -> bool {
            self.shape(2, from, to, 0.0, color)
        }

        /// The edges of a box lined up with the world's axes: its centre and full size.
        pub fn wire_box(self, center: [f32; 3], size: [f32; 3], color: [f32; 3]) -> bool {
            self.shape(3, center, size, 0.0, color)
        }

        /// A sphere's outline: three circles across the axes.
        pub fn wire_sphere(self, center: [f32; 3], radius: f32, color: [f32; 3]) -> bool {
            self.shape(4, center, [0.0; 3], radius, color)
        }

        /// A circle around `normal` (a direction), such as a range on the ground around up.
        pub fn wire_circle(self, center: [f32; 3], normal: [f32; 3], radius: f32, color: [f32; 3]) -> bool {
            self.shape(5, center, normal, radius, color)
        }

        /// A dot `size` pixels across at any distance (0 for the usual size).
        pub fn point(self, at: [f32; 3], size: f32, color: [f32; 3]) -> bool {
            self.shape(6, at, [0.0; 3], size, color)
        }
    }

    /// A line from one point to another.
    pub fn line(from: [f32; 3], to: [f32; 3], color: [f32; 3]) -> bool {
        Pen::default().line(from, to, color)
    }

    /// A line from a point, as long as `direction`.
    pub fn ray(from: [f32; 3], direction: [f32; 3], color: [f32; 3]) -> bool {
        Pen::default().ray(from, direction, color)
    }

    /// A line with a head at `to`.
    pub fn arrow(from: [f32; 3], to: [f32; 3], color: [f32; 3]) -> bool {
        Pen::default().arrow(from, to, color)
    }

    /// The edges of a box lined up with the world's axes: its centre and full size.
    pub fn wire_box(center: [f32; 3], size: [f32; 3], color: [f32; 3]) -> bool {
        Pen::default().wire_box(center, size, color)
    }

    /// A sphere's outline: three circles across the axes.
    pub fn wire_sphere(center: [f32; 3], radius: f32, color: [f32; 3]) -> bool {
        Pen::default().wire_sphere(center, radius, color)
    }

    /// A circle around `normal` (a direction), such as a range on the ground around up.
    pub fn wire_circle(center: [f32; 3], normal: [f32; 3], radius: f32, color: [f32; 3]) -> bool {
        Pen::default().wire_circle(center, normal, radius, color)
    }

    /// A dot `size` pixels across at any distance (0 for the usual size).
    pub fn point(at: [f32; 3], size: f32, color: [f32; 3]) -> bool {
        Pen::default().point(at, size, color)
    }

    /// Text at a point in the world, facing the view (up to 256 bytes). Text always shows whole,
    /// so it stays readable, and has no line style.
    pub fn text(at: [f32; 3], text: &str, color: [f32; 3]) -> bool {
        crate::abi::draw_text(text, at, [color[0], color[1], color[2], 1.0])
    }
}

/// A description (see [`describe`]) saying which drawing events the script uses: `"draw"` runs
/// [`Script::draw`], `"drawSelected"` runs [`Script::draw_selected`].
pub fn with_drawing(mut description: String, draws: bool, selected: bool) -> String {
    if (draws || selected) && description.ends_with('}') {
        description.pop();
        if draws {
            description.push_str(", \"draw\": true");
        }
        if selected {
            description.push_str(", \"drawSelected\": true");
        }
        description.push('}');
    }
    description
}

/// A description (see [`describe`]) with the script it derives from (`"base"`) and the functions
/// it lets others call (`"functions"`), when it says.
pub fn with_callable(mut description: String, base: &str, functions: &[Function]) -> String {
    if (base.is_empty() && functions.is_empty()) || !description.ends_with('}') {
        return description;
    }
    description.pop();
    if !base.is_empty() {
        description.push_str(&format!(", \"base\": \"{}\"", escape(base)));
    }
    if !functions.is_empty() {
        let values =
            |list: &[(&str, ValueKind)]| list.iter().map(|(name, kind)| format!("\"{}:{}\"", escape(name), kind.code())).collect::<Vec<_>>().join(", ");
        let listed: Vec<String> = functions
            .iter()
            .map(|f| {
                format!(
                    "{{\"name\": \"{}\", \"inputs\": [{}], \"outputs\": [{}], \"invoke\": {}, \"tree\": {}}}",
                    escape(f.name),
                    values(f.inputs),
                    values(f.outputs),
                    f.invoke,
                    f.tree
                )
            })
            .collect();
        description.push_str(&format!(", \"functions\": [{}]", listed.join(", ")));
    }
    description.push('}');
    description
}

/// A number property ([`Property::Number`]) as the scene sets it, else its default; a whole number
/// or true/false reads as a number too. `None` when the script declares no such property.
pub fn property(name: &str) -> Option<f32> {
    let value = abi::property(name);
    (!value.is_nan()).then_some(value)
}

/// A whole-number property ([`Property::Whole`]); 0 when there is none.
pub fn property_whole(name: &str) -> i32 {
    abi::property_whole(name)
}

/// A true/false property ([`Property::Flag`]); false when there is none.
pub fn property_flag(name: &str) -> bool {
    abi::property_whole(name) != 0
}

/// A vector or colour property ([`Property::Vector`], [`Property::Color`]), if there is one.
pub fn property_vector(name: &str) -> Option<[f32; 3]> {
    abi::property_vector(name)
}

/// A text property ([`Property::Text`]); empty when there is none.
pub fn property_text(name: &str) -> String {
    abi::property_text(name)
}

/// The object an object property ([`Property::Object`]) names, if it is chosen and in the scene:
/// the first of that name under this object, else in the prefab copy this object is part of, else
/// in the whole scene, so each copy of a prefab points at its own objects.
pub fn property_object(name: &str) -> Option<Object> {
    Some(abi::property_object(name)).filter(|h| *h != 0).map(Object)
}

/// A data file of the project (`.bdata`), by its path from the project folder (`data/goblin.bdata`).
/// Its fields read as the file was saved when play started, each the shape's default where the
/// file sets none; play never writes them. A field of another type reads as `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Data {
    path: String,
}

/// The data file at `path`, from the project folder. Reading a file the project lacks gives `None`
/// for every field.
pub fn data(path: &str) -> Data {
    Data { path: path.to_owned() }
}

/// The data file a data file property ([`Property::Data`]) names, if one is chosen.
pub fn property_data(name: &str) -> Option<Data> {
    Some(property_text(name)).filter(|p| !p.is_empty()).map(|path| Data { path })
}

impl Data {
    /// Its path from the project folder.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// A number field; a whole number or true/false reads as a number too.
    pub fn number(&self, field: &str) -> Option<f32> {
        abi::data_get(&self.path, field).map(|v| v[0])
    }

    /// A whole-number field (a number rounded).
    pub fn whole(&self, field: &str) -> Option<i32> {
        self.number(field).map(|v| v.round() as i32)
    }

    /// A true/false field.
    pub fn flag(&self, field: &str) -> Option<bool> {
        self.number(field).map(|v| v != 0.0)
    }

    /// A vector or colour field.
    pub fn vector(&self, field: &str) -> Option<[f32; 3]> {
        abi::data_get(&self.path, field)
    }

    /// A text field, an object field's object name, or a file field's path (empty for none).
    pub fn text(&self, field: &str) -> Option<String> {
        abi::data_text_of(&self.path, field)
    }

    /// The data file a data file field names, if one is chosen.
    pub fn data(&self, field: &str) -> Option<Data> {
        self.text(field).filter(|p| !p.is_empty()).map(|path| Data { path })
    }

    /// How many items a list field has, or entries a map field.
    pub fn len(&self, field: &str) -> Option<usize> {
        abi::data_len(&self.path, field)
    }

    /// Item `index` (from 0) of a list field of numbers, vectors or colours (a number in the first place).
    pub fn number_at(&self, field: &str, index: usize) -> Option<[f32; 3]> {
        abi::data_item(&self.path, field, index)
    }

    /// Item `index` of a list field of texts, objects or files.
    pub fn text_at(&self, field: &str, index: usize) -> Option<String> {
        abi::data_item_text(&self.path, field, index)
    }

    /// The `index`-th key (from 0, in order) of a map field, as text: `3`, `true`, `1,2,3`, a name.
    pub fn key_at(&self, field: &str, index: usize) -> Option<String> {
        abi::data_key(&self.path, field, index)
    }

    /// The value under `key` (as [`Data::key_at`] writes keys) of a map field of numbers, vectors or colours.
    pub fn number_for(&self, field: &str, key: &str) -> Option<[f32; 3]> {
        abi::data_entry(&self.path, field, key)
    }

    /// The value under `key` of a map field of texts, objects or files.
    pub fn text_for(&self, field: &str, key: &str) -> Option<String> {
        abi::data_entry_text(&self.path, field, key)
    }
}

/// A value of the scene's lighting, as the step began: `skyColor`, `horizonColor`, `groundColor`
/// (colours), `ambient`, `fogDistance`, `sunIntensity` (numbers in the first part), `showSky`,
/// `sun` (true/false as 1 or 0) or `sunRotation` (the sun's direction as an object's rotation, in
/// degrees). `None` for another name.
pub fn lighting(field: &str) -> Option<[f32; 3]> {
    abi::lighting_get(field)
}

/// Sets a value of the scene's lighting after this step, the way [`lighting`] reads it, until play
/// stops (the lighting file does not change). A value out of its range is refused with a line in the
/// console. False for another name, or when this call asked too often.
pub fn set_lighting(field: &str, value: [f32; 3]) -> bool {
    abi::lighting_set(field, value)
}

/// Sets a number property of this script on this object, for the rest of play. A whole-number
/// property takes it rounded, a true/false one non-zero as true. False when there is no such
/// property of a number type.
pub fn set_property(name: &str, value: f32) -> bool {
    abi::property_set(name, [value, 0.0, 0.0])
}

/// Sets a whole-number property; false when there is none.
pub fn set_property_whole(name: &str, value: i32) -> bool {
    abi::property_set(name, [value as f32, 0.0, 0.0])
}

/// Sets a true/false property; false when there is none.
pub fn set_property_flag(name: &str, value: bool) -> bool {
    abi::property_set(name, [f32::from(u8::from(value)), 0.0, 0.0])
}

/// Sets a vector or colour property; false when there is none.
pub fn set_property_vector(name: &str, value: [f32; 3]) -> bool {
    abi::property_set(name, value)
}

/// Sets a text property; false when there is none.
pub fn set_property_text(name: &str, value: &str) -> bool {
    abi::property_set_text(name, value)
}

/// Sets an object property to an object (by its name), or to none; false when there is none.
pub fn set_property_object(name: &str, object: Option<Object>) -> bool {
    abi::property_set_text(name, &object.map(Object::name).unwrap_or_default())
}

/// A property a script declares in [`Script::PROPERTIES`]: its name and default. The Inspector
/// edits it per object with a field of its type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Property {
    Number(&'static str, f32),
    Whole(&'static str, i32),
    Flag(&'static str, bool),
    Vector(&'static str, [f32; 3]),
    /// Red, green and blue from 0 to 1.
    Color(&'static str, [f32; 3]),
    Text(&'static str, &'static str),
    /// An object of the scene, chosen per object; none by default.
    Object(&'static str),
    /// A prefab file of the project, chosen per object; none by default.
    Prefab(&'static str),
    /// A sound file of the project, chosen per object; none by default.
    Sound(&'static str),
    /// A material of the project, chosen per object; none by default.
    Material(&'static str),
    /// A data file of the project ([`Data`]), chosen per object; none by default. Read it with
    /// [`property_data`].
    Data(&'static str),
}

/// Seconds since play mode started.
pub fn time() -> f64 {
    abi::time()
}

/// True while the key is held, e.g. `"W"`, `"Space"`, `"ArrowUp"`.
pub fn key_down(name: &str) -> bool {
    abi::key_down(name)
}

/// Where the pointer is over the game view, from (-1, -1) at the bottom left to (1, 1) at the top
/// right; `None` when it is outside the view.
pub fn pointer() -> Option<[f32; 2]> {
    abi::pointer()
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left = 0,
    Right = 1,
    Middle = 2,
}

/// The gravity physics uses, in world units per second squared (the project's Physics setting);
/// zeros when no physics world runs.
pub fn gravity() -> [f32; 3] {
    abi::gravity()
}

/// Mouse wheel notches turned this step over the game view, +up (away from the player): zoom a
/// camera by it. 0 while the pointer is outside the view or over an interface that takes it.
pub fn wheel() -> f32 {
    abi::wheel()
}

/// True while the pointer is over an interface element that takes it: its clicks are then the
/// interface's, and `mouse_down` reads nothing.
pub fn pointer_over_interface() -> bool {
    abi::pointer_over_interface()
}

/// Asks to lock the pointer to the game (hidden and held, for looking around by the mouse) or to
/// free it, after this step. The editor holds it only while the Game view has the focus; Esc always
/// frees it, and the game has to ask again. False when this call already asked too much.
pub fn set_pointer_lock(on: bool) -> bool {
    abi::pointer_lock(on)
}

/// True while the pointer is locked to the game (as the step began).
pub fn pointer_locked() -> bool {
    abi::pointer_locked()
}

/// How far the mouse itself moved since the last step, in about pixels (+Y up): unclamped, and
/// also while the pointer is locked. Zeros while the pointer is outside the view and not locked.
pub fn pointer_motion() -> [f32; 2] {
    abi::pointer_motion()
}

/// True while the mouse button is held.
pub fn mouse_down(button: Button) -> bool {
    abi::mouse_down(button as i32)
}

/// The volume of the project's sound group `group` (Music, Effects, Voices or one of the
/// project's own), 0 to 1, as the game's settings set it; `None` when the project has no such
/// group.
pub fn group_volume(group: &str) -> Option<f32> {
    abi::sound_group_volume(group)
}

/// Sets the volume of the sound group `group`, 0 to 1, as a settings menu does; the group's
/// sounds and the groups in it follow at once, and the game keeps it for its next plays. False
/// when the project has no such group.
pub fn set_group_volume(group: &str, volume: f32) -> bool {
    abi::sound_group_set_volume(group, volume)
}

/// Plays a sound file (relative to the project folder) once from a world position, after this step.
pub fn play_sound_at(path: &str, position: [f32; 3], volume: f32) -> bool {
    abi::sound_play_at(path, position, volume)
}

/// After this step, loads a scene file (a `.bscene` relative to the project folder): in place of the
/// playing scene (every script starts again; the game's values stay), or with `additive` its objects
/// join the playing scene. False when this call already asked too often.
pub fn load_scene(path: &str, additive: bool) -> bool {
    abi::scene_load(path, additive)
}

/// After this step, removes the objects of the scenes added from `path` while playing.
pub fn unload_scene(path: &str) -> bool {
    abi::scene_unload(path)
}

/// After this step, starts loading the content pack `name` (and the packs it builds on) ahead,
/// before a level or behind a menu; it stays loaded until [`unload_pack`]. Loading a scene loads
/// the packs it lists on its own. False for a pack the game does not have. Read
/// [`pack_progress`] to see it arrive; every script gets the message [`PACK_LOADED`] when a
/// pack has. Packs load only in an exported game and in Play with packs as exported; elsewhere every
/// file is there and each pack reads as loaded.
pub fn load_pack(name: &str) -> bool {
    abi::pack_ask(name, true)
}

/// After this step, lets go of the content pack `name` loaded with [`load_pack`]: it is unloaded
/// once nothing else holds it. Refused (the console says so) while a loaded scene uses it. False
/// for a pack the game does not have.
pub fn unload_pack(name: &str) -> bool {
    abi::pack_ask(name, false)
}

/// How far the content pack `name` is loaded, from 0 to 1 (1 once it is), as the step began;
/// `None` for a pack the game does not have.
pub fn pack_progress(name: &str) -> Option<f32> {
    abi::pack_progress(name)
}

/// Whether the content pack `name` is loaded, as the step began.
pub fn pack_loaded(name: &str) -> bool {
    pack_progress(name).is_some_and(|p| p >= 1.0)
}

/// A scene of a content pack installed after the game, as [`added_scenes`] lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedScene {
    /// The scene's path in the game, for [`load_scene`].
    pub scene: String,
    /// The pack holding it, which loads with it.
    pub pack: String,
}

/// The scenes of the content packs installed after the game (extra content, or a newer version
/// of a pack it came with), as the game found them as it started, to offer them in a menu and load
/// one with [`load_scene`] by its path (its pack loads with it). None in the editor, and in a
/// browser, which does not look for packs added later.
pub fn added_scenes() -> Vec<AddedScene> {
    abi::added_scenes().into_iter().map(|[scene, pack]| AddedScene { scene, pack }).collect()
}

/// How far a scene load that waits for its packs is, from 0 to 1, for a loading screen; `None`
/// while no scene load waits. The scene that asked keeps playing until the new one starts.
pub fn scene_load_progress() -> Option<f32> {
    abi::scene_load_progress()
}

/// The game text of `key` (from the project's text tables, `.btext`) in the language the game
/// plays in; a key without text in it gives the default language's text, and an unknown key gives
/// the key itself.
pub fn game_text(key: &str) -> String {
    abi::text_get(key)
}

/// The game text of `key` for `count`, in the form the language uses for that many (the key with
/// `.one`, `.few`, `.other` and so on after it, else `key` itself), with `{count}` filled in: so
/// "1 apple" and "5 apples" in English, and "5 jabłek" in Polish.
pub fn game_text_count(key: &str, count: i32) -> String {
    abi::text_count(key, count)
}

/// [`game_text`] with its `{name}` placeholders filled in from `values`; a name not among them
/// stays as written, and `{{` and `}}` are a brace.
pub fn game_text_with(key: &str, values: &[(&str, &str)]) -> String {
    fill_text(&game_text(key), values)
}

/// `template` with each `{name}` put in from `values`, as game text fills its placeholders.
pub fn fill_text(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let here = &rest[at..];
        let after = &rest[at + 1..];
        if here.starts_with("{{") || here.starts_with("}}") {
            out.push_str(&here[..1]);
            rest = &after[1..];
            continue;
        }
        let filled = here
            .starts_with('{')
            .then(|| after.find('}'))
            .flatten()
            .filter(|end| (1..=64).contains(end) && !after[..*end].contains(['{', '}']))
            .and_then(|end| values.iter().find(|(name, _)| *name == &after[..end]).map(|(_, value)| (end, *value)));
        match filled {
            Some((end, value)) => {
                out.push_str(value);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&here[..1]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The language the game plays in now, as the project writes its code (`en`, `pl`, `pt-BR`).
pub fn language() -> String {
    abi::language_get()
}

/// The project's languages, in the order Project Settings lists them.
pub fn languages() -> Vec<String> {
    abi::languages()
}

/// Plays in `code` from now on, which the game keeps for the next plays; game text and interfaces
/// follow at once. False when the project does not offer that language.
pub fn set_language(code: &str) -> bool {
    abi::language_set(code)
}

/// A save slot of the game, as [`save_slots`] lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveSlot {
    pub name: String,
    /// What the game said of it when it saved ([`save_game`]'s label).
    pub label: String,
    /// When it was saved, as RFC 3339 in UTC (`2026-12-15T10:30:00Z`).
    pub saved_at: String,
}

/// The message every script gets once a save was loaded (value 0), after the objects took the
/// state it kept.
pub const GAME_LOADED: &str = "gameLoaded";

/// The message every script gets (value 0) when a content pack has arrived; see [`load_pack`].
pub const PACK_LOADED: &str = "packLoaded";

/// The message an object's scripts get (value 0) when it comes on in the world during play (it, or
/// an object above it, was switched on), before its next update. The scripts of an object that is
/// off when play starts wait: their `init` and `start` run when it first comes on, then this.
pub const ACTIVATED: &str = "activated";

/// The message an object's scripts get (value 0) when it goes off in the world during play, at the
/// start of the next step: the last call they get until it comes on again.
pub const DEACTIVATED: &str = "deactivated";

/// Saves the game to the slot `name` after this step, with `label` to show in a list of saves:
/// each object with a Saved Object keeps what it says (its components, its scripts' properties, a
/// placed copy of a prefab), and the game's and players' values. A slot of that name is saved
/// over. False, and nothing saved, for a name that cannot be a slot's (1 to 64 bytes of letters,
/// digits, spaces, `-`, `_` and `.`, starting with a letter or digit) or a label over 256 bytes.
pub fn save_game(name: &str, label: &str) -> bool {
    abi::save_slot(name, label, false)
}

/// [`save_game`] with a small picture of the game as it is drawn, for a list of saves to show.
pub fn save_game_with_picture(name: &str, label: &str) -> bool {
    abi::save_slot(name, label, true)
}

/// Loads the slot `name` after this step: its scene starts again and its objects take the state
/// it kept; then every script gets [`GAME_LOADED`]. False for a slot not listed as this step began.
pub fn load_game(name: &str) -> bool {
    abi::slot_ask(name, false)
}

/// Deletes the slot `name` after this step. False for a slot not listed as this step began.
pub fn delete_save(name: &str) -> bool {
    abi::slot_ask(name, true)
}

/// The game's save slots, newest first. A slot saved or deleted in this step shows from the next.
pub fn save_slots() -> Vec<SaveSlot> {
    abi::save_slots().into_iter().map(|[name, label, saved_at]| SaveSlot { name, label, saved_at }).collect()
}

/// An object kept from step to step, from [`Object::keep`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept(i32);

impl Kept {
    /// The object in this step, or `None` once it is gone.
    pub fn object(self) -> Option<Object> {
        Some(abi::object_of(self.0)).filter(|h| *h != 0).map(Object)
    }
}

/// Another object of the scene, as it was when the step began. Handles last for one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object(i32);

impl Object {
    /// The other object of a physics contact, from the number its message brings: `name` is one
    /// of the [`contact`] messages and `value` the number that came with it ([`Script::message`]).
    pub fn from_message(value: f32) -> Option<Self> {
        let handle = value as i32;
        (handle != 0 && handle as f32 == value).then_some(Self(handle))
    }

    /// The script named `name` on this object (as the Inspector shows it, or its file's name), as a
    /// component, else the first that derives from it; `None` when it has none.
    pub fn component(self, name: &str) -> Option<Component> {
        Some(Component { object: self, script: abi::script_component(self.0, name) }).filter(|c| c.script != 0)
    }

    /// Every script on this object, Rust or visual, as components, in the order the Inspector
    /// lists them; none for an object that is gone.
    pub fn components(self) -> impl Iterator<Item = Component> {
        (1..=abi::component_count(self.0).max(0)).map(move |script| Component { object: self, script })
    }

    /// The first script on this object, in the Inspector's order, that is the script `base` or
    /// derives from it (through the `base` each script declares, [`Script::BASE`]): a game finds
    /// every interactable thing by asking for `"Interactable"`, whatever script it runs.
    pub fn component_of(self, base: &str) -> Option<Component> {
        self.components().find(|c| c.is(base))
    }

    /// The object this script is on.
    pub fn this() -> Option<Self> {
        Some(abi::self_handle()).filter(|h| *h != 0).map(Self)
    }

    /// The layer the object is on (0 to 31), as the step began.
    pub fn layer(self) -> u32 {
        abi::layer_of(self.0)
    }

    /// Puts the object on a layer (0 to 31) after the step; false when there were too many requests.
    pub fn set_layer(self, layer: u32) -> bool {
        abi::layer_set(self.0, layer)
    }

    /// Whether the object itself is switched on, as the step began. It may still be off in the
    /// world, under an object switched off: [`Object::active_in_world`] tells.
    pub fn active(self) -> bool {
        abi::active_of(self.0, true)
    }

    /// Whether the object is on in the world, as the step began: it and every object above it are
    /// switched on. Only such objects are drawn and heard, have physics bodies, meet rays and
    /// areas, and run their scripts.
    pub fn active_in_world(self) -> bool {
        abi::active_of(self.0, false)
    }

    /// Switches the object on or off after the step; everything under it goes with it. A script
    /// can switch on an object that is off (one it found by name, or holds in an object property):
    /// its scripts then start, and get [`ACTIVATED`]. False when there were too many requests.
    pub fn set_active(self, on: bool) -> bool {
        abi::active_set(self.0, on)
    }

    /// Shows another image on the object's Sprite after the step, all of it: a PNG or JPEG
    /// relative to the project folder, or `""` for none. In an exported game whose images went
    /// into sheets, the sprite shows the image's part of its sheet. False when there were too many
    /// requests.
    pub fn set_sprite_image(self, image: &str) -> bool {
        abi::sprite_image(self.0, image)
    }

    /// Asks the camera on this object to draw its Camera Picture again at the next frame drawn, as
    /// `picture.refresh` does: for a picture drawn When Asked (others are drawn again anyway). Its
    /// Camera Picture must be on and name a picture file, else the console says why. Switch the
    /// picture on or off, or change when it is drawn, with
    /// `set_field("Camera Picture", "on" / "refresh" / "every", …)`. False when there were too many
    /// requests.
    pub fn refresh_picture(self) -> bool {
        abi::picture_refresh(self.0)
    }

    /// The first object with this name, in hierarchy order.
    pub fn find(name: &str) -> Option<Self> {
        Some(abi::find(name)).filter(|h| *h != 0).map(Self)
    }

    /// The `index`-th object (from 0, in hierarchy order) that has a component (`Point Light`,
    /// `pointLight`), a tag, or runs a script (by its name); case, spaces, `_` and `-` do not matter.
    pub fn find_with(kind: &str, index: usize) -> Option<Self> {
        let index = i32::try_from(index).ok()?;
        Some(abi::find_with(kind, index)).filter(|h| *h != 0).map(Self)
    }

    /// Every object that has a component, a tag or a script (see `find_with`), in hierarchy order.
    pub fn all_with(kind: &str) -> impl Iterator<Item = Self> + '_ {
        (0..).map_while(move |index| Self::find_with(kind, index))
    }

    /// How many objects have a component, a tag or a script (see `find_with`).
    pub fn count_with(kind: &str) -> usize {
        usize::try_from(abi::count_with(kind)).unwrap_or(0)
    }

    /// Starts the object's Particle Emitter (a new cycle, with its burst). False when it has none.
    pub fn play_particles(self) -> bool {
        abi::particles_play(self.0)
    }

    /// Stops the object's Particle Emitter starting particles; those alive live out their lives.
    pub fn stop_particles(self) -> bool {
        abi::particles_stop(self.0)
    }

    /// Starts `count` particles at once from the object's Particle Emitter.
    pub fn burst_particles(self, count: u32) -> bool {
        abi::particles_burst(self.0, count)
    }

    /// Plays the clip `clip` of the object's model on its whole skeleton after this step, fading from
    /// what played over `fade` seconds (0 to 60), from its end round to its start when `looping`.
    /// A clip the model lacks is reported in the console. False when this call already asked too
    /// much.
    pub fn play_clip(self, clip: &str, fade: f32, looping: bool) -> bool {
        abi::animation_play(self.0, clip, fade, looping)
    }

    /// Fades the object's model to its rest pose over `fade` seconds, after this step.
    pub fn stop_clips(self, fade: f32) -> bool {
        abi::animation_stop(self.0, fade)
    }

    /// Sets a number parameter of the object's animation (what mixes and animation states read).
    pub fn set_animation_number(self, name: &str, value: f32) -> bool {
        abi::animation_number(self.0, name, value)
    }

    /// Holds the morph target `name` of the object's model at `weight` (0 as made, 1 all the way;
    /// -100 to 100), over its animations and the file, after this step.
    pub fn set_morph(self, name: &str, weight: f32) -> bool {
        abi::morph_set(self.0, name, weight)
    }

    /// Gives the morph target `name` back to the model's animations and the file, after this step.
    pub fn clear_morph(self, name: &str) -> bool {
        abi::morph_clear(self.0, name)
    }

    /// Sets a true/false parameter of the object's animation.
    pub fn set_animation_flag(self, name: &str, value: bool) -> bool {
        abi::animation_flag(self.0, name, value)
    }

    /// Sets a trigger of the object's animation, which the first transition it lets through uses up.
    pub fn trigger_animation(self, name: &str) -> bool {
        abi::animation_trigger(self.0, name)
    }

    /// Sets how much the limb of the object's Inverse Kinematics that ends at the joint `joint`
    /// reaches, from 0 (as animated) to 1, after this step.
    pub fn set_limb_weight(self, joint: &str, weight: f32) -> bool {
        abi::limb_weight(self.0, joint, weight.clamp(0.0, 1.0))
    }

    /// Sets the object the limb ending at the joint `joint` reaches for (or none), after this step.
    pub fn set_limb_target(self, joint: &str, target: Option<Object>) -> bool {
        abi::limb_target(self.0, joint, target.map_or(0, |o| o.0))
    }

    /// Turns the object's skeleton bodies limp (they fall and the model follows them), or back to
    /// following its animation, after this step.
    pub fn set_limp(self, limp: bool) -> bool {
        abi::limp_set(self.0, limp)
    }

    /// The animation state the object is in, when it runs animation states (as of the last step).
    pub fn animation_state(self) -> Option<String> {
        abi::animation_state(self.0)
    }

    /// Where the joint `joint` of the object's model is in the world (position, rotation, scale),
    /// as the last step posed it; `None` when the object is not animated or has no such joint.
    pub fn joint(self, joint: &str) -> Option<Transform> {
        let v = abi::joint_transform(self.0, joint)?;
        Some(Transform { position: [v[0], v[1], v[2]], rotation: [v[3], v[4], v[5]], scale: [v[6], v[7], v[8]] })
    }

    /// The number value `name` of the object's behaviour tree, as the last step left it (whole
    /// numbers too, and true or false as 1 or 0); 0 when it has no such value.
    pub fn tree_number(self, name: &str) -> f64 {
        abi::tree_number(self.0, name)
    }

    /// The vector value `name` of the object's behaviour tree; `None` when it has no such value.
    pub fn tree_vector(self, name: &str) -> Option<[f32; 3]> {
        abi::tree_vector(self.0, name)
    }

    /// The object value `name` of the object's behaviour tree; `None` when it holds none.
    pub fn tree_object(self, name: &str) -> Option<Object> {
        Some(abi::tree_object(self.0, name)).filter(|h| *h != 0).map(Object)
    }

    /// Sets the number value `name` of the object's behaviour tree, after this step (a whole number
    /// rounds, and true or false is whether it is not 0).
    pub fn set_tree_number(self, name: &str, value: f64) -> bool {
        abi::tree_set_number(self.0, name, value)
    }

    /// Sets the vector value `name` of the object's behaviour tree, after this step.
    pub fn set_tree_vector(self, name: &str, value: [f32; 3]) -> bool {
        abi::tree_set_vector(self.0, name, value)
    }

    /// Sets the object value `name` of the object's behaviour tree (or clears it), after this step.
    pub fn set_tree_object(self, name: &str, object: Option<Object>) -> bool {
        abi::tree_set_object(self.0, name, object.map_or(0, |o| o.0))
    }

    /// The text value `name` of the object's behaviour tree (a file value gives its path, empty
    /// for none); `None` when it has no such value.
    pub fn tree_text(self, name: &str) -> Option<String> {
        abi::tree_text(self.0, name)
    }

    /// Sets the text (or file) value `name` of the object's behaviour tree, after this step. A file
    /// value takes only a path of its kind of file, or empty for none.
    pub fn set_tree_text(self, name: &str, text: &str) -> bool {
        abi::tree_set_text(self.0, name, text)
    }

    /// The items of the list value `name` of the object's behaviour tree, as the last step left
    /// them; `None` when it has no such list.
    pub fn tree_list(self, name: &str) -> Option<Vec<TreeItem>> {
        let items = abi::tree_list(self.0, name)?;
        Some(items.into_iter().map(tree_item).collect())
    }

    /// The keys and values of the map value `name` of the object's behaviour tree, in the keys'
    /// order, as the last step left them; `None` when it has no such map.
    pub fn tree_map(self, name: &str) -> Option<Vec<(String, TreeItem)>> {
        let entries = abi::tree_map(self.0, name)?;
        Some(entries.into_iter().map(|(key, value)| (key, tree_item(value))).collect())
    }

    /// Keeps `value` under `key` in the map value `name` of the object's behaviour tree, in place
    /// of what it held there, after this step (as the map's type holds it; a value of another kind
    /// is an error in the console).
    pub fn tree_map_set(self, name: &str, key: &str, value: EventValue<'_>) -> bool {
        let slot = event_slots(&[value]).pop();
        slot.is_some_and(|slot| abi::tree_map_put(self.0, name, key, &slot))
    }

    /// Takes `key` and its value out of the map value `name`, after this step.
    pub fn tree_map_remove(self, name: &str, key: &str) -> bool {
        abi::tree_map_remove(self.0, name, key)
    }

    /// Takes every key out of the map value `name`, after this step.
    pub fn tree_map_clear(self, name: &str) -> bool {
        abi::tree_map_clear(self.0, name)
    }

    /// Adds `value` at the end of the list value `name` of the object's behaviour tree, after this
    /// step (as the list's type holds it; a value of another kind is an error in the console).
    pub fn tree_list_add(self, name: &str, value: EventValue<'_>) -> bool {
        tree_list_put(self, name, 0, 0, value)
    }

    /// Inserts `value` at `index` (from 0) of the list value `name`, after this step.
    pub fn tree_list_insert(self, name: &str, index: usize, value: EventValue<'_>) -> bool {
        tree_list_put(self, name, 1, index, value)
    }

    /// Puts `value` in place of the item at `index` of the list value `name`, after this step.
    pub fn tree_list_set(self, name: &str, index: usize, value: EventValue<'_>) -> bool {
        tree_list_put(self, name, 2, index, value)
    }

    /// Takes the item at `index` out of the list value `name`, after this step.
    pub fn tree_list_remove(self, name: &str, index: usize) -> bool {
        abi::tree_list_remove(self.0, name, i32::try_from(index).unwrap_or(i32::MAX))
    }

    /// Takes every item out of the list value `name`, after this step.
    pub fn tree_list_clear(self, name: &str) -> bool {
        abi::tree_list_clear(self.0, name)
    }

    /// Finishes the Run Function task the object's behaviour tree waits on (one whose Finishes is
    /// When the Script Says), as succeeded or failed, after this step.
    pub fn finish_tree_task(self, succeeded: bool) -> bool {
        abi::tree_finish(self.0, succeeded)
    }

    /// Sets the text of the element named `element` in the object's Interface, after this step.
    /// Buttons send the object's scripts `pressed:<name>`, toggles, sliders and text fields
    /// `changed:<name>` with their new value, and an element the focus moves to `focused:<name>`.
    pub fn set_interface_text(self, element: &str, text: &str) -> bool {
        abi::ui_set_text(self.0, element, text)
    }

    /// Sets an element's value: a toggle's state (0 or 1), a slider's number, a progress bar's fill.
    pub fn set_interface_value(self, element: &str, value: f64) -> bool {
        abi::ui_set_value(self.0, element, value)
    }

    /// Adds an element named `name` to the object's Interface, after this step, inside the element
    /// named `parent` ("" for the root): `what` is a kind (`button`, `text`, `progress`...) or a
    /// layout file (`ui/slot.bui`) used as a part, whose elements are then named `<name>/<element>`.
    pub fn add_interface_element(self, parent: &str, what: &str, name: &str) -> bool {
        abi::ui_add(self.0, parent, what, name)
    }

    /// Removes the element named `name` from the object's Interface, with what it holds.
    pub fn remove_interface_element(self, name: &str) -> bool {
        abi::ui_remove(self.0, name)
    }

    /// The value of the element named `element` in the object's Interface as it shows now (a
    /// toggle's 0 or 1, a slider's number, a bound game value); `None` when it has no such element.
    pub fn interface_value(self, element: &str) -> Option<f64> {
        abi::ui_value(self.0, element)
    }

    /// The text of the element named `element` as it shows now (what the player typed into a text
    /// field, too); `None` when it has no such element.
    pub fn interface_text(self, element: &str) -> Option<String> {
        abi::ui_text(self.0, element)
    }

    /// Shows or hides an element of the object's Interface, or the whole interface when `element`
    /// is empty.
    pub fn show_interface(self, element: &str, visible: bool) -> bool {
        abi::ui_show(self.0, element, visible)
    }

    /// Sets one style property of the element named `element` in the object's Interface, after
    /// this step, over what its layout and style files say (`"background"`, `"#ffb000"`); an empty
    /// `value` puts back what they say. A property or value that does not read is an error in the
    /// console.
    pub fn set_interface_style(self, element: &str, property: &str, value: &str) -> bool {
        abi::ui_set_style(self.0, element, property, value)
    }

    /// Adds the class `class` to an element of the object's Interface, after this step, so the
    /// style rules of that class apply to it.
    pub fn add_interface_class(self, element: &str, class: &str) -> bool {
        abi::ui_class(self.0, element, class, 1)
    }

    /// Takes the class `class` off an element of the object's Interface, after this step.
    pub fn remove_interface_class(self, element: &str, class: &str) -> bool {
        abi::ui_class(self.0, element, class, 0)
    }

    /// Makes `class` the only class of an element of the object's Interface (none when empty),
    /// after this step.
    pub fn set_interface_class(self, element: &str, class: &str) -> bool {
        abi::ui_class(self.0, element, class, 2)
    }

    /// Moves the keyboard and gamepad focus of the object's Interface to the element named
    /// `element`, after this step; the object's scripts then hear `focused:<name>`, as they do
    /// when the player moves the focus.
    pub fn focus_interface(self, element: &str) -> bool {
        abi::ui_focus(self.0, element)
    }

    /// Plays its Audio Source after this step; false when this call asked too often.
    pub fn play_sound(self) -> bool {
        abi::sound_play(self.0)
    }

    /// Stops the sounds it plays after this step.
    pub fn stop_sound(self) -> bool {
        abi::sound_stop(self.0)
    }

    /// Plays its Keyframe Animation from the start after this step; false when this call asked
    /// too often.
    pub fn play_keyframes(self) -> bool {
        abi::timeline_play(self.0)
    }

    /// Stops its Keyframe Animation where it is, after this step.
    pub fn stop_keyframes(self) -> bool {
        abi::timeline_stop(self.0)
    }

    /// Plays the cutscene of its Cutscene Player from the start after this step; its scripts hear
    /// `cutsceneStarted`. False when this call asked too often.
    pub fn play_cutscene(self) -> bool {
        abi::cutscene_play(self.0)
    }

    /// Stops its cutscene where it is after this step; the scene's own camera shows again.
    pub fn stop_cutscene(self) -> bool {
        abi::cutscene_stop(self.0)
    }

    /// Pauses its cutscene where it is (`true`), or goes on with it (`false`), after this step.
    pub fn pause_cutscene(self, paused: bool) -> bool {
        abi::cutscene_pause(self.0, paused)
    }

    /// Moves its cutscene to `seconds` from its start after this step. Going forward sends the
    /// messages it passes, in order, and plays none of its sounds.
    pub fn seek_cutscene(self, seconds: f32) -> bool {
        abi::cutscene_seek(self.0, seconds)
    }

    /// Whether its cutscene plays, as of the last step (not once stopped, paused or at its end).
    pub fn cutscene_playing(self) -> bool {
        abi::cutscene_playing(self.0)
    }

    /// Its name, as the step began.
    pub fn name(self) -> String {
        abi::name_of(self.0)
    }

    /// A way to find this object again in later steps (handles last one step): see [`Kept`].
    pub fn keep(self) -> Option<Kept> {
        Some(abi::object_ref(self.0)).filter(|r| *r != 0).map(Kept)
    }

    /// Whether it has a component whose fields scripts read (`Point Light`, `pointLight`).
    pub fn has(self, component: &str) -> bool {
        abi::component_get(self.0, component, "").is_some()
    }

    /// A field of one of its components (`"Point Light"`, `"intensity"`), or a property of a script on
    /// it by the script's name (`"Bob"`, `"speed"`), as the step began: a
    /// number in the first part, true/false as 1 or 0, a vector or colour in all three, a choice as
    /// its place (a Camera Picture's `refresh`: 0 Every Frame, 1 Every Few Frames, 2 When Asked).
    pub fn field(self, component: &str, field: &str) -> Option<[f32; 3]> {
        abi::component_get(self.0, component, field)
    }

    /// Sets a field of one of its components after this step, the way `field` reads it. False when
    /// it has no such field, the component is read only in play (Rigid Body, Collider, Character and the 2D ones),
    /// or this call asked too often; the console says once why, except for the last.
    pub fn set_field(self, component: &str, field: &str, value: [f32; 3]) -> bool {
        abi::component_set(self.0, component, field, value)
    }

    /// Its local transform.
    pub fn transform(self) -> Transform {
        let v = abi::transform_get_of(self.0);
        Transform { position: [v[0], v[1], v[2]], rotation: [v[3], v[4], v[5]], scale: [v[6], v[7], v[8]] }
    }

    /// Sets its local transform when this call ends.
    pub fn set_transform(self, t: &Transform) {
        let [p, r, s] = [t.position, t.rotation, t.scale];
        abi::transform_set_of(self.0, &[p[0], p[1], p[2], r[0], r[1], r[2], s[0], s[1], s[2]]);
    }

    /// The object it is a child of; `None` for an object at the top of the hierarchy.
    pub fn parent(self) -> Option<Object> {
        Some(abi::parent_of(self.0)).filter(|h| *h != 0).map(Object)
    }

    /// Its children, in the hierarchy's order, as the step began.
    pub fn children(self) -> impl Iterator<Item = Object> {
        (0..self.child_count()).filter_map(move |index| self.child(index))
    }

    /// How many children it has.
    pub fn child_count(self) -> usize {
        usize::try_from(abi::child_count(self.0)).unwrap_or(0)
    }

    /// Its child at `index` (from 0, in the hierarchy's order); `None` past the last.
    pub fn child(self, index: usize) -> Option<Object> {
        let index = i32::try_from(index).ok()?;
        Some(abi::child_of(self.0, index)).filter(|h| *h != 0).map(Object)
    }

    /// Where it is in the world: its transform and its parents', as this call reads them (what it
    /// set comes in). The rotation is in Euler degrees, as [`Transform`]'s; under a parent scaled
    /// unevenly and turned, the scale is the nearest one without a slant.
    pub fn world_transform(self) -> Transform {
        abi::world_transform_of(self.0).map_or(Transform::IDENTITY, |v| Transform::from_values(&v))
    }

    /// Its position in the world.
    pub fn world_position(self) -> [f32; 3] {
        self.world_transform().position
    }

    /// Its rotation in the world, in Euler degrees (X then Y then Z).
    pub fn world_rotation(self) -> [f32; 3] {
        self.world_transform().rotation
    }

    /// The way it faces in the world (its -Z axis), unit length.
    pub fn forward(self) -> [f32; 3] {
        self.axes()[2]
    }

    /// Its right in the world (its +X axis), unit length.
    pub fn right(self) -> [f32; 3] {
        self.axes()[0]
    }

    /// Its up in the world (its +Y axis), unit length.
    pub fn up(self) -> [f32; 3] {
        self.axes()[1]
    }

    /// Right, up and forward in the world; zeros for an object that is gone.
    fn axes(self) -> [[f32; 3]; 3] {
        let v = abi::world_axes_of(self.0).unwrap_or_default();
        [[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]]
    }

    /// Puts it at `position` in the world, turned as it is there, when this call ends: its local
    /// transform changes so that, under its parents as they are, it is there. False for an object
    /// that is gone or a parent scaled to nothing.
    pub fn set_world_position(self, position: [f32; 3]) -> bool {
        self.set_world_place(position, self.world_rotation())
    }

    /// Turns it to `rotation` (Euler degrees) in the world, where it is, when this call ends; as
    /// [`Object::set_world_position`].
    pub fn set_world_rotation(self, rotation: [f32; 3]) -> bool {
        self.set_world_place(self.world_position(), rotation)
    }

    /// Puts it at `position` turned to `rotation` (Euler degrees) in the world when this call ends,
    /// keeping its own scale. Under a parent scaled unevenly and turned, the rotation is as near
    /// as a local transform comes. False for an object that is gone or a parent scaled to nothing.
    pub fn set_world_place(self, position: [f32; 3], rotation: [f32; 3]) -> bool {
        let [p, r] = [position, rotation];
        abi::world_place_of(self.0, &[p[0], p[1], p[2], r[0], r[1], r[2]])
    }

    /// Deletes it and its children after this step. False when this call already asked too much.
    pub fn destroy(self) -> bool {
        abi::destroy(self.0)
    }

    /// Its position in double precision, relative to its parent: exact far from the world's centre,
    /// where the single-precision [`Transform`] rounds.
    pub fn position(self) -> [f64; 3] {
        abi::position_get_of(self.0)
    }

    /// Sets its position in double precision when this call ends.
    pub fn set_position(self, position: [f64; 3]) {
        abi::position_set_of(self.0, &position);
    }

    /// Sets its character's walking velocity (world units per second) after this step; it keeps
    /// walking until changed.
    pub fn walk(self, velocity: [f32; 3]) -> bool {
        abi::character_walk(self.0, velocity)
    }

    /// Makes its character jump with an upward speed after this step, if it stands on something.
    pub fn jump(self, speed: f32) -> bool {
        abi::character_jump(self.0, speed)
    }

    /// Lets its 2D character drop down through the one-way colliders and tiles it stands on, for
    /// `seconds` after this step (at most 5; a quarter of a second is usually enough).
    pub fn drop_through(self, seconds: f32) -> bool {
        abi::character_drop_through(self.0, seconds)
    }

    /// True while its character stands on something (as the step began).
    pub fn on_ground(self) -> bool {
        abi::character_grounded(self.0)
    }

    /// The velocity its character carries from step to step, as the step began: what jumps,
    /// gravity and pushes gave it, without its walking. `None` when it is not a character.
    pub fn character_velocity(self) -> Option<[f32; 3]> {
        abi::character_velocity(self.0)
    }

    /// Sets the velocity its character carries, in any direction and in the air or not, after
    /// this step: a short jump cuts the upward part, an air jump sets it, a dash sets the rest.
    /// Gravity keeps adding to it. A 2D character keeps X and Y.
    pub fn set_character_velocity(self, velocity: [f32; 3]) -> bool {
        abi::character_set_velocity(self.0, velocity, false)
    }

    /// Adds to the velocity its character carries after this step, as a knock-back does; pushes
    /// from several scripts in one step add up.
    pub fn push_character(self, velocity: [f32; 3]) -> bool {
        abi::character_set_velocity(self.0, velocity, true)
    }

    /// Sends its Navigation Agent to `point` (world space) along a path on the baked Navigation
    /// Areas after this step; on the way it goes around other agents. False when this call already
    /// asked too much.
    pub fn move_to(self, point: [f32; 3]) -> bool {
        abi::nav_move_to(self.0, point)
    }

    /// Stops its Navigation Agent where it is after this step.
    pub fn stop_moving(self) -> bool {
        abi::nav_stop(self.0)
    }

    /// Where its Navigation Agent is in going somewhere, as the step began.
    pub fn navigation(self) -> Navigation {
        match abi::nav_status(self.0) {
            1 => Navigation::Moving,
            2 => Navigation::Arrived,
            3 => Navigation::NoPath,
            _ => Navigation::Idle,
        }
    }

    /// Pushes its physics body by an impulse (world space, mass times change of velocity) after
    /// this step. False when this call already asked too much.
    pub fn push(self, impulse: [f32; 3]) -> bool {
        abi::apply_impulse(self.0, impulse)
    }

    /// Sets its physics body's velocity (world units per second) after this step.
    pub fn set_velocity(self, velocity: [f32; 3]) -> bool {
        abi::set_velocity(self.0, velocity)
    }

    /// Its physics body's velocity as the step began, if it has a body.
    pub fn velocity(self) -> Option<[f32; 3]> {
        abi::velocity_of(self.0)
    }

    /// Where its Spline is `distance` world units along from its first point, as the step began
    /// (round again on a closed spline, held at the ends of an open one), in world space; `None`
    /// when it has no Spline or the Splines module is off.
    pub fn spline_at(self, distance: f32) -> Option<SplinePlace> {
        abi::spline_sample(self.0, distance).map(|v| SplinePlace {
            point: [v[0], v[1], v[2]],
            direction: [v[3], v[4], v[5]],
            up: [v[6], v[7], v[8]],
            length: v[9],
        })
    }

    /// How long its Spline is, in world units, as the step began; `None` when it has none.
    pub fn spline_length(self) -> Option<f32> {
        self.spline_at(0.0).map(|place| place.length)
    }

    /// Sends a message and a number to its scripts ([`Script::message`]), after this step.
    /// False when this call already sent too many.
    pub fn send(self, message: &str, value: f32) -> bool {
        abi::send(self.0, message, value)
    }

    /// Makes another map of this object's own Input Map active. False when it has none of its own
    /// or no such map.
    pub fn set_input_map(self, map: &str) -> bool {
        abi::input_map_set(self.0, map)
    }
}

/// The messages a physics step sends both objects of a contact, after the step; the number is the
/// other object ([`Object::from_message`]).
pub mod contact {
    /// Another collider came into this object's trigger, or this object into another's.
    pub const TRIGGER_ENTER: &str = "triggerEnter";
    /// It left the trigger.
    pub const TRIGGER_EXIT: &str = "triggerExit";
    /// The colliders started touching.
    pub const COLLISION: &str = "collision";
    /// They stopped touching.
    pub const COLLISION_END: &str = "collisionEnd";
}

/// What a value of an event holds, as a script declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Number,
    Whole,
    Flag,
    Vector,
    Color,
    Text,
    Object,
}

impl ValueKind {
    fn code(self) -> &'static str {
        match self {
            ValueKind::Number => "number",
            ValueKind::Whole => "whole",
            ValueKind::Flag => "bool",
            ValueKind::Vector => "vector",
            ValueKind::Color => "color",
            ValueKind::Text => "text",
            ValueKind::Object => "object",
        }
    }
}

/// A function a script lets others call ([`Script::FUNCTIONS`]): its name, its inputs and outputs
/// in order, whether other scripts call it through the script's component (`invoke`: a visual
/// script's Call Function, or [`Component::call`]; [`Script::call`] runs it at once and gives back
/// its outputs) and whether a behaviour tree's Run Function does (`tree`: the message `call:` and
/// the name, in [`Script::message`]).
///
/// Only functions whose inputs and outputs are each one value (not a list, a map or a component)
/// can be called through a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: &'static str,
    pub inputs: &'static [(&'static str, ValueKind)],
    pub outputs: &'static [(&'static str, ValueKind)],
    pub invoke: bool,
    pub tree: bool,
}

/// A value a function gives back, or that [`Component::call`] brings back from one.
#[derive(Clone, Debug, PartialEq)]
pub enum CallValue {
    Number(f32),
    Whole(i32),
    Flag(bool),
    /// A vector or a colour.
    Vector([f32; 3]),
    Text(String),
    Object(Option<Object>),
}

impl CallValue {
    /// As an event's value, to give it to the host.
    fn as_event(&self) -> abi::EventSlot<'_> {
        match self {
            CallValue::Number(v) => abi::EventSlot::Number(*v),
            CallValue::Whole(v) => abi::EventSlot::Whole(*v),
            CallValue::Flag(v) => abi::EventSlot::Flag(*v),
            CallValue::Vector(v) => abi::EventSlot::Vector(*v),
            CallValue::Text(t) => abi::EventSlot::Text(t),
            CallValue::Object(o) => abi::EventSlot::Object(o.map_or(0, |o| o.0)),
        }
    }
}

/// What a function another script ran gave back ([`Component::call`]), in the order it declares
/// its outputs. Each reader converts as an event's values do (a whole number reads as a number) and
/// gives the type's zero for an output that is not there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outputs(Vec<CallValue>);

impl Outputs {
    /// The output at `index`, as given.
    pub fn get(&self, index: usize) -> Option<&CallValue> {
        self.0.get(index)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn number(&self, index: usize) -> f32 {
        match self.get(index) {
            Some(CallValue::Number(v)) => *v,
            Some(CallValue::Whole(v)) => *v as f32,
            Some(CallValue::Flag(v)) => f32::from(u8::from(*v)),
            _ => 0.0,
        }
    }

    pub fn whole(&self, index: usize) -> i32 {
        match self.get(index) {
            Some(CallValue::Whole(v)) => *v,
            _ => self.number(index) as i32,
        }
    }

    pub fn flag(&self, index: usize) -> bool {
        match self.get(index) {
            Some(CallValue::Flag(v)) => *v,
            _ => self.number(index) != 0.0,
        }
    }

    pub fn vector(&self, index: usize) -> [f32; 3] {
        match self.get(index) {
            Some(CallValue::Vector(v)) => *v,
            _ => [0.0; 3],
        }
    }

    pub fn text(&self, index: usize) -> &str {
        match self.get(index) {
            Some(CallValue::Text(t)) => t,
            _ => "",
        }
    }

    pub fn object(&self, index: usize) -> Option<Object> {
        match self.get(index) {
            Some(CallValue::Object(o)) => *o,
            _ => None,
        }
    }

    /// The outputs, as given.
    pub fn into_vec(self) -> Vec<CallValue> {
        self.0
    }
}

/// Why [`Component::call`] ran nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The component's object is gone, or its script does not run (or not yet).
    NoComponent,
    /// Its script declares no such function that others may call.
    NoFunction,
    /// Its script declares the function but was built before such calls (an older SDK).
    NotCallable,
    /// Calls do not run here: a drawing event changes nothing.
    NotHere,
}

/// Runs the function at `function` in `T::FUNCTIONS` for a script that calls it through this
/// script's component (used by [`script!`]): its outputs go back to the host. False when the
/// script does not answer it.
#[doc(hidden)]
pub fn answer_call<T: Script>(script: &mut T, function: i32) -> bool {
    let Some(declared) = usize::try_from(function).ok().and_then(|i| T::FUNCTIONS.get(i)) else { return false };
    let Some(outputs) = script.call(declared.name) else { return false };
    let values: Vec<abi::EventSlot<'_>> = outputs.iter().map(CallValue::as_event).collect();
    abi::call_return(&values);
    true
}

/// An event a script declares ([`Script::EVENTS`]): its name and its values, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub name: &'static str,
    pub values: &'static [(&'static str, ValueKind)],
}

/// A script on an object, Rust or visual alike: what events are triggered on and subscribed to.
/// Like an [`Object`], it lasts for one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Component {
    object: Object,
    /// The script's place among its object's scripts, plus one.
    script: i32,
}

impl Component {
    /// This script, as a component of its object.
    pub fn this() -> Option<Self> {
        Some(Self { object: Object::this()?, script: abi::self_component() }).filter(|c| c.script != 0)
    }

    /// The object it is on.
    pub fn object(self) -> Object {
        self.object
    }

    /// Whether its script is the script `base` (by the name the Inspector shows, or its file's
    /// name) or derives from it, at most 16 bases deep; false for a component that is gone.
    pub fn is(self, base: &str) -> bool {
        abi::component_is(self.object.0, self.script, base)
    }

    /// Triggers its script's event `name` with `values` on it alone, after this step; the scripts
    /// subscribed to it hear it too. False when this call already sent too many.
    pub fn trigger_event(self, name: &str, values: &[EventValue<'_>]) -> bool {
        abi::event_send_to(self.object.0, self.script, name, &event_slots(values))
    }

    /// From now on this script hears the event `name` whenever it happens on this component, in
    /// [`Script::message`] as `<its script>/<name>`, with [`event::source`] saying where.
    pub fn subscribe(self, name: &str) -> bool {
        abi::event_subscribe(self.object.0, self.script, name, true)
    }

    /// Stops this script hearing the event it subscribed to.
    pub fn unsubscribe(self, name: &str) -> bool {
        abi::event_subscribe(self.object.0, self.script, name, false)
    }

    /// Runs the function `name` of this component's script now, with `inputs` in the order it
    /// declares them, and gives back its outputs; it may be a visual script or a Rust one. The
    /// function sees the objects as the step began, and what it changes happens after the step, as
    /// for any script. Calls may nest 16 deep; calling a script that is running higher up the chain
    /// (this one, say) stops the calling script with an error, as does a function that fails. A
    /// script that calls functions of other scripts runs alone when a step runs on several threads
    /// (a Rust script built into a game natively declares [`Script::ALONE`] for that).
    pub fn call(self, name: &str, inputs: &[EventValue<'_>]) -> Result<Outputs, CallError> {
        let (answer, outputs) = abi::call_function(self.object.0, self.script, name, &event_slots(inputs));
        match answer {
            1 => Ok(Outputs(
                outputs
                    .into_iter()
                    .map(|slot| match slot {
                        abi::CallSlot::Number(v) => CallValue::Number(v),
                        abi::CallSlot::Whole(v) => CallValue::Whole(v),
                        abi::CallSlot::Flag(v) => CallValue::Flag(v),
                        abi::CallSlot::Vector(v) => CallValue::Vector(v),
                        abi::CallSlot::Text(t) => CallValue::Text(t),
                        abi::CallSlot::Object(h) => CallValue::Object(Some(h).filter(|h| *h != 0).map(Object)),
                    })
                    .collect(),
            )),
            -1 => Err(CallError::NoFunction),
            -2 => Err(CallError::NotCallable),
            -3 => Err(CallError::NotHere),
            _ => Err(CallError::NoComponent),
        }
    }
}

fn event_slots<'a>(values: &[EventValue<'a>]) -> Vec<abi::EventSlot<'a>> {
    values
        .iter()
        .map(|value| match *value {
            EventValue::Number(v) => abi::EventSlot::Number(v),
            EventValue::Whole(v) => abi::EventSlot::Whole(v),
            EventValue::Flag(v) => abi::EventSlot::Flag(v),
            EventValue::Vector(v) => abi::EventSlot::Vector(v),
            EventValue::Text(t) => abi::EventSlot::Text(t),
            EventValue::Object(o) => abi::EventSlot::Object(o.map_or(0, |o| o.0)),
        })
        .collect()
}

/// An item of a tree's list or a value of its map, as scripts read it.
fn tree_item(slot: abi::TreeSlot) -> TreeItem {
    match slot {
        abi::TreeSlot::Number(v) => TreeItem::Number(v),
        abi::TreeSlot::Whole(v) => TreeItem::Whole(v),
        abi::TreeSlot::Flag(v) => TreeItem::Flag(v),
        abi::TreeSlot::Vector(v) => TreeItem::Vector(v),
        abi::TreeSlot::Text(t) => TreeItem::Text(t),
        abi::TreeSlot::Object(h) => TreeItem::Object(Some(h).filter(|h| *h != 0).map(Object)),
    }
}

/// Asks to change a tree's list value with `tree_list_put`.
fn tree_list_put(object: Object, name: &str, op: i32, index: usize, value: EventValue<'_>) -> bool {
    let slot = event_slots(&[value]).pop();
    slot.is_some_and(|slot| abi::tree_list_put(object.0, name, op, i32::try_from(index).unwrap_or(i32::MAX), &slot))
}

/// An item of a behaviour tree's list value, or a value of its map, as [`Object::tree_list`] and
/// [`Object::tree_map`] read them: a number list's items are numbers, a text or file list's text,
/// and so on.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeItem {
    Number(f32),
    Whole(i32),
    Flag(bool),
    Vector([f32; 3]),
    Text(String),
    Object(Option<Object>),
}

/// A value an event brings: what a visual script's Trigger Event sends and On Event gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventValue<'a> {
    Number(f32),
    Whole(i32),
    Flag(bool),
    Vector([f32; 3]),
    Text(&'a str),
    Object(Option<Object>),
}

/// Triggers the event `name` with `values` on the scripts of `to`, or of every object with
/// `None`, after this step. Visual scripts hear it with On Event; Rust scripts in
/// [`Script::message`] under the event's name, reading its values with [`event`]. False when this
/// call already sent too many.
pub fn trigger_event(to: Option<Object>, name: &str, values: &[EventValue<'_>]) -> bool {
    abi::event_send(to.map_or(-1, |o| o.0), name, &event_slots(values))
}

/// The values of the event being delivered, by position, read in [`Script::message`]. A value of
/// another kind, or past the last, reads as zero, false, empty or none.
pub mod event {
    use super::{Object, abi};

    fn at(index: usize) -> i32 {
        i32::try_from(index).unwrap_or(i32::MAX)
    }

    pub fn number(index: usize) -> f32 {
        abi::event_number(at(index))
    }

    pub fn whole(index: usize) -> i32 {
        abi::event_whole(at(index))
    }

    pub fn flag(index: usize) -> bool {
        abi::event_flag(at(index))
    }

    pub fn vector(index: usize) -> [f32; 3] {
        abi::event_vector(at(index))
    }

    pub fn text(index: usize) -> String {
        abi::event_text(at(index))
    }

    pub fn object(index: usize) -> Option<Object> {
        Some(abi::event_object(at(index))).filter(|h| *h != 0).map(Object)
    }

    /// The component a subscribed event happened on, while this script hears it; `None` otherwise.
    pub fn source() -> Option<super::Component> {
        let object = Object(abi::event_source());
        let script = abi::event_source_component();
        (object.0 != 0 && script != 0).then_some(super::Component { object, script })
    }
}

/// Sends a message and a number to the scripts of every object, after this step. False when
/// this call already sent too many.
pub fn send_to_all(message: &str, value: f32) -> bool {
    abi::send(-1, message, value)
}

/// The name of the message being delivered (used by [`script!`]).
#[doc(hidden)]
pub fn message_name() -> String {
    abi::message_name()
}

/// Places a copy of a prefab file (a path relative to the project folder) at a world position
/// after this step. False when this call already asked too much.
pub fn spawn(prefab: &str, position: [f32; 3]) -> bool {
    abi::spawn(prefab, position)
}

/// A place on a Spline ([`Object::spline_at`]), in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplinePlace {
    pub point: [f32; 3],
    /// The way the spline runs there, unit length.
    pub direction: [f32; 3],
    /// Square to the direction, as near to world +Y as that allows.
    pub up: [f32; 3],
    /// The whole spline's length, in world units.
    pub length: f32,
}

/// What a ray or a moving ball hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub object: Object,
    /// Distance from the ray's origin, in world units.
    pub distance: f32,
    /// Where the ray hit, in world space.
    pub point: [f32; 3],
}

/// The first collider a ray from `origin` along `direction` hits within `max` (this script's own
/// object is left out), as the objects were when the step began. Rays meet colliders only, as
/// physics does: a Mesh Collider by its model's triangles, a Convex one by the convex shape around
/// its model; triggers, and meshes and sprites without a collider, are left out.
pub fn raycast(origin: [f32; 3], direction: [f32; 3], max: f32) -> Option<Hit> {
    let (handle, v) = abi::raycast(origin, direction, max);
    (handle != 0).then_some(Hit { object: Object(handle), distance: v[0], point: [v[1], v[2], v[3]] })
}

/// The first collider a ball of `radius` touches when it moves from `origin` along
/// `direction` up to `max` (this script's own object is left out), as the objects were when the
/// step began: `distance` is how far the ball's centre went and `point` where it touched. 2D
/// colliders meet it as a circle, Mesh and Convex Colliders as the box around their model; a
/// radius of 0 is a ray.
pub fn sweep(origin: [f32; 3], direction: [f32; 3], radius: f32, max: f32) -> Option<Hit> {
    let (handle, v) = abi::sweep(origin, direction, radius, max);
    (handle != 0).then_some(Hit { object: Object(handle), distance: v[0], point: [v[1], v[2], v[3]] })
}

/// The layers a query looks on: bit `n` for layer `n` (0 to 31). The project names them in
/// Project Settings > Layers; 0 is Default, 1 Player and 2 Triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers(pub u32);

impl Layers {
    /// Every layer.
    pub const ALL: Layers = Layers(u32::MAX);

    /// The layers named, by the names the project gives them (letter case aside). A name the
    /// project has not given stops the script with a reason.
    pub fn named(names: &[&str]) -> Layers {
        if names.is_empty() {
            return Layers(0);
        }
        Layers(abi::layer_mask(&names.join(",")))
    }

    /// One layer, by number; none for a number past 31.
    pub fn only(layer: u32) -> Layers {
        Layers(1u32.checked_shl(layer).unwrap_or(0))
    }
}

/// The number of the layer the project names `name` (letter case aside).
pub fn layer_named(name: &str) -> Option<u32> {
    abi::layer_named(name)
}

/// The name the project gives a layer; empty for one without a name.
pub fn layer_name(layer: u32) -> String {
    abi::layer_name(layer)
}

/// An area to look in with [`overlap`]: where it is turned, in degrees about X, Y and Z, as a
/// transform's rotation is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Area {
    Ball {
        radius: f32,
    },
    /// Its whole size.
    Box {
        size: [f32; 3],
        rotation: [f32; 3],
    },
    /// Upright before it is turned: its radius and whole height.
    Capsule {
        radius: f32,
        height: f32,
        rotation: [f32; 3],
    },
}

/// The objects whose colliders an area around `centre` touches or holds, as the objects were when
/// the step began: a character's capsule, a collider (not a trigger) or a Tile Map's solid tiles,
/// not a mesh or sprite without one; this script's own object is left out. Only colliders on
/// `layers` count. In hierarchy order. 2D colliders are met at any depth.
pub fn overlap(centre: [f32; 3], area: Area, layers: Layers) -> Vec<Object> {
    let (kind, size, rotation) = match area {
        Area::Ball { radius } => (0, [radius, 0.0, 0.0], [0.0; 3]),
        Area::Box { size, rotation } => (1, size, rotation),
        Area::Capsule { radius, height, rotation } => (2, [radius, height, 0.0], rotation),
    };
    abi::overlap(kind, centre, size, rotation, layers.0).into_iter().map(Object).collect()
}

/// Every collider a ray from `origin` along `direction` meets within `max`, each once, nearest
/// first, as [`overlap`] finds colliders. With a `radius` above 0 a ball of that size moves along
/// the ray, as [`sweep`] moves it. Only colliders on `layers` count.
pub fn raycast_all(origin: [f32; 3], direction: [f32; 3], radius: f32, max: f32, layers: Layers) -> Vec<Hit> {
    abi::raycast_all(origin, direction, radius, max, layers.0)
        .into_iter()
        .map(|(handle, v)| Hit { object: Object(handle), distance: v[0], point: [v[1], v[2], v[3]] })
        .collect()
}

/// Where a Navigation Agent is in going somewhere ([`Object::navigation`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Navigation {
    /// Not sent anywhere, stopped, or not an agent.
    Idle,
    /// On its way.
    Moving,
    /// It reached the point it was sent to.
    Arrived,
    /// There is no way to the point it was sent to.
    NoPath,
}

/// The corners of a way on the baked Navigation Areas from `from` to `to`, around what is in the
/// way and across open Navigation Links, the first where it starts; `None` when there is none.
pub fn find_path(from: [f32; 3], to: [f32; 3]) -> Option<Vec<[f32; 3]>> {
    abi::nav_path(from, to)
}

/// A gamepad's sticks and triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

/// A gamepad's buttons. South is the bottom face button, North the top one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadButton {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    Select,
    Start,
    LeftStick,
    RightStick,
    Up,
    Down,
    Left,
    Right,
}

/// An input action's value by its kind: a trigger 1 in the step it goes down, held 1 while down,
/// value how far it is pressed (0 to 1). Name it `Jump` for the active map or `Player/Jump`; an
/// action of a map that is not active, or an unknown one, reads 0. This object's own Input Map
/// (an Input Map component) answers before the project's.
pub fn action(name: &str) -> f32 {
    abi::action(name)
}

/// True while an input action reads more than half: held down, or a trigger in its step. A
/// trigger reads only in its first step; [`action_down`] says whether it is still held.
pub fn action_held(name: &str) -> bool {
    abi::action(name) > 0.5
}

/// True while the action is held down, whatever its kind (a value action past half).
pub fn action_down(name: &str) -> bool {
    abi::action_state(name) & 1 != 0
}

/// True in the step the action went down, whatever its kind.
pub fn action_pressed(name: &str) -> bool {
    abi::action_state(name) & 2 != 0
}

/// True in the step the action came up, whatever its kind: a short jump ends here.
pub fn action_released(name: &str) -> bool {
    abi::action_state(name) & 4 != 0
}

/// Makes another map of the project's Input Map active (`Menu`, `Player`). False when it has no
/// such map. Only the active map's actions read.
pub fn set_input_map(map: &str) -> bool {
    abi::input_map_set(0, map)
}

/// Starts listening for a new binding for an action of the project's Input Map (`Jump`, or
/// `Player/Jump` for a map that is not active): the next key, mouse button, gamepad button or
/// stick pressed takes its binding at `slot` (0 the first; one past the last adds one). What is
/// held when listening begins counts only once let go, Esc cancels, and no action reads while it
/// listens. The player's bindings are kept between plays. False for an unknown action or a slot
/// past the end.
pub fn rebind_action(action: &str, slot: usize) -> bool {
    abi::binding_listen(action, slot)
}

/// Stops listening for a new binding; false when it was not listening.
pub fn cancel_rebind() -> bool {
    abi::binding_cancel()
}

/// Whether rebinding listens for the next input now.
pub fn rebinding() -> bool {
    abi::binding_listening()
}

/// Gives an action its bindings from the Input Map again (`None`: every action), and keeps that.
pub fn reset_bindings(action: Option<&str>) -> bool {
    abi::binding_reset(action.unwrap_or(""))
}

/// The action's bindings as a player reads them (`Space`, `Gamepad South`, `Left Stick Up`);
/// `None` for an action the project's Input Map does not have.
pub fn binding_names(action: &str) -> Option<Vec<String>> {
    abi::bindings(action, true)
}

/// The action's bindings as an Input Map writes them (`key:Space`, `pad:South`).
pub fn bindings(action: &str) -> Option<Vec<String>> {
    abi::bindings(action, false)
}

/// The actions of the same map that share a binding with this one (`Player/Fire`), so a menu can
/// say so after a rebinding.
pub fn binding_conflicts(action: &str) -> Vec<String> {
    abi::binding_conflicts(action)
}

/// One finger on the game view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// The finger's number while it is down, from 1; a finger put down later gets a new one.
    pub id: u32,
    /// Where it is, from -1 to 1 across the view (x right, y up).
    pub position: [f32; 2],
}

/// The fingers on the game view, in the order they went down.
pub fn touches() -> Vec<Touch> {
    (0..abi::touch_count()).filter_map(|i| abi::touch_point(i).map(|(id, position)| Touch { id, position })).collect()
}

/// How many fingers are on the game view.
pub fn touch_count() -> usize {
    abi::touch_count()
}

/// Which way a swipe went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swipe {
    Left,
    Right,
    Up,
    Down,
}

/// True in the step a finger tapped (down and up quickly without moving).
pub fn tapped() -> bool {
    abi::gesture(0) != 0.0
}

/// True in the step a second tap came soon after the first, near it.
pub fn double_tapped() -> bool {
    abi::gesture(1) != 0.0
}

/// True in the step a finger has rested long enough without moving (once per press).
pub fn long_pressed() -> bool {
    abi::gesture(2) != 0.0
}

/// The way a finger swept across the view and lifted, in that step.
pub fn swiped() -> Option<Swipe> {
    match abi::gesture(3) as i32 {
        1 => Some(Swipe::Left),
        2 => Some(Swipe::Right),
        3 => Some(Swipe::Up),
        4 => Some(Swipe::Down),
        _ => None,
    }
}

/// While one finger drags: how far it moved in this step, in the view's units (+Y up).
pub fn drag() -> Option<[f32; 2]> {
    (abi::gesture(8) != 0.0).then(|| [abi::gesture(4), abi::gesture(5)])
}

/// Two fingers: how far apart they are now over how far they were at the last step (above 1
/// spreading, below 1 pinching; 1 otherwise). Multiply a zoom by it.
pub fn pinch() -> f32 {
    abi::gesture(6)
}

/// Two fingers: how far they turned in this step, in radians, counterclockwise positive.
pub fn two_finger_turn() -> f32 {
    abi::gesture(7)
}

/// Where this step's gesture is (the tap, the long press, where a swipe started, the dragging
/// finger, between two fingers), in the view's units.
pub fn gesture_position() -> Option<[f32; 2]> {
    abi::gesture_at()
}

/// What asking a gamepad to vibrate came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vibration {
    /// It vibrates after this step.
    Asked,
    /// No gamepad here can vibrate: none is connected, or this system or browser cannot.
    NotSupported,
    /// This call asked too much already.
    TooMany,
}

/// Makes the gamepad vibrate after this step: its strong (low, heavy) and weak (high, light)
/// motors, each 0 to 1, for `seconds` (at most 10); a new ask replaces the one before.
pub fn vibrate_pad(strong: f32, weak: f32, seconds: f32) -> Vibration {
    match abi::pad_vibrate(strong, weak, seconds) {
        1 => Vibration::Asked,
        -1 => Vibration::NotSupported,
        _ => Vibration::TooMany,
    }
}

/// Whether a gamepad that can vibrate is connected here.
pub fn pad_can_vibrate() -> bool {
    abi::pad_can_vibrate()
}

/// A value of the game's state, shared by every script while the game runs; `None` until a
/// script or an agent sets it (the state starts empty).
pub fn game_value(name: &str) -> Option<f64> {
    abi::state_get(0, 0, name)
}

/// Sets a value of the game's state. False for an empty or too long name (over 64 bytes), a
/// number that is not finite, or a state that already holds too many values.
pub fn set_game_value(name: &str, value: f64) -> bool {
    abi::state_set(0, 0, name, value)
}

/// A value of a player's state (`None` for the first player, an object with Player Control);
/// `None` until it is set, or when there is no such player.
pub fn player_value(player: Option<Object>, name: &str) -> Option<f64> {
    abi::state_get(1, player.map_or(0, |p| p.0), name)
}

/// Sets a value of a player's state (`None` for the first player). False as for
/// [`set_game_value`], or when there is no such player.
pub fn set_player_value(player: Option<Object>, name: &str, value: f64) -> bool {
    abi::state_set(1, player.map_or(0, |p| p.0), name, value)
}

/// A saved value: kept from one play to the next in the project (such as a best score); `None`
/// until it is set.
pub fn saved_value(name: &str) -> Option<f64> {
    abi::state_get(2, 0, name)
}

/// Sets a saved value; it is written to the project when play stops or the game ends. False as
/// for [`set_game_value`].
pub fn set_saved_value(name: &str, value: f64) -> bool {
    abi::state_set(2, 0, name, value)
}

/// Ends the game as won or lost. Every script then gets the message `gameWon` or `gameLost`.
/// Only the first ending counts: false when the game has already ended.
pub fn end_game(won: bool) -> bool {
    abi::game_end(won)
}

/// True while a gamepad is connected.
pub fn pad_connected() -> bool {
    abi::pad_connected()
}

/// A stick from -1 to 1 (x right, y up) or a trigger from 0 to 1; 0 without a gamepad.
pub fn pad_axis(axis: PadAxis) -> f32 {
    abi::pad_axis(axis as i32)
}

/// True while the button is held on the gamepad.
pub fn pad_button(button: PadButton) -> bool {
    abi::pad_button(button as i32)
}

/// Behaviour of one scripted object. One value lives per object for the whole play session.
///
/// Its methods' names are kept: a script's own method of the same name, called as `self.name()`,
/// may run this trait's instead (see [the crate's docs](crate#names-script-keeps)).
pub trait Script: Default + Send + 'static {
    /// Properties the editor shows on this script, with their defaults. `property(name)` returns
    /// the value set in the scene, or this default.
    const PROPERTIES: &'static [Property] = &[];
    /// Where Add Component lists the script: folders, then its name (`"Light/Flicker"`). Empty
    /// for the Scripts folder, under the module's name.
    const MENU: &'static str = "";
    /// How the properties show in the Inspector: groups, labels, sliders, buttons and more (see
    /// [`Layout`]). Empty for one row each, in the order of [`Script::PROPERTIES`].
    const INSPECTOR: &'static [Layout] = &[];
    /// Events this script declares: what other scripts (Rust or visual) and the interface can
    /// trigger on its component, and subscribe to. They arrive in [`Script::message`] under their name.
    const EVENTS: &'static [Event] = &[];
    /// Functions other scripts and behaviour trees can call (see [`Function`]): [`Script::call`]
    /// runs those other scripts call through its component, [`Script::message`] answers a tree's.
    const FUNCTIONS: &'static [Function] = &[];
    /// The script this one derives from, by name (`"Mover"`): its components are then of that
    /// script's type too. Empty for none.
    const BASE: &'static str = "";
    /// Runs alone: when the engine runs a step's updates on several threads, this script waits for
    /// the updates before it and runs by itself, with all its objects in one call, seeing what they
    /// set this step, as on one thread. Otherwise its objects may be split across several instances
    /// of the module that run at once, each with its own `static`s and its own [`Script::update_many`].
    /// Set it when the script reads, in the same step, what scripts of other objects set (other
    /// objects' transforms, or the game's state), or works on all its objects together.
    const ALONE: bool = false;
    /// Draws each time the Scene view does: [`Script::draw`] runs for every object of the script,
    /// in the editor outside play too (see [`draw`]).
    const DRAWS: bool = false;
    /// Draws while the object is selected: [`Script::draw_selected`] runs for it.
    const DRAWS_SELECTED: bool = false;

    /// Reads the properties the script uses into its own fields. Runs before `init`, and again
    /// before the script next runs whenever they may have changed: set in the Inspector during
    /// play, by another script or by this one. Reading them here instead of in `update` saves a
    /// lookup by name every step.
    fn read_properties(&mut self) {}
    /// Runs once when the script's object is ready: every script loaded with it (all of a scene
    /// when play starts) runs `init` before any runs `start`.
    fn init(&mut self) {}
    /// Runs once after every script loaded with it ran `init`: when play mode starts, or after a
    /// hot reload.
    fn start(&mut self) {}
    /// Runs every simulation step; `dt` is the step length in seconds.
    fn update(&mut self, dt: f32) {
        let _ = dt;
    }
    /// Runs every simulation step for every object of this script at once, in place of `update`:
    /// the hot path for a script on many objects. [`Many::iter_mut`] gives each running object's
    /// script and transform. The default runs `update` for each object.
    fn update_many(objects: &mut Many<'_, Self>, dt: f32) {
        objects.update_each(dt);
    }
    /// Runs when a script sends a message to this object or to every object.
    fn message(&mut self, name: &str, value: f32) {
        let _ = (name, value);
    }
    /// Runs the function `name` of [`Script::FUNCTIONS`] that another script calls through this
    /// script's component, at once, nested in its call: read the inputs with [`event`]
    /// (`event::number(0)` is the first) and give back the outputs in the order the function
    /// declares them. Text given back is copied to the caller. `None` when the script does not
    /// answer `name`: the caller then gets nothing back.
    fn call(&mut self, name: &str) -> Option<Vec<CallValue>> {
        let _ = name;
        None
    }
    /// Runs each time the Scene view draws, when [`Script::DRAWS`] is set: in the editor (outside
    /// play too, where `init` and `start` have not run) and while playing. Draw with [`draw`]; what
    /// it changes of the scene or the game is left out.
    fn draw(&mut self) {}
    /// As [`Script::draw`], only while the object is selected, when [`Script::DRAWS_SELECTED`] is set.
    fn draw_selected(&mut self) {}
}

/// Exports `ty` (a [`Script`]) to the host. Use once per script crate. Built for WebAssembly it
/// exports the ABI's functions; built natively (a game exported in native mode) it gives
/// `bayleaf_native()`, which the game's player registers.
#[macro_export]
macro_rules! script {
    ($ty:ty) => {
        /// This script for a game that builds it in natively.
        #[cfg(not(target_arch = "wasm32"))]
        pub fn bayleaf_native() -> $crate::native::NativeScript {
            $crate::native::NativeScript::of::<$ty>()
        }

        // One instance runs every object of this script: each one's value by its slot, which the
        // host hands out (`docs/script-abi.md`, "Modules that run many objects").
        #[cfg(target_arch = "wasm32")]
        static BAYLEAF_SLOTS: ::std::sync::Mutex<Vec<Option<$ty>>> = ::std::sync::Mutex::new(Vec::new());

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_abi() -> i32 {
            $crate::ABI_VERSION
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_describe() -> u64 {
            static DESCRIPTION: ::std::sync::OnceLock<String> = ::std::sync::OnceLock::new();
            let text = DESCRIPTION.get_or_init(|| {
                $crate::with_callable(
                    $crate::with_drawing(
                        $crate::describe(
                            <$ty as $crate::Script>::PROPERTIES,
                            <$ty as $crate::Script>::MENU,
                            <$ty as $crate::Script>::INSPECTOR,
                            <$ty as $crate::Script>::EVENTS,
                            <$ty as $crate::Script>::ALONE,
                        ),
                        <$ty as $crate::Script>::DRAWS,
                        <$ty as $crate::Script>::DRAWS_SELECTED,
                    ),
                    <$ty as $crate::Script>::BASE,
                    <$ty as $crate::Script>::FUNCTIONS,
                )
            });
            $crate::pack(text)
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_attach(slot: i32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            let Ok(slot) = usize::try_from(slot) else { return };
            if slots.len() <= slot {
                slots.resize_with(slot + 1, || None);
            }
            slots[slot] = Some(<$ty as ::core::default::Default>::default());
            $crate::batch::attached(slot);
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_detach(slot: i32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(value) = usize::try_from(slot).ok().and_then(|slot| slots.get_mut(slot)) {
                *value = None;
            }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_init_slot(slot: i32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Some(script)) = usize::try_from(slot).ok().and_then(|slot| slots.get_mut(slot))
                && $crate::ready(script, slot)
            {
                $crate::Script::init(script);
            }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_start_slot(slot: i32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Some(script)) = usize::try_from(slot).ok().and_then(|slot| slots.get_mut(slot))
                && $crate::ready(script, slot)
            {
                $crate::Script::start(script);
            }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_update_all(dt: f32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            $crate::batch::begin();
            {
                let mut many = $crate::Many::of_frame(&mut slots[..]);
                <$ty as $crate::Script>::update_many(&mut many, dt);
            }
            $crate::batch::end();
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_draw_slot(slot: i32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Some(script)) = usize::try_from(slot).ok().and_then(|slot| slots.get_mut(slot))
                && $crate::ready(script, slot)
            {
                $crate::Script::draw(script);
            }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_draw_selected_slot(slot: i32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Some(script)) = usize::try_from(slot).ok().and_then(|slot| slots.get_mut(slot))
                && $crate::ready(script, slot)
            {
                $crate::Script::draw_selected(script);
            }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_call_slot(slot: i32, function: i32) -> i32 {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Some(script)) = usize::try_from(slot).ok().and_then(|slot| slots.get_mut(slot))
                && $crate::ready(script, slot)
            {
                return i32::from($crate::answer_call(script, function));
            }
            0
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_message_slot(slot: i32, value: f32) {
            let mut slots = BAYLEAF_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Some(script)) = usize::try_from(slot).ok().and_then(|slot| slots.get_mut(slot))
                && $crate::ready(script, slot)
            {
                $crate::Script::message(script, &$crate::message_name(), value);
            }
        }
    };
}

/// One object's entry in the frame of a module that runs many objects, as `frame_get` writes it
/// (see `docs/script-abi.md`): 64 bytes, the transform first.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub(crate) struct Entry {
    pub(crate) transform: Transform,
    pub(crate) flags: u32,
    pub(crate) position: [f64; 3],
}

const _: () = assert!(std::mem::size_of::<Entry>() == 64);

impl Entry {
    pub(crate) const EMPTY: Entry = Entry { transform: Transform::IDENTITY, flags: 0, position: [0.0; 3] };
}

/// What a module that runs many objects keeps about the update of all of them (used by
/// [`script!`]): which object the calls are about, every object's entry for the step (read from the
/// host in one call and written back in one), and each object's properties as last read, so its
/// update needs no host call for them. Outside such an update (and off WebAssembly) every call goes
/// to the host as usual.
#[doc(hidden)]
pub mod batch {
    #[cfg(target_arch = "wasm32")]
    use crate::Entry;

    /// The entry's flags (see `docs/script-abi.md`).
    pub(crate) const RUNNING: u32 = 1;
    #[cfg(target_arch = "wasm32")]
    const PROPERTIES: u32 = 2;
    pub(crate) const CHANGED: u32 = 4;
    /// The object being updated, so the host knows whose update an error was in.
    pub(crate) const CURRENT: u32 = 8;
    /// The flags take the low bits of their word; the object's handle is the rest.
    #[cfg(target_arch = "wasm32")]
    const HANDLE_SHIFT: u32 = 4;
    /// Other objects' transforms kept during an update of all.
    #[cfg(target_arch = "wasm32")]
    const OTHERS: usize = 4;

    #[cfg(target_arch = "wasm32")]
    struct Frame {
        data: Vec<Entry>,
        /// How many objects the frame holds; 0 outside an update of all.
        count: usize,
        /// The object the calls are about, while the frame holds it.
        current: Option<usize>,
        /// The entries are out with a [`crate::Many`]: the object the calls are about is its item's.
        many: bool,
        /// The play time, once asked in this update of all.
        time: Option<f64>,
        /// Each object's number properties as last read, by slot.
        properties: Vec<Vec<(String, f32)>>,
        /// The slots whose script is to read its properties before it runs again.
        due: Vec<bool>,
        /// The object the host has selected, as far as this module knows: it is selected only before
        /// a call to the host needs it.
        host: Option<usize>,
        /// Other objects' transforms read in this update of all, by handle (0: an empty place), and
        /// the place the next one takes. Forgotten when this module sets another object's transform.
        others: [(i32, [f32; 9]); OTHERS],
        next_other: usize,
        /// The handles of the objects each slot keeps, by what it keeps them as, found while the
        /// world's stamp was `stamp`: handles name the same objects until it changes.
        kept: Vec<Vec<(i32, i32)>>,
        stamp: i64,
    }

    #[cfg(target_arch = "wasm32")]
    static FRAME: std::sync::Mutex<Frame> = std::sync::Mutex::new(Frame {
        data: Vec::new(),
        count: 0,
        current: None,
        many: false,
        time: None,
        properties: Vec::new(),
        due: Vec::new(),
        host: None,
        others: [(0, [0.0; 9]); OTHERS],
        next_other: 0,
        kept: Vec::new(),
        stamp: 0,
    });

    #[cfg(target_arch = "wasm32")]
    thread_local! {
        /// The slot of the item a [`crate::Many`] gave out last, while its entries are out.
        static ITEM: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    }

    #[cfg(target_arch = "wasm32")]
    fn frame() -> std::sync::MutexGuard<'static, Frame> {
        FRAME.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The object the calls are about: the selected one, or a [`crate::Many`]'s item.
    #[cfg(target_arch = "wasm32")]
    fn current(frame: &Frame) -> Option<usize> {
        if frame.many { ITEM.with(std::cell::Cell::get) } else { frame.current }
    }

    #[cfg(target_arch = "wasm32")]
    fn flags(frame: &Frame, slot: usize) -> u32 {
        frame.data.get(slot).map_or(0, |e| e.flags)
    }

    #[cfg(target_arch = "wasm32")]
    fn set_flags(frame: &mut Frame, slot: usize, change: impl FnOnce(u32) -> u32) {
        if let Some(entry) = frame.data.get_mut(slot) {
            entry.flags = change(entry.flags);
        }
    }

    /// `slot`'s script is to read its properties again; what was kept of them is gone.
    #[cfg(target_arch = "wasm32")]
    fn make_due(frame: &mut Frame, slot: usize) {
        if frame.due.len() <= slot {
            frame.due.resize(slot + 1, false);
        }
        frame.due[slot] = true;
        if let Some(kept) = frame.properties.get_mut(slot) {
            kept.clear();
        }
    }

    /// Reads every object's entry before an update of all.
    pub fn begin() {
        #[cfg(target_arch = "wasm32")]
        {
            let mut frame = frame();
            loop {
                let room = frame.data.len();
                let count = usize::try_from(crate::abi::frame_get(&mut frame.data)).unwrap_or(0);
                if count <= room {
                    frame.count = count;
                    break;
                }
                frame.data.resize(count, Entry::EMPTY);
            }
            if frame.properties.len() < frame.count {
                let count = frame.count;
                frame.properties.resize_with(count, Vec::new);
            }
            frame.time = None;
            frame.current = None;
            frame.host = None;
            frame.others = [(0, [0.0; 9]); OTHERS];
            // Handles found under another structure of the world may name other objects now.
            let stamp = crate::abi::world_stamp();
            if stamp != frame.stamp {
                frame.stamp = stamp;
                frame.kept.iter_mut().for_each(Vec::clear);
            }
            if frame.kept.len() < frame.count {
                let count = frame.count;
                frame.kept.resize_with(count, Vec::new);
            }
            // Whose properties changed: their scripts read them before they run.
            for slot in 0..frame.count {
                if frame.data[slot].flags & PROPERTIES != 0 {
                    frame.data[slot].flags &= !PROPERTIES;
                    make_due(&mut frame, slot);
                }
            }
        }
    }

    /// Writes back the transforms the update of all changed.
    pub fn end() {
        #[cfg(target_arch = "wasm32")]
        {
            let mut frame = frame();
            let count = frame.count;
            crate::abi::frame_set(&frame.data[..count]);
            frame.count = 0;
            frame.current = None;
            frame.host = None;
        }
    }

    /// Makes `slot` the object the next calls are about; false when it does not run (its object
    /// stopped or went).
    #[cfg(target_arch = "wasm32")]
    pub fn select(slot: i32) -> bool {
        let Ok(at) = usize::try_from(slot) else { return false };
        {
            let mut frame = frame();
            if at < frame.count {
                if flags(&frame, at) & RUNNING == 0 {
                    return false;
                }
                // The host selects it only when one of its calls needs it (`sync`); the frame says
                // which object it is, for an error.
                if let Some(before) = frame.current {
                    set_flags(&mut frame, before, |f| f & !CURRENT);
                }
                set_flags(&mut frame, at, |f| f | CURRENT);
                frame.current = Some(at);
                return true;
            }
            frame.current = None;
        }
        let selected = crate::abi::slot_select(slot);
        let mut frame = frame();
        frame.host = (selected != 0).then_some(at);
        if selected == 2 {
            make_due(&mut frame, at);
        }
        selected != 0
    }

    /// Whether `slot`'s script is to read its properties before it runs (once: it is not due after).
    pub fn take_due(slot: usize) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            frame().due.get_mut(slot).is_some_and(std::mem::take)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = slot;
            false
        }
    }

    /// The running slots whose script is to read its properties, in order; none is due after.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn take_all_due(into: &mut Vec<usize>) {
        let mut frame = frame();
        let count = frame.count;
        let Frame { due, data, .. } = &mut *frame;
        for (slot, due) in due.iter_mut().enumerate().filter(|(_, d)| **d) {
            if slot < count && data[slot].flags & RUNNING == 0 {
                continue;
            }
            *due = false;
            into.push(slot);
        }
    }

    /// Before a call to the host: the object the calls are about is the one the host has selected.
    pub(crate) fn sync() {
        #[cfg(target_arch = "wasm32")]
        {
            let mut frame = frame();
            let Some(current) = current(&frame) else { return };
            if frame.host == Some(current) {
                return;
            }
            frame.host = Some(current);
            drop(frame);
            if crate::abi::slot_select(current as i32) == 2 {
                make_due(&mut self::frame(), current);
            }
        }
    }

    /// A new object came to the module, in `slot`: it starts with no properties read.
    pub fn attached(slot: usize) {
        #[cfg(target_arch = "wasm32")]
        {
            let mut frame = frame();
            make_due(&mut frame, slot);
            if let Some(kept) = frame.kept.get_mut(slot) {
                kept.clear();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = slot;
    }

    /// The frame's entries, for a [`crate::Many`] to hand out its items from; none outside an update
    /// of all. The calls are then about the item given out last ([`item`]).
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn take_entries() -> Option<Vec<Entry>> {
        let mut frame = frame();
        if frame.count == 0 || frame.many {
            return None;
        }
        if let Some(before) = frame.current.take() {
            set_flags(&mut frame, before, |f| f & !CURRENT);
        }
        frame.many = true;
        ITEM.with(|item| item.set(None));
        let count = frame.count;
        let mut entries = std::mem::take(&mut frame.data);
        entries.truncate(count);
        Some(entries)
    }

    /// The entries a [`crate::Many`] took, back in the frame.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn give_back(mut entries: Vec<Entry>) {
        for entry in &mut entries {
            entry.flags &= !CURRENT;
        }
        let mut frame = frame();
        frame.data = entries;
        frame.many = false;
        ITEM.with(|item| item.set(None));
    }

    /// A [`crate::Many`] gave out `slot`'s item: the calls are about its object now.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn item(slot: usize) {
        ITEM.with(|item| item.set(Some(slot)));
    }

    /// The current object's handle from the frame, during an update of all.
    pub(crate) fn own_handle() -> Option<i32> {
        #[cfg(target_arch = "wasm32")]
        {
            let frame = frame();
            let handle = flags(&frame, current(&frame)?) >> HANDLE_SHIFT;
            (handle != 0).then_some(handle as i32)
        }
        #[cfg(not(target_arch = "wasm32"))]
        None
    }

    /// The handle of the object the current object keeps as `reference`: as found since the world's
    /// structure last changed during an update of all, else `read`.
    pub(crate) fn kept_object(reference: i32, read: impl FnOnce() -> i32) -> i32 {
        #[cfg(target_arch = "wasm32")]
        {
            let frame = frame();
            let Some(slot) = current(&frame) else {
                drop(frame);
                return read();
            };
            if let Some((_, handle)) = frame.kept.get(slot).and_then(|kept| kept.iter().find(|(r, _)| *r == reference)) {
                return *handle;
            }
            drop(frame);
            let handle = read();
            if let Some(kept) = self::frame().kept.get_mut(slot) {
                kept.push((reference, handle));
            }
            handle
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = reference;
            read()
        }
    }

    /// Another object's transform: as read earlier in this update of all, else `read`. The current
    /// object's own, asked by its handle, is the frame's.
    pub(crate) fn other_transform(handle: i32, read: impl FnOnce() -> [f32; 9]) -> [f32; 9] {
        #[cfg(target_arch = "wasm32")]
        {
            let frame = frame();
            let Some(slot) = current(&frame).filter(|_| handle > 0) else {
                drop(frame);
                return read();
            };
            if flags(&frame, slot) >> HANDLE_SHIFT == handle as u32 {
                drop(frame);
                return transform().unwrap_or_else(read);
            }
            if let Some((_, values)) = frame.others.iter().find(|(h, _)| *h == handle) {
                return *values;
            }
            drop(frame);
            let values = read();
            let mut frame = self::frame();
            let at = frame.next_other;
            frame.others[at] = (handle, values);
            frame.next_other = (at + 1) % OTHERS;
            values
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = handle;
            read()
        }
    }

    /// This module set another object's transform: what it read of others is read again.
    pub(crate) fn forget_others() {
        #[cfg(target_arch = "wasm32")]
        {
            frame().others = [(0, [0.0; 9]); OTHERS];
        }
    }

    /// The current object's transform from the frame, during an update of all.
    pub(crate) fn transform() -> Option<[f32; 9]> {
        #[cfg(target_arch = "wasm32")]
        {
            let frame = frame();
            Some(frame.data.get(current(&frame)?)?.transform.values())
        }
        #[cfg(not(target_arch = "wasm32"))]
        None
    }

    /// Sets the current object's transform in the frame, during an update of all; false outside one
    /// (the host gets it then).
    pub(crate) fn set_transform(values: &[f32; 9]) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let mut frame = frame();
            let Some(slot) = current(&frame) else { return false };
            let Some(entry) = frame.data.get_mut(slot) else { return false };
            entry.transform = crate::Transform::from_values(values);
            entry.flags |= CHANGED;
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = values;
            false
        }
    }

    /// A number property of the current object: as last read during an update of all, else `read`.
    pub(crate) fn property(name: &str, read: impl FnOnce() -> f32) -> f32 {
        #[cfg(target_arch = "wasm32")]
        {
            let frame = frame();
            let Some(slot) = current(&frame) else {
                drop(frame);
                return read();
            };
            if let Some((_, value)) = frame.properties.get(slot).and_then(|kept| kept.iter().find(|(n, _)| n == name)) {
                return *value;
            }
            drop(frame);
            let value = read();
            if let Some(kept) = self::frame().properties.get_mut(slot) {
                kept.push((name.to_owned(), value));
            }
            value
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = name;
            read()
        }
    }

    /// The current object's script set a property itself: read them again, and its script reads
    /// them before it runs again.
    pub(crate) fn forget_properties() {
        #[cfg(target_arch = "wasm32")]
        {
            let mut frame = frame();
            if let Some(slot) = current(&frame) {
                make_due(&mut frame, slot);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        OWN_SET.with(|set| set.set(true));
    }

    #[cfg(not(target_arch = "wasm32"))]
    thread_local! {
        /// A native script set one of its own properties during the call that runs.
        static OWN_SET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Whether the native script that ran set one of its own properties (once: not after).
    pub(crate) fn take_own_set() -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return OWN_SET.with(|set| set.replace(false));
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// The play time, read once per update of all.
    pub(crate) fn time(read: impl FnOnce() -> f64) -> f64 {
        #[cfg(target_arch = "wasm32")]
        {
            let frame = frame();
            if frame.count == 0 {
                drop(frame);
                return read();
            }
            if let Some(time) = frame.time {
                return time;
            }
            drop(frame);
            let time = read();
            self::frame().time = Some(time);
            time
        }
        #[cfg(not(target_arch = "wasm32"))]
        read()
    }
}

/// The `bayleaf_describe` text for `properties` (used by [`script!`]).
#[doc(hidden)]
pub fn describe(properties: &[Property], menu: &str, inspector: &[Layout], events: &[Event], alone: bool) -> String {
    let number = |v: f32| if v.is_finite() { v } else { 0.0 };
    let three = |v: [f32; 3]| format!("[{:?}, {:?}, {:?}]", number(v[0]), number(v[1]), number(v[2]));
    let entries: Vec<String> = properties
        .iter()
        .map(|property| {
            let (name, default, ty) = match property {
                Property::Number(name, v) => (name, format!("{:?}", number(*v)), "number"),
                Property::Whole(name, v) => (name, v.to_string(), "whole"),
                Property::Flag(name, v) => (name, v.to_string(), "bool"),
                Property::Vector(name, v) => (name, three(*v), "vector"),
                Property::Color(name, v) => (name, three(v.map(|c| c.clamp(0.0, 1.0))), "color"),
                Property::Text(name, v) => (name, format!("\"{}\"", escape(v)), "text"),
                Property::Object(name) => (name, "\"\"".to_owned(), "object"),
                Property::Prefab(name) => (name, "\"\"".to_owned(), "prefab"),
                Property::Sound(name) => (name, "\"\"".to_owned(), "sound"),
                Property::Material(name) => (name, "\"\"".to_owned(), "material"),
                Property::Data(name) => (name, "\"\"".to_owned(), "data"),
            };
            format!("[\"{}\", {default}, \"{ty}\"]", escape(name))
        })
        .collect();
    let menu = if menu.is_empty() { String::new() } else { format!(", \"menu\": \"{}\"", escape(menu)) };
    let inspector =
        if inspector.is_empty() { String::new() } else { format!(", \"inspector\": [{}]", inspector.iter().map(Layout::json).collect::<Vec<_>>().join(", ")) };
    let events = if events.is_empty() {
        String::new()
    } else {
        let listed: Vec<String> = events
            .iter()
            .map(|e| {
                let values: Vec<String> = e.values.iter().map(|(name, kind)| format!("\"{}:{}\"", escape(name), kind.code())).collect();
                format!("{{\"name\": \"{}\", \"params\": [{}]}}", escape(e.name), values.join(", "))
            })
            .collect();
        format!(", \"events\": [{}]", listed.join(", "))
    };
    let alone = if alone { ", \"alone\": true" } else { "" };
    format!("{{\"properties\": [{}]{menu}{inspector}{events}{alone}}}", entries.join(", "))
}

/// Text inside a JSON string: quotes and backslashes escaped, control characters left out.
fn escape(text: &str) -> String {
    text.chars()
        .flat_map(|c| match c {
            '"' | '\\' => vec!['\\', c],
            c if c.is_control() => vec![],
            c => vec![c],
        })
        .collect()
}

/// Packs a string's address and length as `(ptr << 32) | len` (used by [`script!`]).
#[doc(hidden)]
pub fn pack(text: &str) -> u64 {
    ((text.as_ptr() as usize as u64) << 32) | (text.len() as u64 & 0xFFFF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::{Property, Transform, property};

    #[test]
    fn descriptions_are_json_the_host_can_read() {
        let text = super::describe(&[Property::Number("speed", 90.0), Property::Text("odd \"name\"", "a\\b"), Property::Object("target")], "", &[], &[], false);
        assert_eq!(text, r#"{"properties": [["speed", 90.0, "number"], ["odd \"name\"", "a\\b", "text"], ["target", "", "object"]]}"#);
        let text = super::describe(&[], "Light/\"Flicker\"", &[], &[], false);
        assert_eq!(text, r#"{"properties": [], "menu": "Light/\"Flicker\""}"#);
        let events = [super::Event { name: "Died", values: &[("by", super::ValueKind::Object), ("amount", super::ValueKind::Number)] }];
        let text = super::describe(&[], "", &[], &events, false);
        assert_eq!(text, r#"{"properties": [], "events": [{"name": "Died", "params": ["by:object", "amount:number"]}]}"#, "events as visual scripts list them");
        assert_eq!(super::describe(&[], "", &[], &[], true), r#"{"properties": [], "alone": true}"#, "a script that runs alone says so");
        let hurt = [super::Function { name: "hurt", inputs: &[("amount", super::ValueKind::Number)], outputs: &[], invoke: true, tree: false }];
        let text = super::with_callable(super::describe(&[], "", &[], &[], false), "Mover", &hurt);
        assert_eq!(
            text,
            r#"{"properties": [], "base": "Mover", "functions": [{"name": "hurt", "inputs": ["amount:number"], "outputs": [], "invoke": true, "tree": false}]}"#,
            "a base and functions as the host reads them"
        );
    }

    /// The same cases as the engine's own filling (`bayleaf_scene::text::fill`), so a text reads
    /// the same in a script as in an interface.
    #[test]
    fn game_text_placeholders_fill_as_the_engine_fills_them() {
        let values = [("score", "12")];
        assert_eq!(super::fill_text("Score: {score}!", &values), "Score: 12!");
        assert_eq!(super::fill_text("{other} and {score}", &values), "{other} and 12", "an unknown name stays as written");
        assert_eq!(super::fill_text("{{score}} {", &values), "{score} {", "doubled braces are braces");
    }

    /// A host that stops the script at its first call, as it does for a key or a language code
    /// longer than any it holds.
    struct Stopping(Vec<String>);

    impl crate::native::Bridge for Stopping {
        fn call(&mut self, name: &str, _: &[crate::native::Value]) -> Option<crate::native::Value> {
            self.0.push(name.to_owned());
            None
        }
        fn read(&mut self, _: u32, _: &mut [u8]) -> bool {
            true
        }
        fn write(&mut self, _: u32, _: &[u8]) -> bool {
            true
        }
    }

    /// A key no table holds gives itself, and a language no project offers is refused, as their
    /// docs promise, without the host stopping the script.
    #[test]
    fn game_text_of_a_key_too_long_is_the_key_and_a_language_too_long_is_refused() {
        let mut host = Stopping(Vec::new());
        let key = "a".repeat(129);
        let (text, set) = crate::native::with_bridge(&mut host, || (super::game_text(&key), super::set_language(&"x".repeat(36))));
        assert_eq!((text, set), (key, false));
        assert!(!host.0.iter().any(|name| name == "text_get" || name == "language_set"), "the host is not asked: {:?}", host.0);
    }

    #[test]
    fn missing_properties_are_none_off_the_host() {
        assert_eq!(property("speed"), None);
    }

    #[test]
    fn transform_round_trips_through_the_flat_layout() {
        let t = Transform::get();
        assert_eq!(t.scale, [1.0; 3]);
        t.set();
    }
}
