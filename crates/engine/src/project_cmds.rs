//! Projects: a folder with a `.bproject` file. Paths in the project's scenes (script modules,
//! materials) start at that folder, so scenes can live in subfolders. `project.new` makes a new
//! project folder with a small starting point to build on.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// `format` of project files.
pub const PROJECT_FORMAT: &str = "bayleaf.project";
/// File extension of project files.
pub const PROJECT_EXTENSION: &str = "bproject";
/// Version 2 added `settings`; version 3 moved the input actions into an Input Map asset
/// (`settings.input.map`); version 4 added the editor preferences (`settings.editor`); version 5 added the game's icon
/// (`settings.game.icon`); version 6 the script mode per platform (`settings.game.scriptModes`); version 7 the
/// shadow quality (`settings.graphics`); version 8 the post-processing effects games may use
/// (`settings.graphics.effects`); version 9 multisampling on or off (`settings.graphics.multisampling`);
/// version 10 scripts on several threads (`settings.game.scriptThreads`); version 11 the modules the
/// project uses (`modules`, see `crate::modules`); version 12 the drawing modules (`render3d`,
/// `render2d`), which a version 11 list gains, as both drew before; version 13 multisampling as a
/// sample count (1, 2, 4 or 8), where on was 4 and off 1; version 14 how long a script's call may
/// run (`settings.game.scriptFuel`); version 15 what files brought in start with (`settings.import`);
/// version 16 the layers and which meet which (`settings.layers`); version 17 the scene an exported
/// game starts with and the scenes it takes along (`settings.game.startScene`, `settings.game.scenes`);
/// version 18 the content packs and the files tagged with them (`packs`, see `crate::packs`);
/// version 19 the game's languages for its text tables (`settings.text`); version 20 the basic
/// shapes as model files the project holds (`shapes/Cube.glb`, `Sphere.glb`, `Plane.glb`,
/// `Quad.glb`), which meshes name as their models; version 21 the Project panel's folder colours
/// and badges (`folders`, see `crate::folder_styles`); version 22 the sound groups, their volumes,
/// effects and ducking (`settings.sound`, see `crate::sound_groups`; older projects have Master
/// with Music, Effects and Voices in it); version 23 the pictures and sounds read in place of others
/// per language (`settings.text.files`, see `crate::language_files`); version 24 the game's fonts:
/// the one its text draws in and one for each language that needs its own (`settings.text.font`,
/// `settings.text.fonts`); version 25 the project's plugins, each with its folder, whether it is on,
/// how it runs in the editor and what it was granted (`plugins`, see `crate::plugins`); version 26
/// a plugin granted writing the project's files (`writeProjectFiles`); version 27 Scene Reflections
/// turned off or drawn at another size (`settings.graphics.sceneReflections` and
/// `sceneReflectionSize`, each written only when not as it starts); version 28 how much memory the
/// playing game keeps of images, models and sounds no longer used (`settings.game.memory`); version
/// 29 a plugin granted the network, with the hosts its requests may go to (`network`, `hosts`);
/// version 30 where files several packs hold go (`packs.sharedFiles`) and each pack's version
/// (`packs.list[].version`, `packs.baseVersion`), written only when not as they start; version 31
/// Object Reflections turned off or drawn at another size (`settings.graphics.objectReflections`
/// and `objectReflectionSize`, each written only when not as it starts).
/// Older files still open; opening one moves its actions and writes the shapes' files it lacks.
pub(crate) const PROJECT_VERSION: u32 = 31;
/// The first project version whose projects hold the basic shapes' files.
const SHAPES_SINCE: u32 = 20;
/// The modules a list written before they existed gains, as what they hold was always on then:
/// the drawing paths, before version 12.
const MODULES_SINCE: &[(u32, &[&str])] = &[(12, &["render3d", "render2d"])];

/// A project file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectFile {
    pub format: String,
    pub version: u32,
    pub name: String,
    /// The scene the project opens with, relative to the project folder.
    pub main_scene: String,
    #[serde(default)]
    pub settings: ProjectSettings,
    /// The modules the project uses, by id (`crate::modules`); `None` (files before version 11) for
    /// every module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modules: Option<Vec<String>>,
    /// The project's content packs and the files tagged with them (`crate::packs`).
    #[serde(default, skip_serializing_if = "crate::packs::Packs::is_empty")]
    pub packs: crate::packs::Packs,
    /// How the Project panel draws the project's folders: a colour and a corner badge, by folder
    /// path relative to the project folder (`crate::folder_styles`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub folders: crate::folder_styles::FolderStyles,
    /// The project's plugins (`crate::plugins`), in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<crate::plugins::Entry>,
}

/// Settings for the whole project. Play mode reads them when it starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectSettings {
    #[serde(default)]
    pub physics: PhysicsSettings,
    #[serde(default)]
    pub input: InputSettings,
    #[serde(default)]
    pub editor: EditorSettings,
    #[serde(default)]
    pub game: GameSettings,
    #[serde(default)]
    pub graphics: GraphicsSettings,
    /// What images, models and sounds brought into the project start with.
    #[serde(default)]
    pub import: bayleaf_render::assets::import::ImportDefaults,
    /// The project's layers and which meet which.
    #[serde(default)]
    pub layers: crate::layers::LayerSettings,
    /// The languages the game's text tables are written in (`crate::game_text`).
    #[serde(default)]
    pub text: TextSettings,
    /// The groups sounds play into (`crate::sound_groups`).
    #[serde(default)]
    pub sound: crate::sound_groups::SoundSettings,
}

/// The game's languages: the ones its text tables are written in, and the one a key without text in
/// the player's language falls back to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextSettings {
    /// Language codes (`en`, `pl`, `pt-BR`), in the order the editor shows them; at least one.
    pub languages: Vec<String>,
    /// One of `languages`.
    pub default_language: String,
    /// The font file (`.ttf`, `.otf`, relative to the project folder) game text draws in when an
    /// interface style or Text Label names none; empty for the built-in face.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// A font for each language that needs its own (a CJK face for `ja`, `ko` or `zh`), by
    /// language code: used in place of `font` while the game plays in that language, and to draw
    /// the language's name in a language menu.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub fonts: std::collections::BTreeMap<String, String>,
    /// Pictures and sounds read in place of others in some languages (`crate::language_files`): by
    /// file, its stand-in per language, paths relative to the project folder.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub files: crate::language_files::LanguageFiles,
}

impl Default for TextSettings {
    fn default() -> Self {
        Self {
            languages: vec!["en".to_owned()],
            default_language: "en".to_owned(),
            font: String::new(),
            fonts: Default::default(),
            files: crate::language_files::LanguageFiles::new(),
        }
    }
}

impl TextSettings {
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.languages.is_empty() {
            return Err("the game has at least one language".to_owned());
        }
        bayleaf_scene::text::check_languages(&self.languages)?;
        if !self.languages.contains(&self.default_language) {
            return Err(format!("the default language {:?} is not one of the languages", self.default_language));
        }
        check_font("font", &self.font)?;
        for (language, font) in &self.fonts {
            if !self.languages.contains(language) {
                return Err(format!("fonts: {language:?} is not one of the languages"));
            }
            check_font(&format!("fonts.{language}"), font)?;
        }
        crate::language_files::check(&self.files).map_err(|e| format!("files: {e}"))
    }

    /// The font game text draws in while the game plays in `language`: the language's own, else
    /// the game's; `None` for the built-in face.
    pub fn font_for(&self, language: &str) -> Option<&str> {
        let own = self.fonts.iter().find(|(code, _)| code.eq_ignore_ascii_case(language)).map(|(_, font)| font.as_str());
        own.or_else(|| self.fonts.iter().find(|(code, _)| code.eq_ignore_ascii_case(bayleaf_scene::text::primary(language))).map(|(_, f)| f.as_str()))
            .filter(|f| !f.is_empty())
            .or_else(|| Some(self.font.as_str()).filter(|f| !f.is_empty()))
    }
}

/// A font setting: empty, or a relative path to a `.ttf` or `.otf` file inside the project.
fn check_font(field: &str, path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    let named = std::path::Path::new(path);
    // Relative on every system: no drive, no root, no step up.
    let inside = !path.contains(':') && !path.starts_with(['/', '\\']) && !path.split(['/', '\\']).any(|part| part == "..") && named.is_relative();
    if path.len() > 512 || !inside || !bayleaf_render::assets::font::is_font(named) {
        return Err(format!("{field}: a font is a .ttf or .otf file inside the project, named relative to it"));
    }
    Ok(())
}

/// How the editor and the game draw every scene of the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GraphicsSettings {
    /// Texels per side of each shadow map: 512, 1024, 2048 or 4096.
    #[serde(default = "default_shadow_resolution")]
    pub shadow_resolution: u32,
    /// How many maps a sun's shadow is split into by distance from the camera in a large scene, 1 to 4.
    #[serde(default = "default_shadow_cascades")]
    pub shadow_cascades: u32,
    /// How far from the camera a sun's shadow reaches, in world units; 0 for the whole scene.
    #[serde(default)]
    pub shadow_distance: f32,
    /// How many lights cast shadows at once, 1 to 4.
    #[serde(default = "default_shadow_lights")]
    pub shadow_lights: u32,
    /// The post-processing effects scenes may use at all.
    #[serde(default)]
    pub effects: EffectsAllowed,
    /// Multisampling: samples drawn for each pixel's edges, one of [`bayleaf_render::SAMPLE_COUNTS`]
    /// (more is smoother and takes more GPU memory and time); 1 is off. Files before version 13 say
    /// `true` (4) or `false` (1).
    #[serde(default = "default_samples", deserialize_with = "samples_or_switch")]
    pub multisampling: u32,
    /// Hide Covered Shapes: shapes hidden behind large solid ones are left out of the picture (they
    /// still cast shadows); on unless turned off. Written only when off, so projects that keep it on
    /// read in earlier versions.
    #[serde(default = "yes", skip_serializing_if = "is_on")]
    pub hide_covered: bool,
    /// Scene Reflections: shiny surfaces no Reflection Volume covers reflect one picture of the whole
    /// scene, drawn again when the scene changes; off, they reflect only the sky. On unless turned
    /// off; written only when off (project version 27).
    #[serde(default = "yes", skip_serializing_if = "is_on")]
    pub scene_reflections: bool,
    /// Pixels along each side of Scene Reflections' six pictures, one of
    /// [`bayleaf_render::SCENE_REFLECTION_SIZES`]; written only when not
    /// [`bayleaf_render::DEFAULT_SCENE_REFLECTION_SIZE`] (project version 27).
    #[serde(default = "default_scene_reflection_size", skip_serializing_if = "is_default_scene_reflection_size")]
    pub scene_reflection_size: u32,
    /// Object Reflections: the shiny objects the camera sees best (up to
    /// [`bayleaf_render::MAX_OBJECT_REFLECTIONS`], outside Reflection Volumes) reflect pictures
    /// drawn from their own middle, which show what stands beside them at its true place and size;
    /// off, they reflect Scene Reflections. On unless turned off; written only when off (project
    /// version 31).
    #[serde(default = "yes", skip_serializing_if = "is_on")]
    pub object_reflections: bool,
    /// Pixels along each side of each object's six pictures, one of
    /// [`bayleaf_render::OBJECT_REFLECTION_SIZES`]; written only when not
    /// [`bayleaf_render::DEFAULT_OBJECT_REFLECTION_SIZE`] (project version 31).
    #[serde(default = "default_object_reflection_size", skip_serializing_if = "is_default_object_reflection_size")]
    pub object_reflection_size: u32,
}

fn default_object_reflection_size() -> u32 {
    bayleaf_render::DEFAULT_OBJECT_REFLECTION_SIZE
}

fn is_default_object_reflection_size(size: &u32) -> bool {
    *size == bayleaf_render::DEFAULT_OBJECT_REFLECTION_SIZE
}

fn default_scene_reflection_size() -> u32 {
    bayleaf_render::DEFAULT_SCENE_REFLECTION_SIZE
}

fn is_default_scene_reflection_size(size: &u32) -> bool {
    *size == bayleaf_render::DEFAULT_SCENE_REFLECTION_SIZE
}

fn is_on(value: &bool) -> bool {
    *value
}

fn default_samples() -> u32 {
    bayleaf_render::DEFAULT_SAMPLES
}

/// A sample count, or the on/off switch files had before version 13.
fn samples_or_switch<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Samples {
        Count(u32),
        Switch(bool),
    }
    Ok(match Samples::deserialize(deserializer)? {
        Samples::Count(count) => count,
        Samples::Switch(on) => {
            if on {
                bayleaf_render::DEFAULT_SAMPLES
            } else {
                1
            }
        }
    })
}

/// The post-processing effects a project lets its scenes use; each on unless turned off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EffectsAllowed {
    #[serde(default = "yes")]
    pub tone_mapping: bool,
    #[serde(default = "yes")]
    pub bloom: bool,
    #[serde(default = "yes")]
    pub color: bool,
    #[serde(default = "yes")]
    pub vignette: bool,
    #[serde(default = "yes")]
    pub depth_fog: bool,
    #[serde(default = "yes")]
    pub occlusion: bool,
    #[serde(default = "yes")]
    pub antialiasing: bool,
    /// Screen reflections (projects written before them read as on).
    #[serde(default = "yes")]
    pub reflections: bool,
}

impl Default for EffectsAllowed {
    fn default() -> Self {
        Self { tone_mapping: true, bloom: true, color: true, vignette: true, depth_fog: true, occlusion: true, antialiasing: true, reflections: true }
    }
}

impl EffectsAllowed {
    /// As the renderer takes them.
    pub fn render(&self) -> bayleaf_render::EffectsAllowed {
        bayleaf_render::EffectsAllowed {
            tone_mapping: self.tone_mapping,
            bloom: self.bloom,
            color: self.color,
            vignette: self.vignette,
            depth_fog: self.depth_fog,
            occlusion: self.occlusion,
            antialiasing: self.antialiasing,
            reflections: self.reflections,
        }
    }
}

/// The shadow-map sizes on offer.
pub const SHADOW_RESOLUTIONS: [u32; 4] = [512, 1024, 2048, 4096];
/// Largest shadow distance, in world units.
pub const MAX_SHADOW_DISTANCE: f32 = 100_000.0;

fn default_shadow_resolution() -> u32 {
    bayleaf_render::ShadowSettings::DEFAULT.resolution
}

fn default_shadow_cascades() -> u32 {
    bayleaf_render::ShadowSettings::DEFAULT.cascades
}

fn default_shadow_lights() -> u32 {
    bayleaf_render::ShadowSettings::DEFAULT.lights
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        let shadows = bayleaf_render::ShadowSettings::DEFAULT;
        Self {
            shadow_resolution: shadows.resolution,
            shadow_cascades: shadows.cascades,
            shadow_distance: shadows.reach,
            shadow_lights: shadows.lights,
            effects: EffectsAllowed::default(),
            multisampling: bayleaf_render::DEFAULT_SAMPLES,
            hide_covered: true,
            scene_reflections: true,
            scene_reflection_size: bayleaf_render::DEFAULT_SCENE_REFLECTION_SIZE,
            object_reflections: true,
            object_reflection_size: bayleaf_render::DEFAULT_OBJECT_REFLECTION_SIZE,
        }
    }
}

impl GraphicsSettings {
    /// The shadows the renderer draws for these settings.
    /// Samples per pixel the views ask to draw with; a GPU without that many draws the most it has
    /// below it ([`bayleaf_render::usable_samples`]).
    pub fn samples(&self) -> u32 {
        self.multisampling
    }

    /// Gives `frame` the project's Scene Reflections and Object Reflections: whether they are
    /// drawn, and at what size.
    pub fn reflect_scene(&self, frame: &mut bayleaf_render::Frame) {
        frame.scene_reflections = self.scene_reflections;
        frame.scene_reflection_size = self.scene_reflection_size;
        frame.object_reflections = self.object_reflections;
        frame.object_reflection_size = self.object_reflection_size;
    }

    pub fn shadows(&self) -> bayleaf_render::ShadowSettings {
        bayleaf_render::ShadowSettings {
            resolution: self.shadow_resolution,
            cascades: self.shadow_cascades,
            reach: self.shadow_distance,
            lights: self.shadow_lights,
        }
        .clamped()
    }

    fn check(&self) -> Result<(), CommandError> {
        if !SHADOW_RESOLUTIONS.contains(&self.shadow_resolution) {
            return Err(CommandError::BadParams("graphics.shadowResolution must be 512, 1024, 2048 or 4096".to_owned()));
        }
        if !(1..=4).contains(&self.shadow_cascades) {
            return Err(CommandError::BadParams("graphics.shadowCascades must be between 1 and 4".to_owned()));
        }
        if !(self.shadow_distance.is_finite() && (0.0..=MAX_SHADOW_DISTANCE).contains(&self.shadow_distance)) {
            return Err(CommandError::BadParams(format!("graphics.shadowDistance must be between 0 and {MAX_SHADOW_DISTANCE}")));
        }
        if !(1..=4).contains(&self.shadow_lights) {
            return Err(CommandError::BadParams("graphics.shadowLights must be between 1 and 4".to_owned()));
        }
        if !bayleaf_render::SCENE_REFLECTION_SIZES.contains(&self.scene_reflection_size) {
            return Err(CommandError::BadParams("graphics.sceneReflectionSize must be 128, 256, 512 or 1024".to_owned()));
        }
        if !bayleaf_render::OBJECT_REFLECTION_SIZES.contains(&self.object_reflection_size) {
            return Err(CommandError::BadParams("graphics.objectReflectionSize must be 128, 256 or 512".to_owned()));
        }
        if !bayleaf_render::SAMPLE_COUNTS.contains(&self.multisampling) {
            return Err(CommandError::BadParams("graphics.multisampling must be 1 (off), 2, 4 or 8".to_owned()));
        }
        Ok(())
    }
}

/// How the exported game shows itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GameSettings {
    /// A PNG image, relative to the project folder, for the game's window; empty for the engine's.
    #[serde(default)]
    pub icon: String,
    /// How exported games run their scripts, per platform; a platform not listed interprets them.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub script_modes: std::collections::BTreeMap<crate::export::Platform, crate::export::ScriptMode>,
    /// Play mode and the game run a step's script updates in stages, on several threads where it can
    /// (`ScriptHost::set_parallel`): scripts of different objects run at once, and each reads the
    /// game's state as the stage began. Off: every script in turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub script_threads: bool,
    /// How many WebAssembly instructions one call of a script may run before play mode and the game
    /// stop that script (`ScriptHost::set_fuel_per_call`), between
    /// [`bayleaf_script::MIN_FUEL_PER_CALL`] and [`bayleaf_script::MAX_FUEL_PER_CALL`]. Native scripts
    /// have no limit.
    #[serde(default = "default_fuel", skip_serializing_if = "is_default_fuel")]
    pub script_fuel: u64,
    /// The scene an exported game starts with, relative to the project folder; empty for the
    /// project's main scene (the one the editor opens).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub start_scene: String,
    /// The scenes an exported game takes along, relative to the project folder; `None` for every
    /// scene of the project. The start scene is always one of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenes: Option<Vec<String>>,
    /// How much of the files it has read the playing game keeps in memory once no longer used.
    #[serde(default, skip_serializing_if = "MemoryBudgets::is_none")]
    pub memory: MemoryBudgets,
}

/// The most megabytes a budget may be: a terabyte.
pub const MAX_BUDGET_MB: u32 = 1 << 20;

/// How many megabytes (MiB) of images, models and sounds the playing game keeps in memory; 0 keeps
/// all it has read. Above a budget the files used longest ago that nothing draws or plays are let
/// go, read again when next needed; a file whose pack is unloaded is let go whatever the budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemoryBudgets {
    #[serde(default)]
    pub images: u32,
    #[serde(default)]
    pub models: u32,
    #[serde(default)]
    pub sounds: u32,
}

impl MemoryBudgets {
    fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// A budget in bytes; 0 for none.
    pub fn bytes(megabytes: u32) -> u64 {
        u64::from(megabytes) << 20
    }

    fn check(&self) -> Result<(), CommandError> {
        if [self.images, self.models, self.sounds].iter().any(|mb| *mb > MAX_BUDGET_MB) {
            return Err(CommandError::BadParams(format!("game.memory budgets are at most {MAX_BUDGET_MB} megabytes (0 for no limit)")));
        }
        Ok(())
    }
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            icon: String::new(),
            script_modes: Default::default(),
            script_threads: false,
            script_fuel: default_fuel(),
            start_scene: String::new(),
            scenes: None,
            memory: MemoryBudgets::default(),
        }
    }
}

/// Most scenes `game.scenes` lists.
const MAX_GAME_SCENES: usize = 10_000;

/// Whether `path` is a scene file's path inside the project: relative, without `..`, ending in
/// `.bscene`.
fn scene_path(path: &str) -> bool {
    let relative = Path::new(path);
    path.len() <= 512
        && path.ends_with(&format!(".{}", bayleaf_scene::doc::EXTENSION))
        && relative.is_relative()
        && relative.components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

fn default_fuel() -> u64 {
    bayleaf_script::FUEL_PER_CALL
}

fn is_default_fuel(fuel: &u64) -> bool {
    *fuel == bayleaf_script::FUEL_PER_CALL
}

/// How the editor shows this project. Play mode does not read these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditorSettings {
    /// The Project panel shows file names without their extensions (the kind shows anyway).
    #[serde(default = "yes")]
    pub hide_extensions: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self { hide_extensions: true }
    }
}

fn yes() -> bool {
    true
}

/// The project's input: an Input Map asset, the one map set every script and Player Control read
/// (an object's own Input Map component comes first for that object).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputSettings {
    /// A `.binput` file, relative to the project folder; empty for none.
    #[serde(default)]
    pub map: String,
    /// Actions written in the project file before format 3. Opening the project moves them into
    /// an Input Map asset; until then play mode uses them as the map `Default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<ActionSetting>>,
}

/// An action as project files before format 3 kept it, with its bindings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActionSetting {
    pub name: String,
    pub bindings: Vec<String>,
}

/// The map old inline actions are moved into.
const LEGACY_MAP: &str = "Default";

impl InputSettings {
    /// Old inline actions as an Input Map asset: map `Default`, every action a value, as they read before.
    pub fn legacy_asset(&self) -> Option<crate::input_cmds::InputAsset> {
        let actions = self.actions.as_ref()?;
        let list = actions
            .iter()
            .map(|a| crate::input_cmds::InputAction { name: a.name.clone(), kind: bayleaf_script::actions::ActionKind::Value, bindings: a.bindings.clone() })
            .collect();
        let map = crate::input_cmds::InputMapDef { name: LEGACY_MAP.to_owned(), actions: list };
        Some(crate::input_cmds::InputAsset::new(LEGACY_MAP, vec![map]))
    }
}

/// Physics in play mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicsSettings {
    /// Off: Rigid Bodies and Colliders do nothing in play mode.
    pub enabled: bool,
    /// World units per second squared.
    pub gravity: [f32; 3],
    /// Single is faster; Double stays exact far from the world's centre (beyond about 10 km).
    #[serde(default)]
    pub precision: PhysicsPrecision,
}

/// How precisely physics counts positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PhysicsPrecision {
    #[default]
    Single,
    Double,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self { enabled: true, gravity: [0.0, -9.81, 0.0], precision: PhysicsPrecision::Single }
    }
}

/// Largest gravity along any axis.
pub const MAX_GRAVITY: f32 = 1000.0;

impl ProjectSettings {
    fn check(&self) -> Result<(), CommandError> {
        if !self.physics.gravity.iter().all(|g| g.is_finite() && g.abs() <= MAX_GRAVITY) {
            return Err(CommandError::BadParams(format!("gravity values must be finite and at most {MAX_GRAVITY} in size")));
        }
        self.import.validate().map_err(|e| CommandError::BadParams(format!("import: {e}")))?;
        self.layers.check().map_err(|e| CommandError::BadParams(format!("layers: {e}")))?;
        self.text.check().map_err(|e| CommandError::BadParams(format!("text: {e}")))?;
        self.sound.check().map_err(|e| CommandError::BadParams(format!("sound: {e}")))?;
        self.game.memory.check()?;
        let icon = &self.game.icon;
        if !(icon.is_empty() || (icon.len() <= 512 && icon.to_ascii_lowercase().ends_with(".png"))) {
            return Err(CommandError::BadParams("game.icon must be the path of a .png file".to_owned()));
        }
        if !(bayleaf_script::MIN_FUEL_PER_CALL..=bayleaf_script::MAX_FUEL_PER_CALL).contains(&self.game.script_fuel) {
            return Err(CommandError::BadParams(format!(
                "game.scriptFuel must be between {} and {} instructions",
                bayleaf_script::MIN_FUEL_PER_CALL,
                bayleaf_script::MAX_FUEL_PER_CALL
            )));
        }
        let start = &self.game.start_scene;
        if !(start.is_empty() || scene_path(start)) {
            return Err(CommandError::BadParams("game.startScene must be the path of a .bscene file inside the project".to_owned()));
        }
        if let Some(scenes) = &self.game.scenes
            && (scenes.len() > MAX_GAME_SCENES || !scenes.iter().all(|s| scene_path(s)))
        {
            return Err(CommandError::BadParams(format!("game.scenes must list at most {MAX_GAME_SCENES} paths of .bscene files inside the project")));
        }
        let map = &self.input.map;
        if !(map.is_empty() || (map.len() <= 512 && map.ends_with(&format!(".{}", crate::input_cmds::INPUT_EXTENSION)))) {
            return Err(CommandError::BadParams(format!("input.map must be the path of a .{} file", crate::input_cmds::INPUT_EXTENSION)));
        }
        self.graphics.check()
    }
}

/// The open project's settings, or the defaults for a scene outside any project (or an unreadable file).
pub fn settings_of(session: &Session) -> ProjectSettings {
    session.project_dir().and_then(project_file_in).and_then(|file| ProjectFile::read(&file).ok()).map(|p| p.settings).unwrap_or_default()
}

impl ProjectFile {
    pub(crate) fn read(path: &Path) -> Result<Self, CommandError> {
        let text =
            bayleaf_core::files::read_to_string(path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
        // A newer project may hold what this program cannot read: say so before reading the rest.
        #[derive(Deserialize)]
        struct Head {
            format: String,
            version: u32,
        }
        if let Ok(head) = serde_json::from_str::<Head>(&text)
            && head.format == PROJECT_FORMAT
            && head.version > PROJECT_VERSION
        {
            return Err(CommandError::Said(crate::msg!(
                "{path} is a version {version} Bayleaf project, newer than this program reads (up to version {project_version}); open it with a newer Bayleaf, or export the game again with a player built from the same engine as the editor",
                path = path.display(),
                version = head.version,
                project_version = PROJECT_VERSION
            )));
        }
        let file: ProjectFile =
            serde_json::from_str(&text).map_err(|e| CommandError::Said(crate::msg!("{path} is not a project file: {e}", path = path.display(), e = e)))?;
        if file.format != PROJECT_FORMAT || !(1..=PROJECT_VERSION).contains(&file.version) {
            return Err(CommandError::Said(crate::msg!(
                "{path} is not a version {project_version} Bayleaf project",
                path = path.display(),
                project_version = PROJECT_VERSION
            )));
        }
        file.packs.check().map_err(|e| CommandError::Said(crate::msg!("{path}: {e}", path = path.display(), e = e)))?;
        let mut file = file;
        file.folders = crate::folder_styles::kept(std::mem::take(&mut file.folders));
        if let Some(modules) = file.modules.as_mut() {
            for (since, added) in MODULES_SINCE {
                if file.version < *since {
                    modules.extend(added.iter().map(|m| (*m).to_owned()).filter(|m| !modules.contains(m)).collect::<Vec<_>>());
                }
            }
            // In the manifest's order, as the list is written.
            modules.sort_by_key(|id| crate::modules::MODULES.iter().position(|m| m.id == id).unwrap_or(usize::MAX));
        }
        Ok(file)
    }

    pub(crate) fn write(&self, path: &Path) -> Result<(), CommandError> {
        let text = serde_json::to_string_pretty(self).map_err(|e| CommandError::Failed(e.to_string()))?;
        std::fs::write(path, text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))
    }
}

/// `relative` (with `/` separators) inside `dir`, spelled with the platform's separators.
fn inside(dir: &Path, relative: &str) -> PathBuf {
    relative.split('/').filter(|part| !part.is_empty()).fold(dir.to_path_buf(), |path, part| path.join(part))
}

/// The project file in `dir`, if it has one.
pub fn project_file_in(dir: &Path) -> Option<PathBuf> {
    bayleaf_core::files::read_dir(dir).ok()?.into_iter().find(|p| bayleaf_core::files::is_file(p) && p.extension().is_some_and(|e| e == PROJECT_EXTENSION))
}

/// The project folder a scene file belongs to: the nearest folder above it with a project file.
pub fn project_dir_of(scene: &Path) -> Option<PathBuf> {
    scene.parent()?.ancestors().find(|dir| project_file_in(dir).is_some()).map(Path::to_path_buf)
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "project.new",
            label: "New Project…",
            menu: "File/New Project…",
            shortcut: "",
            params: "{path, name?, start?: id, modules?: [id], sample?: bool}: makes the folder `path` (it must not exist or be empty) with a starting scene, a material and a visual script, then opens the scene. start is a starting point (project.modules lists them: 3d, 2d, largeWorld, empty), which gives the first scene and the modules; modules are the modules the project uses (see project.modules), the starting point's or every module when not given; sample adds the starting point's small game in sample/ and opens its scene instead (3d, 2d and largeWorld have one)",
            prompt: Prompt::NewProject,
            mutates: Mutates::No,
            enabled: crate::not_playing,
            run: project_new,
        },
        CommandSpec {
            id: "project.open",
            label: "Open Project…",
            menu: "File/Open Project…",
            shortcut: "",
            params: "{path}: a .bproject file or its folder; opens the project's main scene",
            prompt: Prompt::OpenProject,
            mutates: Mutates::No,
            enabled: crate::not_playing,
            run: project_open,
        },
        CommandSpec {
            id: "project.info",
            label: "Project Info",
            menu: "",
            shortcut: "",
            params: "none; the open project's folder, name and main scene, or null",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: project_info,
        },
        CommandSpec {
            id: "project.settings",
            label: "Project Settings",
            menu: "",
            shortcut: "",
            params: "none; returns {project, settings}: the open project's settings (physics: {enabled, gravity, precision: \"single\" | \"double\"}, input: {map: the project's Input Map, a .binput file (see input.asset)}, layers: {names: {\"3\" to \"31\": name}, apart: [[a, b]] pairs of layers whose objects do not meet}, text: {languages: [code], defaultLanguage: code, files?: {file: {language: stand-in}}, font?: the font file game text draws in, fonts?: {code: font file}}: the languages of the game's text tables, the pictures and sounds read in place of others per language (see text.file.list), and the game's font and each language's own (see text.font.set)), or the defaults and project: false outside a project",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: project_settings,
        },
        CommandSpec {
            id: "project.settings.set",
            label: "Change Project Settings",
            menu: "",
            shortcut: "",
            params: "{settings}: the whole settings object, written to the project file; play mode uses it from its next start",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| {
                if s.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first; scenes outside a project use the default settings")) }
            },
            run: project_settings_set,
        },
    ]
}

fn project_settings(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = crate::parse(params)?;
    Ok(json!({ "project": session.project_dir().is_some(), "settings": settings_of(session) }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsParams {
    settings: ProjectSettings,
}

fn project_settings_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SettingsParams = crate::parse(params)?;
    p.settings.check()?;
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let file = project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    let path = session.allowed(&file, Access::Write)?;
    let mut project = ProjectFile::read(&path)?;
    project.settings = p.settings;
    project.version = PROJECT_VERSION;
    project.write(&path)?;
    Ok(json!({ "settings": project.settings }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewParams {
    path: PathBuf,
    #[serde(default)]
    name: Option<String>,
    /// The modules the project starts with; the starting point's, or every module when neither is given.
    #[serde(default)]
    modules: Option<Vec<String>>,
    /// The starting point (`modules::STARTS`): its modules and its first scene.
    #[serde(default)]
    start: Option<String>,
    /// Adds the starting point's sample game and opens its scene.
    #[serde(default)]
    sample: bool,
}

fn project_new(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.no_prefab_open("opening a project")?;
    let p: NewParams = parse(params)?;
    let dir = session.allowed(&p.path, Access::Write)?;
    if dir.exists() && std::fs::read_dir(&dir).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(CommandError::Said(crate::msg!("{dir} already exists and is not empty; pick a new folder", dir = dir.display())));
    }
    let name = p.name.unwrap_or_else(|| dir.file_name().map_or_else(|| "New Game".to_owned(), |n| n.to_string_lossy().into_owned()));
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(CommandError::BadParams("the project name must have 1 to 100 characters".to_owned()));
    }
    let start = match p.start.as_deref() {
        Some(id) => Some(crate::modules::start(id).ok_or_else(|| {
            let ids: Vec<&str> = crate::modules::STARTS.iter().map(|s| s.id).collect();
            CommandError::BadParams(format!("there is no starting point {id:?}; they are {}", ids.join(", ")))
        })?),
        None => None,
    };
    let modules = p.modules.unwrap_or_else(|| match start {
        Some(start) => start.modules.iter().map(|m| (*m).to_owned()).collect(),
        None => crate::modules::MODULES.iter().map(|m| m.id.to_owned()).collect(),
    });
    crate::modules::check_list(&modules).map_err(CommandError::BadParams)?;
    let sample = match (p.sample, start) {
        (false, _) => None,
        (true, None) => Some(crate::modules::Sample::Lit),
        (true, Some(start)) => {
            Some(start.sample.ok_or_else(|| CommandError::BadParams(format!("the starting point {:?} has no sample; leave sample out", start.id)))?)
        }
    };
    let file_stem: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let write = |relative: &str, text: &str| -> Result<(), CommandError> {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CommandError::Said(crate::msg!("cannot make {parent}: {e}", parent = parent.display(), e = e)))?;
        }
        std::fs::write(&path, text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))
    };
    let project = ProjectFile {
        format: PROJECT_FORMAT.to_owned(),
        version: PROJECT_VERSION,
        name: name.to_owned(),
        main_scene: "scenes/main.bscene".to_owned(),
        settings: ProjectSettings { input: InputSettings { map: STARTER_INPUT_MAP.to_owned(), actions: None }, ..ProjectSettings::default() },
        modules: Some(modules),
        packs: crate::packs::Packs::default(),
        folders: Default::default(),
        plugins: Vec::new(),
    };
    write(&format!("{file_stem}.{PROJECT_EXTENSION}"), &serde_json::to_string_pretty(&project).unwrap_or_default())?;
    let scene_text = match start.map_or(crate::modules::StartScene::Lit, |s| s.scene) {
        crate::modules::StartScene::Lit => MAIN_SCENE.replace("{version}", &bayleaf_scene::doc::VERSION.to_string()),
        crate::modules::StartScene::Flat => FLAT_SCENE.replace("{version}", &bayleaf_scene::doc::VERSION.to_string()),
        crate::modules::StartScene::Empty => EMPTY_SCENE.replace("{version}", &bayleaf_scene::doc::VERSION.to_string()),
    };
    write("scenes/main.bscene", &fresh_ids(&scene_text)?)?;
    // The sky and light around everything; the Sun object is the scene's own sun.
    let daylight = bayleaf_scene::lighting::Lighting { sun: bayleaf_scene::lighting::Sun { enabled: false, ..Default::default() }, ..Default::default() };
    write("scenes/daylight.blight", &daylight.to_text())?;
    write("materials/ground.bmaterial", GROUND_MATERIAL)?;
    write("scripts/spin.bscript", SPIN_SCRIPT)?;
    write(STARTER_INPUT_MAP, &crate::input_cmds::InputAsset::starter().to_text())?;
    write_shapes(session, &dir)?;
    write("assets/README.md", "Images, sounds and other files the game uses go here.\n")?;
    write(
        ".gitignore",
        "# Files the editor or build tools make again.\n/build/\n/.build/\n*.wasm\n# Each person's own settings, such as breakpoints.\n/.user/\n",
    )?;
    write(
        "README.md",
        &format!(
            "# {name}\n\nA Bayleaf Engine project. Open `{file_stem}.{PROJECT_EXTENSION}` in the editor.\n\n- `scenes/`: scenes; `main.bscene` opens first\n- `materials/`: material graphs\n- `scripts/`: visual scripts and WebAssembly scripts\n- `assets/`: images, sounds and other files\n- `saves/`: values the game keeps between plays, such as a best score (safe to delete)\n"
        ),
    )?;
    if let Some(sample) = sample {
        for (relative, text) in sample_files(sample) {
            if relative.ends_with(".bscene") { write(relative, &fresh_ids(text)?)? } else { write(relative, text)? }
        }
        write("sample/README.md", SAMPLE_README)?;
    }
    let scene = inside(&dir, if sample.is_some() { SAMPLE_SCENE } else { &project.main_scene });
    open_scene_at(session, &scene)?;
    Ok(json!({ "path": dir, "name": name, "scene": scene }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

fn project_open(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.no_prefab_open("opening a project")?;
    let p: PathParams = parse(params)?;
    let path = session.allowed(&p.path, Access::Read)?;
    let file = if bayleaf_core::files::is_dir(&path) {
        project_file_in(&path).ok_or_else(|| {
            CommandError::Said(crate::msg!("{path} has no .{project_extension} file", path = path.display(), project_extension = PROJECT_EXTENSION))
        })?
    } else {
        path
    };
    let project = ProjectFile::read(&file)?;
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    move_inline_actions(session, &file, &dir, &project);
    if project.version < SHAPES_SINCE {
        add_shapes(session, &file, &dir);
    }
    let scene = inside(&dir, &project.main_scene);
    open_scene_at(session, &scene)?;
    Ok(json!({ "path": dir, "name": project.name, "scene": scene }))
}

/// The sample's scene, relative to the project folder.
const SAMPLE_SCENE: &str = "sample/sample.bscene";

/// What a new project's sample folder holds, as written there (`crates/engine/samples`).
fn sample_files(sample: crate::modules::Sample) -> [(&'static str, &'static str); 4] {
    let shared = [
        ("sample/scripts/follow.bscript", include_str!("../samples/shared/follow.bscript")),
        ("sample/scripts/collect.bscript", include_str!("../samples/shared/collect.bscript")),
    ];
    match sample {
        crate::modules::Sample::Lit => [
            (SAMPLE_SCENE, include_str!("../samples/3d/sample.bscene")),
            ("sample/scripts/roll.bscript", include_str!("../samples/3d/roll.bscript")),
            shared[0],
            shared[1],
        ],
        crate::modules::Sample::Flat => [
            (SAMPLE_SCENE, include_str!("../samples/2d/sample.bscene")),
            ("sample/scripts/player.bscript", include_str!("../samples/2d/player.bscript")),
            shared[0],
            shared[1],
        ],
    }
}

const SAMPLE_README: &str = "# Sample

A small game to try and take apart: open `sample.bscene` and press Play. Move with the arrow keys or W, A, S and D, jump with Space, and collect what shines. Its scripts are in `scripts/`; the Player object's script reads the Move and Jump actions of `input/game.binput`.

The rest of the project does not use this folder: delete it when you no longer need it.
";

/// Where a new project keeps its Input Map, relative to the project folder.
const STARTER_INPUT_MAP: &str = "input/game.binput";

/// A project from before format 3 keeps its input actions in the project file: they move into an
/// Input Map asset (`input/actions.binput`, map `Default`) that the settings then name. When that
/// cannot be written, nothing changes and play mode still reads them from the project file.
fn move_inline_actions(session: &mut Session, file: &Path, dir: &Path, project: &ProjectFile) {
    let Some(asset) = project.settings.input.legacy_asset().filter(|_| project.settings.input.map.is_empty()) else { return };
    let relative = (1..100)
        .map(|n| if n == 1 { "input/actions.binput".to_owned() } else { format!("input/actions_{n}.binput") })
        .find(|r| !inside(dir, r).exists())
        .unwrap_or_else(|| "input/actions.binput".to_owned());
    let moved = (|| -> Result<(), CommandError> {
        let path = session.allowed(file, Access::Write)?;
        crate::input_cmds::write_asset(session, &inside(dir, &relative), &asset)?;
        let mut updated = project.clone();
        updated.settings.input = InputSettings { map: relative.clone(), actions: None };
        updated.version = PROJECT_VERSION;
        let text = serde_json::to_string_pretty(&updated).map_err(|e| CommandError::Failed(e.to_string()))?;
        std::fs::write(&path, text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))
    })();
    match moved {
        Ok(()) => session.say(
            crate::Level::Info,
            crate::msg!("The project's input actions moved into {relative} (map Default), chosen in Project Settings.", relative = relative),
        ),
        Err(error) => session.say(crate::Level::Info, crate::msg!("The project's input actions stay in the project file for now: {error}", error = error)),
    }
}

/// Writes the basic shapes' model files the project in `dir` lacks into its `shapes` folder (see
/// `bayleaf_assets::shapes`); returns the names of those written. A file already there is left as
/// it is, as the project may have changed it.
pub(crate) fn write_shapes(session: &Session, dir: &Path) -> Result<Vec<&'static str>, CommandError> {
    let mut written = Vec::new();
    for name in bayleaf_render::assets::shapes::NAMES {
        let path = inside(dir, &bayleaf_render::assets::shapes::path_of(name));
        if path.exists() {
            continue;
        }
        let path = session.allowed(&path, Access::Write)?;
        let bytes = bayleaf_render::assets::shapes::glb(name).ok_or_else(|| CommandError::Failed(format!("there is no shape {name}")))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CommandError::Said(crate::msg!("cannot make {parent}: {e}", parent = parent.display(), e = e)))?;
        }
        std::fs::write(&path, bytes).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
        written.push(name);
    }
    Ok(written)
}

/// A project from before version 20 gains the basic shapes' files its meshes now name, and its
/// file that version, so a shape deleted later stays deleted. When they cannot be written, the
/// project opens all the same and its meshes draw the engine's own shapes.
fn add_shapes(session: &mut Session, file: &Path, dir: &Path) {
    let added = (|| -> Result<Vec<&'static str>, CommandError> {
        let written = write_shapes(session, dir)?;
        let path = session.allowed(file, Access::Write)?;
        let mut updated = ProjectFile::read(&path)?;
        updated.version = PROJECT_VERSION;
        updated.write(&path)?;
        Ok(written)
    })();
    match added {
        Ok(written) if written.is_empty() => {}
        Ok(written) => session.say(
            crate::Level::Info,
            crate::msg!(
                "The project now holds the basic shapes as models in {folder}/: {files}. Meshes name them as their models.",
                folder = bayleaf_render::assets::shapes::FOLDER,
                files = written.iter().map(|n| format!("{n}.glb")).collect::<Vec<_>>().join(", ")
            ),
        ),
        Err(error) => session.say(
            crate::Level::Info,
            crate::msg!(
                "The basic shapes' files could not be added to {folder}/: {error}. Meshes that name them draw the engine's own shapes.",
                folder = bayleaf_render::assets::shapes::FOLDER,
                error = error
            ),
        ),
    }
}

/// `scene` with each object's id, wherever the scene names it, made a new random one, so no two
/// projects, and no two objects in the Inspector, share the template's ids.
fn fresh_ids(scene: &str) -> Result<String, CommandError> {
    const KEY: &str = "\"id\": \"";
    let mut out = scene.to_owned();
    for (at, _) in scene.match_indices(KEY) {
        let Some(old) = scene.get(at + KEY.len()..at + KEY.len() + 32) else { continue };
        if !old.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let new = bayleaf_core::StableId::random().map_err(|e| CommandError::Failed(e.to_string()))?;
        out = out.replace(old, &new.to_hex());
    }
    Ok(out)
}

fn open_scene_at(session: &mut Session, scene: &Path) -> Result<(), CommandError> {
    let path = session.allowed(scene, Access::Read)?;
    let (loaded, disk) = crate::disk_changes::read_scene(&path)?;
    // A prefab file that cannot be read leaves its copies as the scene holds them.
    let _ = session.replace_scene(loaded, Some(path), Some(disk));
    Ok(())
}

fn project_info(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if !(params.is_null() || params.as_object().is_some_and(serde_json::Map::is_empty)) {
        return Err(CommandError::BadParams("project.info takes no params".to_owned()));
    }
    let Some(dir) = session.project_dir() else { return Ok(Value::Null) };
    let file = project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    let project = ProjectFile::read(&file)?;
    Ok(json!({ "path": dir, "name": project.name, "mainScene": project.main_scene }))
}

/// The starting scene: a camera, the sun, a checkered ground and a spinning cube, lit by
/// `scenes/daylight.blight`.
const MAIN_SCENE: &str = r#"{
  "format": "bayleaf.scene",
  "version": {version},
  "settings": { "lighting": "scenes/daylight.blight" },
  "objects": [
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a10",
      "parent": null,
      "components": {
        "name": "Camera",
        "camera": { "projection": "perspective", "fov": 60.0, "size": 5.0, "near": 0.1, "far": 500.0 },
        "transform": { "position": [0.0, 3.0, 8.0], "rotation": [-18.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }
      }
    },
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a11",
      "parent": null,
      "components": {
        "name": "Sun",
        "directionalLight": { "color": [1.0, 0.96, 0.9], "intensity": 3.0 },
        "transform": { "position": [0.0, 5.0, 0.0], "rotation": [-50.0, 30.0, 0.0], "scale": [1.0, 1.0, 1.0] }
      }
    },
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a12",
      "parent": null,
      "components": {
        "name": "Ground",
        "mesh": { "model": "shapes/Plane.glb", "color": [0.3, 0.36, 0.32, 1.0], "metallic": 0.0, "roughness": 0.9, "material": "materials/ground.bmaterial" },
        "transform": { "position": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [20.0, 1.0, 20.0] }
      }
    },
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a13",
      "parent": null,
      "components": {
        "name": "Cube",
        "mesh": { "model": "shapes/Cube.glb", "color": [0.85, 0.45, 0.25, 1.0], "metallic": 0.0, "roughness": 0.45 },
        "scripts": [ { "module": "scripts/spin.bscript" } ],
        "transform": { "position": [0.0, 0.5, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }
      }
    }
  ]
}
"#;

/// The 2D starting point's scene: a camera in whole pixels (16 image pixels a unit) looking along
/// -Z at a ground and a player, as sprites.
const FLAT_SCENE: &str = r#"{
  "format": "bayleaf.scene",
  "version": {version},
  "objects": [
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a20",
      "parent": null,
      "components": {
        "name": "Camera",
        "camera": { "projection": "orthographic", "fov": 60.0, "size": 5.0, "near": 0.1, "far": 100.0, "pixelsPerUnit": 16.0 },
        "transform": { "position": [0.0, 0.0, 10.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }
      }
    },
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a21",
      "parent": null,
      "components": {
        "name": "Ground",
        "sprite": { "color": [0.3, 0.55, 0.32, 1.0], "size": [14.0, 1.0], "layer": 0, "order": 0, "overlay": false },
        "collider2d": { "shape": "box", "size": [14.0, 1.0], "offset": [0.0, 0.0], "points": [], "friction": 0.5, "restitution": 0.0, "trigger": false },
        "transform": { "position": [0.0, -3.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }
      }
    },
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a22",
      "parent": null,
      "components": {
        "name": "Player",
        "sprite": { "color": [0.85, 0.45, 0.25, 1.0], "size": [1.0, 1.0], "layer": 1, "order": 0, "overlay": false },
        "rigidBody2d": { "kind": "dynamic", "mass": 1.0, "gravityScale": 1.0, "lockRotation": true },
        "collider2d": { "shape": "box", "size": [1.0, 1.0], "offset": [0.0, 0.0], "points": [], "friction": 0.5, "restitution": 0.0, "trigger": false },
        "transform": { "position": [0.0, -2.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }
      }
    }
  ]
}
"#;

/// The empty starting point's scene: a camera only.
const EMPTY_SCENE: &str = r#"{
  "format": "bayleaf.scene",
  "version": {version},
  "objects": [
    {
      "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a30",
      "parent": null,
      "components": {
        "name": "Camera",
        "camera": { "projection": "perspective", "fov": 60.0, "size": 5.0, "near": 0.1, "far": 500.0 },
        "transform": { "position": [0.0, 3.0, 8.0], "rotation": [-18.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] }
      }
    }
  ]
}
"#;

/// A checkered ground in two greens.
const GROUND_MATERIAL: &str = r#"{
  "format": "bayleaf.graph",
  "version": 1,
  "domain": "material",
  "nodes": [
    { "id": 1, "kind": "output", "position": [560.0, 40.0], "values": { "roughness": 0.9 } },
    { "id": 2, "kind": "checker", "position": [0.0, 40.0] },
    { "id": 3, "kind": "blend", "position": [280.0, 40.0], "values": { "a": [0.07, 0.085, 0.08], "b": [0.13, 0.16, 0.14] } }
  ],
  "links": [
    { "from": { "node": 2, "pin": "value" }, "to": { "node": 3, "pin": "factor" } },
    { "from": { "node": 3, "pin": "result" }, "to": { "node": 1, "pin": "baseColor" } }
  ]
}
"#;

/// Turns its object around Y by its Speed property, in degrees per second.
const SPIN_SCRIPT: &str = r#"{
  "format": "bayleaf.graph",
  "version": 1,
  "domain": "script",
  "nodes": [
    { "id": 1, "kind": "update", "position": [40.0, 40.0] },
    { "id": 2, "kind": "property", "position": [40.0, 200.0], "values": { "name": "speed", "default": 45.0 } },
    { "id": 3, "kind": "multiply", "position": [300.0, 200.0] },
    { "id": 4, "kind": "vector", "position": [540.0, 200.0] },
    { "id": 5, "kind": "rotateBy", "position": [780.0, 40.0] }
  ],
  "links": [
    { "from": { "node": 2, "pin": "value" }, "to": { "node": 3, "pin": "a" } },
    { "from": { "node": 1, "pin": "dt" }, "to": { "node": 3, "pin": "b" } },
    { "from": { "node": 3, "pin": "result" }, "to": { "node": 4, "pin": "y" } },
    { "from": { "node": 1, "pin": "then" }, "to": { "node": 5, "pin": "run" } },
    { "from": { "node": 4, "pin": "vector" }, "to": { "node": 5, "pin": "degrees" } }
  ]
}
"#;
