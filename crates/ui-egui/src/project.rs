//! Project panel: the game's files under **Project** (the project folder, the open scene's folder, or the folder the
//! editor started in) and the engine's own files under **Engine**, so the two never mix. Folders on
//! the left; the open folder's files on the right, as icons or as a list. The Engine folder is only
//! listed on the left, never shown as a tile among the project's files.
//!
//! Double-click a folder to open it and a scene to load it. Drag a file onto a text field in the
//! inspector to use its path (a script module, for example); the context menu offers the same
//! without dragging.

use crate::i18n::tl;
use bayleaf_engine::packs::BASE;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bayleaf_engine::asset_cmds::AssetKind;
use bayleaf_engine::folder_styles::{FolderBadge, FolderColor, FolderStyle};
use serde_json::json;

use crate::theme::{self, LIST_ROW, Tokens};
use crate::thumbnails::{Thumb, Thumbnails};
use crate::{Editor, inspector};

/// Files listed at most; bigger folders are cut off with a notice.
const MAX_ENTRIES: usize = 5000;
/// How often the folder is read again while the panel is open.
const RESCAN_INTERVAL: Duration = Duration::from_secs(2);
/// Folders that hold build output or tools, not project files.
const SKIPPED: &[&str] = &["target", "node_modules"];
/// Icon size in the icon view: default and limits, in points.
const ICON_DEFAULT: f32 = 40.0;
const ICON_MIN: f32 = 24.0;
const ICON_MAX: f32 = 128.0;
const SLIDER_WIDTH: f32 = 72.0;
const SEARCH_WIDTH: f32 = 160.0;

/// Drag-and-drop payload: the files and folders dragged from the Project panel, the one grabbed
/// first.
#[derive(Clone, Debug)]
pub(crate) struct DraggedAsset {
    /// The grabbed one's path relative to the project folder, with `/` separators.
    pub relative: String,
    /// Every file and folder dragged, as full paths, the grabbed one first.
    paths: Vec<PathBuf>,
    /// The grabbed one's kind and folder style, for the badge by the pointer.
    kind: Kind,
    style: FolderStyle,
    /// The grabbed one's shown name.
    name: String,
}

impl DraggedAsset {
    /// Whether it is a script an object can run: a built module or a visual script.
    pub(crate) fn is_script(&self) -> bool {
        self.relative.ends_with(".wasm") || self.relative.ends_with(".bscript")
    }

    /// How many files and folders are dragged together.
    pub(crate) fn count(&self) -> usize {
        self.paths.len().max(1)
    }
}

/// The script being dragged from the Project panel, if one is (and it is dragged alone).
pub(crate) fn dragged_script(ctx: &egui::Context) -> Option<String> {
    egui::DragAndDrop::payload::<DraggedAsset>(ctx).filter(|a| a.is_script() && a.count() == 1).map(|a| a.relative.clone())
}

/// What a drop target says about the files dragged over it this frame: the pointer it shows, and
/// why it does not take them, if it does not.
#[derive(Clone, Debug)]
struct DropFeedback {
    pass: u64,
    cursor: egui::CursorIcon,
    reason: Option<String>,
}

fn feedback_id() -> egui::Id {
    egui::Id::unique("project drop feedback")
}

/// Called by a drop target while files from the Project panel are over it: the pointer it shows
/// (`Move`, `Copy`, `Alias`, `NotAllowed`, …) and why it does not take them, which the status bar
/// and the badge by the pointer say. The last target to speak in a frame wins.
pub(crate) fn drop_feedback(ctx: &egui::Context, cursor: egui::CursorIcon, reason: Option<String>) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(feedback_id(), DropFeedback { pass, cursor, reason }));
}

/// Whether a drop target already spoke about the files dragged this frame (a field that takes
/// them, or refuses them), so one behind it leaves the pointer and the reason to it.
pub(crate) fn feedback_given(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<DropFeedback>(feedback_id())).is_some_and(|f| f.pass == pass)
}

/// A drop target that takes one file at a time refuses several: says so, and returns true when
/// several are dragged over it.
pub(crate) fn refuse_many(ctx: &egui::Context, asset: &DraggedAsset) -> bool {
    if asset.count() < 2 {
        return false;
    }
    let reason = crate::i18n::tn(asset.count() as u64, "Takes one file at a time; 1 item is dragged", "Takes one file at a time; {n} items are dragged");
    drop_feedback(ctx, egui::CursorIcon::NotAllowed, Some(reason));
    true
}

/// After every panel has drawn: while files from the Project panel are dragged, the badge by the
/// pointer (the grabbed one's icon and how many), the pointer the target under it asked for
/// (`Grabbing` over none), and in the status bar why a target refuses them.
pub(crate) fn finish_drag(editor: &mut Editor, ctx: &egui::Context) {
    let feedback = ctx.data(|d| d.get_temp::<DropFeedback>(feedback_id())).filter(|f| f.pass == ctx.cumulative_pass_nr());
    let Some(asset) = egui::DragAndDrop::payload::<DraggedAsset>(ctx) else { return };
    let Some(pointer) = ctx.pointer_interact_pos().filter(|_| ctx.input(|i| i.pointer.primary_down())) else { return };
    let reason = feedback.as_ref().and_then(|f| f.reason.clone());
    ctx.set_cursor_icon(feedback.as_ref().map_or(egui::CursorIcon::Grabbing, |f| f.cursor));
    if let Some(reason) = &reason {
        editor.status = reason.clone();
    }
    drag_badge(ctx, &asset, pointer, reason.as_deref());
}

/// The words on the badge by the pointer: the name of one item, or how many.
fn badge_text(asset: &DraggedAsset) -> String {
    if asset.count() == 1 { asset.name.clone() } else { crate::i18n::tn(asset.count() as u64, "1 item", "{n} items") }
}

/// The badge by the pointer while files are dragged: the grabbed one's icon and the name or count,
/// with a refusing target's reason below. It is also in the accessibility tree, read out as it changes.
fn drag_badge(ctx: &egui::Context, asset: &DraggedAsset, pointer: egui::Pos2, reason: Option<&str>) {
    let t = theme::tokens_for(ctx);
    let text = badge_text(asset);
    egui::Area::new(egui::Id::unique("project drag badge")).order(egui::Order::Tooltip).fixed_pos(pointer + egui::vec2(14.0, 6.0)).interactable(false).show(
        ctx,
        |ui| {
            egui::Frame::new().fill(t.accent).corner_radius(theme::RADIUS).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    paint_entry(ui.painter(), icon, asset.kind, asset.style, &Thumb::Waiting, t);
                    let said = ui.label(egui::RichText::new(&text).color(t.on_accent));
                    ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
                });
                if let Some(reason) = reason {
                    ui.label(egui::RichText::new(reason).small().color(t.on_accent));
                }
            });
        },
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Folder,
    /// A script written in Rust: a folder with a Cargo.toml.
    ScriptSource,
    Scene,
    /// A project file (`.bproject`).
    Project,
    /// A prefab (`.bprefab`): objects to place in scenes.
    Prefab,
    /// A 3D model (`.glb`, `.gltf`).
    Model,
    Script,
    /// A visual script (`.bscript`): a graph that is also a script.
    VisualScript,
    Material,
    /// An Input Map (`.binput`): input actions in maps.
    InputMap,
    /// A lighting asset (`.blight`): a scene's sky, light around everything, fog and sun.
    Lighting,
    /// A post-processing asset (`.bpost`): what a camera does to the drawn picture.
    PostProcessing,
    /// A game interface layout (`.bui`).
    Interface,
    /// A style file for game interfaces (`.bstyle`).
    InterfaceStyle,
    /// A data shape (`.bshape`): the fields data files have.
    DataShape,
    /// A data file (`.bdata`): values of a shape's fields, shared by scripts and scenes.
    DataFile,
    /// A game text table (`.btext`): keys, each with its text in the game's languages.
    GameText,
    /// An enum (`.benum`): a named list of choices properties and fields take.
    Enum,
    /// Animation states (`.banim`).
    AnimationStates,
    /// A behaviour tree (`.bbehaviour`).
    BehaviourTree,
    /// A Camera Picture (`.bpicture`): a picture a camera draws into, shown like an image.
    CameraPicture,
    Image,
    /// A sound file an Audio Source plays.
    Sound,
    /// A font file (`.ttf`, `.otf`) game text draws in.
    Font,
    /// A keyframe animation (`.btimeline`) made for a prefab.
    KeyframeAnimation,
    /// A tile set (`.btileset`): an image cut into tiles that tile maps paint with.
    TileSet,
    /// A Terrain's height map (`.bterrain`).
    HeightMap,
    Other,
}

impl Kind {
    fn of(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some(bayleaf_engine::scene::doc::EXTENSION) => Kind::Scene,
            Some("wasm") => Kind::Script,
            Some(bayleaf_engine::project_cmds::PROJECT_EXTENSION) => Kind::Project,
            Some(bayleaf_engine::prefab_cmds::PREFAB_EXTENSION) => Kind::Prefab,
            Some("bscript") => Kind::VisualScript,
            Some("bmaterial") => Kind::Material,
            Some("banim") => Kind::AnimationStates,
            Some("bbehaviour") => Kind::BehaviourTree,
            Some(bayleaf_render::assets::picture::EXTENSION) => Kind::CameraPicture,
            Some(bayleaf_engine::input_cmds::INPUT_EXTENSION) => Kind::InputMap,
            Some(bayleaf_engine::scene::lighting::EXTENSION) => Kind::Lighting,
            Some(bayleaf_engine::scene::post::EXTENSION) => Kind::PostProcessing,
            Some(bayleaf_interface::LAYOUT_EXTENSION) => Kind::Interface,
            Some(bayleaf_interface::STYLE_EXTENSION) => Kind::InterfaceStyle,
            Some(bayleaf_engine::scene::data::SHAPE_EXTENSION) => Kind::DataShape,
            Some(bayleaf_engine::scene::data::DATA_EXTENSION) => Kind::DataFile,
            Some(bayleaf_engine::scene::enums::EXTENSION) => Kind::Enum,
            Some(bayleaf_engine::scene::text::TEXT_EXTENSION) => Kind::GameText,
            Some(bayleaf_engine::scene::timeline::EXTENSION) => Kind::KeyframeAnimation,
            Some(bayleaf_engine::scene::tiles::EXTENSION) => Kind::TileSet,
            Some(bayleaf_engine::scene::terrain::EXTENSION) => Kind::HeightMap,
            Some("png" | "jpg" | "jpeg" | "exr" | "webp" | "ktx2") => Kind::Image,
            Some(ext) if bayleaf_engine::render::assets::MODEL_EXTENSIONS.contains(&ext) => Kind::Model,
            Some(ext) if bayleaf_engine::scene::components::SOUND_EXTENSIONS.contains(&ext) => Kind::Sound,
            Some(ext) if bayleaf_engine::render::assets::font::FONT_EXTENSIONS.contains(&ext) => Kind::Font,
            _ => Kind::Other,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Folder => "Folder",
            Kind::ScriptSource => "Rust Script",
            Kind::Scene => "Scene",
            Kind::Project => "Project",
            Kind::Prefab => "Prefab",
            Kind::Model => "Model",
            Kind::Script => "Script",
            Kind::VisualScript => "Visual Script",
            Kind::Material => "Material",
            Kind::AnimationStates => "Animation States",
            Kind::BehaviourTree => "Behaviour Tree",
            Kind::CameraPicture => "Camera Picture",
            Kind::InputMap => "Input Map",
            Kind::Lighting => "Lighting",
            Kind::PostProcessing => "Post-processing",
            Kind::Interface => "Interface",
            Kind::InterfaceStyle => "Interface Style",
            Kind::DataShape => "Data Shape",
            Kind::DataFile => "Data File",
            Kind::Enum => "Enum",
            Kind::GameText => "Game Text",
            Kind::Image => "Image",
            Kind::Sound => "Sound",
            Kind::Font => "Font",
            Kind::KeyframeAnimation => "Keyframe Animation",
            Kind::TileSet => "Tile Set",
            Kind::HeightMap => "Height Map",
            Kind::Other => "File",
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    path: PathBuf,
    name: String,
    kind: Kind,
    /// A folder's colour and badge, from the project file.
    style: FolderStyle,
}

impl Entry {
    /// The name the panel shows: without its extension when `hide` is set (folders and Rust
    /// scripts keep their names; so does a name that is only an extension).
    fn shown(&self, hide: bool) -> &str {
        match self.name.rfind('.') {
            Some(dot) if hide && dot > 0 && !matches!(self.kind, Kind::Folder | Kind::ScriptSource) => &self.name[..dot],
            _ => &self.name,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ViewMode {
    #[default]
    Icons,
    List,
}

/// Most folders kept to go back to.
const HISTORY: usize = 64;

/// The scanned folder and the panel's own state, kept between frames.
#[derive(Default)]
pub(crate) struct ProjectView {
    /// The project folder; `None` when there is none (no scene open, and the editor runs from the
    /// engine's own folder).
    root: Option<PathBuf>,
    /// The engine's own folder, if it can be found.
    engine: Option<PathBuf>,
    /// Folder -> its entries, folders first, then by name.
    tree: BTreeMap<PathBuf, Vec<Entry>>,
    scanned: Option<Instant>,
    truncated: bool,
    filter: String,
    /// The folder whose files are shown on the right.
    pub(crate) current: PathBuf,
    /// Folders shown before, the newest last, for going back; and the ones gone back from.
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    /// The folder shown in the last frame, to tell when another one opened.
    shown: PathBuf,
    /// The folder's contents take the keyboard next frame: a folder opened from the keyboard keeps it.
    focus_contents: bool,
    mode: ViewMode,
    /// The selected file or folder clicked last (the one the Inspector shows when it is alone).
    pub(crate) selected: Option<PathBuf>,
    /// Every selected file and folder, in the order they were selected; holds `selected`.
    selection: Vec<PathBuf>,
    /// A file selected from elsewhere (a variant's base) that comes into view, with the keyboard on
    /// it, when its tile or row is next drawn; the folders holding it open in the folder list.
    reveal: Option<PathBuf>,
    /// Where a Shift+click or Shift+arrow range starts.
    anchor: Option<PathBuf>,
    /// Icon size in points; 0 means the default.
    icon_size: f32,
    /// A new file being named; nothing is written until the name is confirmed.
    naming: Option<Naming>,
    /// A file or folder had keyboard focus last frame: plain keys such as Delete are the panel's.
    pub(crate) focused: bool,
    /// The files and folders waiting for the delete to be confirmed.
    deleting: Vec<PathBuf>,
    /// Names show without their extensions (the project's preference).
    pub(crate) hide_extensions: bool,
    /// Tests delete for good instead of filling the Recycle Bin.
    #[cfg(test)]
    pub(crate) delete_permanently: bool,
    /// The project's data shapes that name a Create menu path, read with the folders.
    shape_menus: Vec<ShapeMenu>,
    /// Shows only the files a pack holds (`packs::BASE` for the base pack); `None` for every file.
    pack_filter: Option<String>,
    /// The open project's packs, held here while the panel draws (in `Editor` otherwise).
    packs: crate::packs_view::PackCache,
    /// Which project files name which, held here while the panel draws (in `Editor` otherwise).
    usages: crate::usages_view::UsageCache,
    /// Shows only the files no other file names (Unused Files).
    show_unused: bool,
    /// The domain of the graph in use (`script`, `material`…), so a file's menu can offer Add to Graph.
    graph_domain: Option<String>,
}

/// A data shape's entry in the Create menu: its menu path in parts, the shape's file (relative to
/// the project folder) and its description (empty for none).
#[derive(Clone, Debug, PartialEq)]
struct ShapeMenu {
    menu: Vec<String>,
    path: String,
    description: String,
}

/// The project's data shapes that name a Create menu path, by `data.shape.menus` (none when it
/// cannot tell).
fn shape_menus(editor: &mut Editor) -> Vec<ShapeMenu> {
    let Ok(listed) = editor.registry.execute(&mut editor.session, "data.shape.menus", &json!({})) else { return Vec::new() };
    listed["shapes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(ShapeMenu {
                menu: s["menu"].as_str()?.split('/').map(str::to_owned).collect(),
                path: s["path"].as_str()?.to_owned(),
                description: s["description"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

impl ProjectView {
    /// Remembers the folder left when another opened (by a click, a path crumb or a new file),
    /// so going back returns to it; a new way forward forgets the old one.
    fn remember(&mut self) {
        if self.current == self.shown {
            return;
        }
        let left = std::mem::replace(&mut self.shown, self.current.clone());
        if !left.as_os_str().is_empty() {
            self.back.push(left);
            if self.back.len() > HISTORY {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    /// Opens the folder shown before (`back`) or the one gone back from; folders that are gone are
    /// skipped.
    fn go(&mut self, back: bool) {
        loop {
            let next = if back { self.back.pop() } else { self.forward.pop() };
            let Some(folder) = next else { return };
            if folder == self.current || !self.tree.contains_key(&folder) {
                continue;
            }
            let left = std::mem::replace(&mut self.current, folder);
            if back {
                self.forward.push(left)
            } else {
                self.back.push(left)
            }
            self.shown = self.current.clone();
            self.filter.clear();
            return;
        }
    }

    /// Every script (`.wasm` and `.bscript`) in the project, as paths relative to the project folder.
    pub(crate) fn script_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Script, Kind::VisualScript])
    }

    /// Every material graph in the project, as paths relative to the project folder.
    pub(crate) fn material_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Material])
    }

    /// Every animation states file (`.banim`) in the project.
    pub(crate) fn animation_states_files(&self) -> Vec<String> {
        self.files_of(&[Kind::AnimationStates])
    }

    /// Every behaviour tree (`.bbehaviour`) in the project.
    pub(crate) fn behaviour_tree_files(&self) -> Vec<String> {
        self.files_of(&[Kind::BehaviourTree])
    }

    /// Every prefab (`.bprefab`) in the project.
    pub(crate) fn prefab_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Prefab])
    }

    /// Every keyframe animation (`.btimeline`) in the project.
    pub(crate) fn keyframe_files(&self) -> Vec<String> {
        self.files_of(&[Kind::KeyframeAnimation])
    }

    /// Every tile set (`.btileset`) in the project.
    pub(crate) fn tileset_files(&self) -> Vec<String> {
        self.files_of(&[Kind::TileSet])
    }

    /// Every Terrain height map (`.bterrain`) in the project.
    pub(crate) fn height_map_files(&self) -> Vec<String> {
        self.files_of(&[Kind::HeightMap])
    }

    /// Every Input Map (`.binput`) in the project.
    pub(crate) fn input_map_files(&self) -> Vec<String> {
        self.files_of(&[Kind::InputMap])
    }

    /// Every lighting asset in the project, as paths relative to the project folder.
    pub(crate) fn lighting_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Lighting])
    }

    /// Every post-processing asset in the project, as paths relative to the project folder.
    pub(crate) fn post_files(&self) -> Vec<String> {
        self.files_of(&[Kind::PostProcessing])
    }

    /// Every game interface layout (`.bui`) in the project.
    pub(crate) fn interface_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Interface])
    }

    /// Every data shape (`.bshape`) in the project.
    pub(crate) fn shape_files(&self) -> Vec<String> {
        self.files_of(&[Kind::DataShape])
    }

    /// Every data file (`.bdata`) in the project.
    pub(crate) fn data_files(&self) -> Vec<String> {
        self.files_of(&[Kind::DataFile])
    }

    /// Every enum (`.benum`) in the project.
    pub(crate) fn enum_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Enum])
    }

    /// Every 3D model (`.glb`, `.gltf`) in the project.
    pub(crate) fn model_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Model])
    }

    /// Every scene file in the project.
    pub(crate) fn scene_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Scene])
    }

    /// Every sound file in the project.
    pub(crate) fn sound_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Sound])
    }

    /// Every font file in the project.
    pub(crate) fn font_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Font])
    }

    /// Every Camera Picture (`.bpicture`) in the project.
    pub(crate) fn picture_files(&self) -> Vec<String> {
        self.files_of(&[Kind::CameraPicture])
    }

    /// Every PNG and JPEG image in the project, then every Camera Picture: what a Sprite or a
    /// material's Image node shows.
    pub(crate) fn shown_image_files(&self) -> Vec<String> {
        let mut files = self.image_files();
        files.extend(self.picture_files());
        files
    }

    /// Every PNG and JPEG image in the project (the image formats the engine reads).
    pub(crate) fn image_files(&self) -> Vec<String> {
        self.files_of(&[Kind::Image])
            .into_iter()
            .filter(|f| {
                let f = f.to_ascii_lowercase();
                bayleaf_render::assets::IMAGE_EXTENSIONS.iter().any(|e| f.ends_with(&format!(".{e}")))
            })
            .collect()
    }

    /// Every file in the project whose extension is one of `extensions` (lower case, without the
    /// dot), as paths relative to the project folder: what a node's file setting may name.
    pub(crate) fn files_with(&self, extensions: &[&str]) -> Vec<String> {
        let Some(root) = &self.root else { return Vec::new() };
        let fits = |path: &Path| path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.contains(&e.to_ascii_lowercase().as_str()));
        let mut files: Vec<String> =
            self.tree.values().flatten().filter(|e| fits(&e.path) && e.path.starts_with(root)).map(|e| relative_path(root, &e.path)).collect();
        files.sort();
        files.dedup();
        files
    }

    /// Every file in the project (no folders), for a plugin's file fields, which take any.
    pub(crate) fn all_files(&self) -> Vec<String> {
        let Some(root) = &self.root else { return Vec::new() };
        let mut files: Vec<String> = self
            .tree
            .values()
            .flatten()
            .filter(|e| !matches!(e.kind, Kind::Folder | Kind::ScriptSource) && e.path.starts_with(root))
            .map(|e| relative_path(root, &e.path))
            .collect();
        files.sort();
        files
    }

    fn files_of(&self, kinds: &[Kind]) -> Vec<String> {
        let Some(root) = &self.root else { return Vec::new() };
        let mut files: Vec<String> =
            self.tree.values().flatten().filter(|e| kinds.contains(&e.kind) && e.path.starts_with(root)).map(|e| relative_path(root, &e.path)).collect();
        files.sort();
        files
    }
}

impl ProjectView {
    /// Reads the folders again on the next frame (after a file was made).
    pub(crate) fn rescan_soon(&mut self) {
        self.scanned = None;
    }

    pub(crate) fn icon(&self) -> f32 {
        if self.icon_size > 0.0 { self.icon_size } else { ICON_DEFAULT }
    }

    /// The top folder `path` belongs to, with its name: the project first, as it may lie inside
    /// the engine's folder (the bundled examples do).
    fn top_of(&self, path: &Path) -> Option<(&'static str, &Path)> {
        if let Some(root) = self.root.as_deref().filter(|r| path.starts_with(r)) {
            return Some(("Project", root));
        }
        self.engine.as_deref().filter(|e| path.starts_with(e)).map(|e| ("Engine", e))
    }

    /// True when the open folder belongs to the project, so new files may be made there.
    fn in_project(&self) -> bool {
        self.root.as_deref().is_some_and(|r| !self.current.as_os_str().is_empty() && self.current.starts_with(r))
    }

    /// A `.wasm` module built from a Rust script folder beside it: listed as part of that script.
    /// A project file's path relative to the project folder, with `/`; `None` outside it.
    fn project_relative(&self, path: &Path) -> Option<String> {
        let root = self.root.as_ref()?;
        path.starts_with(root).then(|| relative_path(root, path))
    }

    /// The named packs holding a file, to show beside it; `None` when it is in none (or only the base).
    fn packs_label(&self, entry: &Entry) -> Option<String> {
        if entry.kind == Kind::Folder || !self.packs.any() {
            return None;
        }
        let held: Vec<String> = self.packs.holding(&self.project_relative(&entry.path)?).into_iter().filter(|p| p != BASE).collect();
        (!held.is_empty()).then(|| held.join(", "))
    }

    /// Gives each listed folder of the project its style from `styles` (by path relative to the
    /// project folder); the others are drawn as every folder is.
    fn apply_styles(&mut self, styles: &bayleaf_engine::folder_styles::FolderStyles) {
        let Some(root) = self.root.clone() else { return };
        for entry in self.tree.values_mut().flatten().filter(|e| e.kind == Kind::Folder) {
            let key = entry.path.starts_with(&root).then(|| relative_path(&root, &entry.path));
            entry.style = key.and_then(|k| styles.get(&k).copied()).unwrap_or_default();
        }
    }

    /// A listed folder's style.
    fn style_of(&self, folder: &Path) -> FolderStyle {
        let listed = folder.parent().and_then(|parent| self.tree.get(parent)).and_then(|entries| entries.iter().find(|e| e.path == folder));
        listed.map(|e| e.style).unwrap_or_default()
    }

    /// The pack filter follows a pack renamed from `from` to `to`.
    pub(crate) fn pack_renamed(&mut self, from: &str, to: &str) {
        if self.pack_filter.as_deref() == Some(from) {
            self.pack_filter = Some(to.to_owned());
        }
    }

    /// Whether the pack filter lets a file show.
    fn in_pack_filter(&self, entry: &Entry) -> bool {
        match &self.pack_filter {
            None => true,
            Some(pack) => self.project_relative(&entry.path).is_some_and(|r| self.packs.holding(&r).contains(pack)),
        }
    }

    /// Whether the Unused Files filter lets a file show: off, or no other file names it.
    fn in_unused_filter(&self, entry: &Entry) -> bool {
        !self.show_unused || self.usages.is_unused(&entry.path)
    }

    /// Keeps `selection` holding `selected`: a file selected from elsewhere (made, renamed, brought
    /// in) becomes the only one; none selected clears it.
    fn sync_selection(&mut self) {
        match &self.selected {
            None => self.selection.clear(),
            Some(primary) if !self.selection.contains(primary) => {
                self.selection = vec![primary.clone()];
                self.anchor = Some(primary.clone());
            }
            Some(_) => {}
        }
    }

    /// How many files and folders are selected.
    pub(crate) fn selection_count(&self) -> usize {
        self.selection.len()
    }

    /// Whether a file or folder shows as selected.
    fn shows_selected(&self, path: &Path) -> bool {
        self.selected.as_deref() == Some(path) || self.selection.iter().any(|p| p == path)
    }

    /// Whether the file to reveal is in a folder under `folder`, so `folder` opens in the folder list.
    fn reveals_inside(&self, folder: &Path) -> bool {
        self.reveal.as_deref().and_then(Path::parent).is_some_and(|holder| holder != folder && holder.starts_with(folder))
    }

    /// A file to reveal is given the keyboard once (`revealed`, when drawn); another folder
    /// opened, or the file gone, drops it.
    fn settle_reveal(&mut self, revealed: bool) {
        if revealed || self.reveal.as_ref().is_some_and(|r| r.parent() != Some(self.current.as_path()) || !r.is_file()) {
            self.reveal = None;
        }
    }

    /// Selects the file `path` alone and opens its folder, where it comes into view with the
    /// keyboard on it; a search or a filter that would hide it is cleared.
    fn reveal(&mut self, path: PathBuf, packs: &crate::packs_view::PackCache, usages: &crate::usages_view::UsageCache) {
        if let Some(folder) = path.parent() {
            self.current = folder.to_path_buf();
            if !self.tree.get(folder).is_some_and(|entries| entries.iter().any(|e| e.path == path)) {
                // Made since the folders were read.
                self.scanned = None;
            }
        }
        self.filter.clear();
        if self.pack_filter.as_ref().is_some_and(|pack| !self.project_relative(&path).is_some_and(|r| packs.holding(&r).contains(pack))) {
            self.pack_filter = None;
        }
        if self.show_unused && !usages.is_unused(&path) {
            self.show_unused = false;
        }
        self.anchor = Some(path.clone());
        self.set_selection(vec![path.clone()], Some(path.clone()));
        self.reveal = Some(path);
    }

    /// Selects `paths` (in order), the last one clicked being `primary`; nothing when empty.
    fn set_selection(&mut self, paths: Vec<PathBuf>, primary: Option<PathBuf>) {
        let mut unique: Vec<PathBuf> = Vec::with_capacity(paths.len());
        for path in paths {
            if !unique.contains(&path) {
                unique.push(path);
            }
        }
        self.selected = primary.filter(|p| unique.contains(p)).or_else(|| unique.last().cloned());
        self.selection = unique;
    }

    /// Applies a click or key that changes the selection; `order` is the files and folders as shown.
    fn choose(&mut self, choice: Choice, order: &[PathBuf]) {
        match choice {
            Choice::Only(path) => {
                self.anchor = Some(path.clone());
                self.set_selection(vec![path.clone()], Some(path));
            }
            Choice::Toggle(path) => {
                let mut paths = self.selection.clone();
                if let Some(at) = paths.iter().position(|p| *p == path) {
                    paths.remove(at);
                    let primary = self.selected.clone().filter(|p| *p != path);
                    self.set_selection(paths, primary);
                } else {
                    paths.push(path.clone());
                    self.set_selection(paths, Some(path.clone()));
                }
                self.anchor = Some(path);
            }
            Choice::Range { to, adds } => {
                let anchor = [self.anchor.clone(), self.selected.clone()].into_iter().flatten().find(|a| order.contains(a)).unwrap_or_else(|| to.clone());
                let (Some(a), Some(b)) = (order.iter().position(|p| *p == anchor), order.iter().position(|p| *p == to)) else {
                    return self.choose(Choice::Only(to), order);
                };
                let range = order[a.min(b)..=a.max(b)].iter().cloned();
                let paths: Vec<PathBuf> = if adds { self.selection.iter().cloned().chain(range).collect() } else { range.collect() };
                self.set_selection(paths, Some(to));
                self.anchor = Some(anchor);
            }
            Choice::Set(paths) => {
                let primary = self.selected.clone();
                self.set_selection(paths, primary);
            }
        }
    }

    /// Applies what the panel's parts asked of the selection this frame. Returns whether the
    /// Inspector follows it: a selection made by Ctrl, Shift, a rectangle or Ctrl+A shows there (one
    /// file's card when it is alone, a summary for several); a plain click shows its file itself.
    fn apply_selection(&mut self, outcome: &mut Outcome) -> bool {
        if outcome.deselect {
            self.selected = None;
            self.selection.clear();
            self.anchor = None;
        }
        let Some(choice) = outcome.choose.take() else { return false };
        let follows = !matches!(choice, Choice::Only(_));
        let order: Vec<PathBuf> = outcome.shown.iter().map(|(path, ..)| path.clone()).collect();
        self.choose(choice, &order);
        follows
    }

    /// The files and folders an action on `path` takes: every selected one, in the order selected,
    /// when `path` is one of them; else `path` alone.
    fn acting_on(&self, path: &Path) -> Vec<PathBuf> {
        if self.selection.len() > 1 && self.selection.iter().any(|p| p == path) { self.selection.clone() } else { vec![path.to_path_buf()] }
    }

    fn is_built_module(&self, entry: &Entry) -> bool {
        entry.kind == Kind::Script && entry.path.with_extension("").join("Cargo.toml").is_file()
    }

    /// Whether `path` is inside the project folder (new assets go only there).
    fn is_in_project(&self, path: &Path) -> bool {
        self.root.as_deref().is_some_and(|r| !path.as_os_str().is_empty() && path.starts_with(r))
    }
}

/// What the Create panel offers: the kind, its group (none: at the top, outside the groups), its
/// name, what it is, and the name a new one starts with.
const CREATABLE: [(AssetKind, Option<&str>, &str, &str, &str); 17] = [
    (AssetKind::Folder, None, "Folder", "A folder to sort files into", "New Folder"),
    (AssetKind::Scene, None, "Scene", "A level or screen, with a camera and a light", "New Scene"),
    (AssetKind::Material, Some("Rendering"), "Material", "How a surface looks, as a graph", "New Material"),
    (AssetKind::VisualScript, Some("Gameplay"), "Visual Script", "Behaviour as a graph of nodes", "New Visual Script"),
    (AssetKind::Script, Some("Gameplay"), "Rust Script", "Behaviour in Rust, built to WebAssembly", "New Script"),
    (AssetKind::InputMap, Some("Gameplay"), "Input Map", "Actions in maps for keys, mouse and gamepads", "New Input Map"),
    (AssetKind::BehaviourTree, Some("Gameplay"), "Behaviour Tree", "What a character does, decided by a tree of nodes", "New Behaviour Tree"),
    (AssetKind::AnimationStates, Some("Gameplay"), "Animation States", "A model's animation states and the fades between them", "New Animation States"),
    (AssetKind::Lighting, Some("Rendering"), "Lighting", "A scene's sky, light, fog and sun, shared by the scenes that name it", "New Lighting"),
    (
        AssetKind::PostProcessing,
        Some("Rendering"),
        "Post-processing",
        "Bloom, tone mapping, colour, vignette and more, for a scene or a camera",
        "New Post-processing",
    ),
    (AssetKind::CameraPicture, Some("Rendering"), "Camera Picture", "A picture a camera draws into, for a monitor, a map or a preview", "New Camera Picture"),
    (AssetKind::Interface, Some("Interface"), "Interface", "A game's menu or display: panels, text, buttons and more", "New Interface"),
    (AssetKind::InterfaceStyle, Some("Interface"), "Interface Style", "How interfaces look: rules for kinds, classes and names", "New Interface Style"),
    (AssetKind::GameText, Some("Interface"), "Game Text", "The game's own words in each of its languages, by key", "New Game Text"),
    (AssetKind::DataShape, Some("Data"), "Data Shape", "The fields data files have: names, types and defaults", "New Data Shape"),
    (AssetKind::DataFile, Some("Data"), "Data File", "Values that scripts and scenes share, such as an enemy type's settings", "New Data File"),
    (AssetKind::Enum, Some("Data"), "Enum", "A named list of choices, such as Easy, Normal and Hard", "New Enum"),
];

/// The groups of the Create menu, each a submenu, in order, with what they hold. Kinds of no group
/// (Folder and Scene, made most) come first, outside them.
const CREATE_GROUPS: [(&str, &str); 4] = [
    ("Gameplay", "Scripts, input maps, behaviour trees and animation states"),
    ("Rendering", "Materials, lighting, post-processing and Camera Pictures"),
    ("Interface", "Menus and displays, how they look, and the game's text in each language"),
    ("Data", "Data shapes and the data files that follow them"),
];

/// The lowercase name of a kind, for "New â¦" prompts.
fn kind_name(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Folder => "folder",
        AssetKind::Scene => "scene",
        AssetKind::Material => "material",
        AssetKind::VisualScript => "visual script",
        AssetKind::Script => "script",
        AssetKind::InputMap => "input map",
        AssetKind::Lighting => "lighting",
        AssetKind::PostProcessing => "post-processing",
        AssetKind::Interface => "interface",
        AssetKind::InterfaceStyle => "interface style",
        AssetKind::DataShape => "data shape",
        AssetKind::DataFile => "data file",
        AssetKind::Enum => "enum",
        AssetKind::GameText => "game text table",
        AssetKind::AnimationStates => "animation states",
        AssetKind::BehaviourTree => "behaviour tree",
        AssetKind::CameraPicture => "camera picture",
        AssetKind::MaterialVariant => "material variant",
    }
}

/// The icon a kind of new asset shows.
fn kind_icon(kind: AssetKind) -> Kind {
    match kind {
        AssetKind::Folder => Kind::Folder,
        AssetKind::Scene => Kind::Scene,
        AssetKind::Material => Kind::Material,
        AssetKind::VisualScript => Kind::VisualScript,
        AssetKind::Script => Kind::ScriptSource,
        AssetKind::InputMap => Kind::InputMap,
        AssetKind::Lighting => Kind::Lighting,
        AssetKind::PostProcessing => Kind::PostProcessing,
        AssetKind::Interface => Kind::Interface,
        AssetKind::InterfaceStyle => Kind::InterfaceStyle,
        AssetKind::DataShape => Kind::DataShape,
        AssetKind::DataFile => Kind::DataFile,
        AssetKind::Enum => Kind::Enum,
        AssetKind::GameText => Kind::GameText,
        AssetKind::AnimationStates => Kind::AnimationStates,
        AssetKind::BehaviourTree => Kind::BehaviourTree,
        AssetKind::CameraPicture => Kind::CameraPicture,
        AssetKind::MaterialVariant => Kind::Material,
    }
}

/// What a name being typed is for.
#[derive(Clone, Debug, PartialEq)]
enum NameTarget {
    /// A new asset of this kind in this folder (a data file of `shape`, when given); nothing is
    /// written before the name.
    New { kind: AssetKind, folder: PathBuf, shape: Option<String> },
    /// A file or folder getting a new name. `hidden` is the extension (with its dot) the panel
    /// hides, added back to the typed name.
    Rename { path: PathBuf, hidden: Option<String> },
}

/// A name typed in place, in the file's own tile or row: a new asset's, or a renamed one's.
pub(crate) struct Naming {
    target: NameTarget,
    text: String,
    /// The field has had focus (and its text selected) once.
    focused: bool,
    /// Why the last name was refused.
    error: Option<String>,
}

enum Action {
    OpenScene(PathBuf),
    PlacePrefab(PathBuf),
    /// Edits a prefab on its own (`prefab.open`).
    OpenPrefab(PathBuf),
    /// Makes a keyframe animation for this prefab, beside it, and opens it.
    NewKeyframes(PathBuf),
    /// Makes a variant of this prefab beside it (`prefab.variant.create`).
    CreateVariant(PathBuf),
    /// Makes a variant of this material beside it (`asset.create` of a material variant).
    CreateMaterialVariant(PathBuf),
    /// Opens a keyframe animation in the Keyframes panel.
    OpenKeyframes(PathBuf),
    OpenGraph(PathBuf),
    /// Selects the material this material variant is made from (its base) in the panel.
    SelectBase(PathBuf),
    AddScript(String),
    /// Offers the nodes the graph in use makes of this file (relative to the project), in the Graph panel.
    AddToGraph(String),
    /// Start naming a new asset of this kind, in this folder or else the open one.
    StartNew(AssetKind, Option<PathBuf>),
    /// Start naming a new data file of this shape (its Create menu entry), in this folder or else
    /// the open one.
    StartNewData(ShapeMenu, Option<PathBuf>),
    /// Make the file being named, with this name.
    Create(String),
    /// Start renaming this file or folder, in its own tile or row.
    StartRename(PathBuf),
    /// Give the file being renamed this name.
    RenameTo(String),
    /// Build the script crate in this folder.
    BuildScript(PathBuf),
    /// Open a file with the program the system uses for it.
    OpenExternal(PathBuf),
    /// Show a file or folder in the system's file manager.
    Reveal(PathBuf),
    /// Read the folders again now.
    Refresh,
    /// List the files that name this file or folder, in the Find Usages window.
    FindUsages(PathBuf),
    /// Ask before deleting these files and folders.
    AskDelete(Vec<PathBuf>),
    /// Move these files and folders into this folder, in one `asset.move`.
    Move(Vec<PathBuf>, PathBuf),
    /// Copy these files and folders beside themselves, in one `asset.duplicate`.
    Duplicate(Vec<PathBuf>),
    /// Save this object (and its children) as a new prefab in this folder.
    MakePrefab(bayleaf_core::StableId, PathBuf),
    /// Edit a game text table in the Game Text panel.
    OpenGameText(PathBuf),
    /// Edit an interface layout in the Interface panel.
    OpenInterface(PathBuf),
    /// Bring files from the system into this folder.
    Import(Vec<PathBuf>, PathBuf),
    /// Give the images, models and sounds in this folder the project's import defaults.
    ApplyImportDefaults(PathBuf),
    /// Give a folder a colour or a badge (what is `None` stays), through `project.folder.style`;
    /// then the keyboard goes back to the widget whose menu it was (`back_to`).
    StyleFolder {
        path: PathBuf,
        color: Option<FolderColor>,
        badge: Option<FolderBadge>,
        back_to: egui::Id,
    },
}

/// A change of the selected files and folders.
#[derive(Clone, Debug, PartialEq)]
enum Choice {
    /// This one alone (a click).
    Only(PathBuf),
    /// This one in or out (Ctrl+click, Space).
    Toggle(PathBuf),
    /// From the anchor to this one in the order shown (Shift+click, Shift+arrow); with `adds`
    /// (Ctrl too) added to those selected.
    Range { to: PathBuf, adds: bool },
    /// These (a selection rectangle, Ctrl+A).
    Set(Vec<PathBuf>),
}

/// A selection rectangle being drawn over the files: where the drag started, whether it adds to
/// the selection (Ctrl or Shift), and what was selected before it.
#[derive(Clone, Debug)]
struct Band {
    from: egui::Pos2,
    adds: bool,
    before: Vec<PathBuf>,
}

/// What the panel's parts ask for after drawing.
#[derive(Default)]
struct Outcome {
    action: Option<Action>,
    enter: Option<PathBuf>,
    /// The selection changes.
    choose: Option<Choice>,
    /// A file clicked (not only pressed to drag): the Inspector shows it.
    inspect: Option<PathBuf>,
    /// A file or folder has keyboard focus, so plain keys (Delete) are the panel's.
    focused: bool,
    /// The empty space between the files was clicked, or Escape pressed: nothing stays selected.
    deselect: bool,
    /// The files and folders shown, in order, with where each is drawn and its widget.
    shown: Vec<(PathBuf, egui::Rect, egui::Id)>,
    /// Pack commands asked for by the Packs menu.
    pack_changes: Vec<crate::packs_view::Change>,
    /// The file to reveal was drawn, given the keyboard and scrolled to.
    revealed: bool,
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let hide_extensions = crate::project_settings::current(editor).editor.hide_extensions;
    let mut view = std::mem::take(&mut editor.project);
    view.hide_extensions = hide_extensions;
    view.graph_domain = editor.session.graph().map(|g| g.graph.domain.clone());
    crate::packs_view::refresh(editor);
    view.packs = std::mem::take(&mut editor.packs);
    crate::usages_view::refresh(editor);
    view.usages = std::mem::take(&mut editor.usages);
    // A pack deleted or renamed elsewhere (or no pack at all) no longer filters the files.
    if view.pack_filter.as_deref().is_some_and(|pack| !view.packs.any() || (pack != BASE && view.packs.packs.list.iter().all(|p| p.name != pack))) {
        view.pack_filter = None;
    }
    if view.scanned.is_none() {
        view.engine = engine_root();
    }
    let root = project_root(editor, view.engine.as_deref());
    if view.root != root || view.scanned.is_none_or(|at| at.elapsed() > RESCAN_INTERVAL) {
        view.rescan(root);
        view.apply_styles(&bayleaf_engine::folder_styles::styles_of(&editor.session));
        view.shape_menus = shape_menus(editor);
        ui.ctx().request_repaint_after(RESCAN_INTERVAL);
    }
    view.sync_selection();
    if !view.tree.contains_key(&view.current) {
        view.current = view.root.clone().unwrap_or_default();
    }
    view.remember();
    // The mouse's back and forward buttons over the panel, or Alt+Left and Alt+Right while a file
    // or folder has the keyboard, go back and forth through the folders opened.
    let (back, forward) = ui.input_mut(|i| {
        let over = i.pointer.hover_pos().is_some_and(|p| ui.max_rect().contains(p));
        let keys = view.focused;
        (
            over && i.pointer.button_pressed(egui::PointerButton::Extra1) || keys && i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft),
            over && i.pointer.button_pressed(egui::PointerButton::Extra2) || keys && i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight),
        )
    });
    if back || forward {
        view.go(back);
        // The tile that had the keyboard may not be in this folder: the folder's contents take it.
        view.focus_contents = view.focused;
    }

    let mut outcome = Outcome::default();
    toolbar(ui, &mut view, &mut outcome);
    ui.separator();
    let selected_object = editor.selected.is_some();

    egui::Panel::left("project folders").resizable(true).default_size(170.0).min_size(90.0).frame(egui::Frame::new()).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::dense(ui);
            let slot = ui.painter().add(egui::Shape::Noop);
            let full_width = ui.max_rect().x_range();
            let mut rows = Vec::new();
            top_folders(ui, &view, &mut rows, &mut outcome);
            theme::stripes(ui, slot, rows.into_iter(), full_width);
        });
    });
    // A name being typed is drawn in its own tile; it is held apart while the files are drawn.
    let mut naming = view.naming.take();
    let files_area = egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin { left: 6, ..egui::Margin::ZERO })).show(ui, |ui| {
        let thumbnails = &mut editor.thumbnails;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| files(ui, &view, &mut naming, selected_object, thumbnails, &mut outcome));
    });
    view.naming = naming;
    let inspect_alone = view.apply_selection(&mut outcome);
    // Ctrl + mouse wheel over the files resizes the icons. egui reports it as a zoom gesture.
    if view.mode == ViewMode::Icons && files_area.response.contains_pointer() {
        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0 {
            view.icon_size = (view.icon() * zoom).clamp(ICON_MIN, ICON_MAX);
        }
    }

    if let Some(folder) = outcome.enter {
        view.current = folder;
        view.filter.clear();
    }
    view.settle_reveal(outcome.revealed);
    view.focused = outcome.focused;
    view.focus_contents = false;
    let many = view.selection.len() > 1;
    if inspect_alone && !many && outcome.inspect.is_none() {
        outcome.inspect = view.selected.clone();
    }
    editor.packs = std::mem::take(&mut view.packs);
    editor.usages = std::mem::take(&mut view.usages);
    editor.project = view;
    crate::packs_view::apply(editor, std::mem::take(&mut outcome.pack_changes));
    if outcome.deselect {
        editor.inspected_file = None;
    }
    if inspect_alone && many {
        // Several files take the Inspector from the objects, which then sums them up.
        editor.select_only(None);
        editor.inspected_file = None;
    }
    if let Some(path) = outcome.inspect {
        // A clicked file takes the Inspector from the selected objects.
        editor.select_only(None);
        editor.inspected_file = Some(crate::file_inspector::Inspected::new(path));
    }
    match outcome.action {
        Some(Action::OpenScene(path)) => editor.open_scene(&path),
        Some(Action::PlacePrefab(path)) => editor.place_prefab(&path),
        Some(Action::OpenPrefab(path)) => {
            // A prefab a merge left conflicts in is mended first.
            if crate::merge_window::conflicted(&path) {
                crate::merge_window::open(editor, &path);
            } else {
                editor.dispatch("prefab.open", &json!({ "path": path }), None);
            }
        }
        Some(Action::NewKeyframes(prefab)) => crate::timeline_view::new_for_prefab(editor, &prefab),
        Some(Action::CreateVariant(base)) => {
            let folder = base.parent().map(Path::to_path_buf).unwrap_or_default();
            let stem = base.file_stem().map_or_else(|| "Prefab".to_owned(), |s| s.to_string_lossy().into_owned());
            let path = new_prefab_path(&folder, &format!("{stem} Variant"));
            if editor.dispatch("prefab.variant.create", &json!({ "base": base, "path": path }), None).is_some() {
                editor.project.scanned = None;
                editor.project.selected = Some(path);
            }
        }
        Some(Action::CreateMaterialVariant(base)) => create_material_variant(editor, &base),
        Some(Action::OpenKeyframes(path)) => crate::timeline_view::open(editor, &path),
        Some(Action::OpenGraph(path)) => editor.open_graph(&path),
        Some(Action::SelectBase(variant)) => select_base(editor, &variant),
        Some(Action::StartNew(kind, folder)) => {
            let text = CREATABLE.iter().find(|(k, ..)| *k == kind).map_or("New Asset", |(.., start)| start).to_owned();
            start_naming(editor, kind, folder, None, text);
        }
        Some(Action::StartNewData(entry, folder)) => {
            let text = format!("New {}", entry.menu.last().map_or("Data File", String::as_str));
            start_naming(editor, AssetKind::DataFile, folder, Some(entry.path), text);
        }
        Some(Action::Create(name)) => {
            if let Some(naming) = editor.project.naming.take() {
                match create(editor, &naming, &name) {
                    Ok(made) => {
                        editor.project.scanned = None;
                        editor.project.selected = Some(made);
                    }
                    // Keep the field open with the reason, so the name can be fixed.
                    Err(error) => editor.project.naming = Some(Naming { error: Some(error), focused: false, text: name, ..naming }),
                }
            }
        }
        Some(Action::OpenInterface(path)) => editor.open_interface(&path),
        Some(Action::OpenGameText(path)) => editor.open_game_text(&path),
        Some(Action::Import(files, folder)) => {
            // Only into the project; a drop on the engine's folders goes to the open project folder.
            let folder = editor.project.is_in_project(&folder).then_some(folder);
            crate::file_drop::bring_in(editor, files, folder, crate::file_drop::Place::Project);
            editor.project.scanned = None;
        }
        Some(Action::MakePrefab(object, folder)) => {
            let name = editor.session.scene().name(object).unwrap_or("Prefab").to_owned();
            let path = new_prefab_path(&folder, &name);
            if editor.dispatch("scene.prefab.create", &json!({ "id": object, "path": path }), None).is_some() {
                editor.project.scanned = None;
                editor.project.current = folder;
                editor.project.selected = Some(path);
            }
        }
        Some(Action::StartRename(path)) => {
            // The name is typed in the file's own tile: open the folder that lists it.
            if let Some(parent) = path.parent() {
                editor.project.current = parent.to_path_buf();
            }
            editor.project.filter.clear();
            let full = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // With extensions hidden, only the name before the extension is typed; the extension stays.
            let (text, hidden) = match full.rfind('.').filter(|&dot| dot > 0 && editor.project.hide_extensions && path.is_file()) {
                Some(dot) => (full[..dot].to_owned(), Some(full[dot..].to_owned())),
                None => (full, None),
            };
            editor.project.selected = Some(path.clone());
            editor.project.naming = Some(Naming { target: NameTarget::Rename { path, hidden }, text, focused: false, error: None });
        }
        Some(Action::RenameTo(name)) => {
            if let Some(naming) = editor.project.naming.take()
                && let NameTarget::Rename { path, hidden } = &naming.target
            {
                let full = format!("{name}{}", hidden.as_deref().unwrap_or_default());
                match editor.dispatch("asset.rename", &json!({ "path": path, "name": full }), None) {
                    Some(done) => {
                        editor.status = crate::usages_view::with_mended(std::mem::take(&mut editor.status), &done);
                        let renamed = PathBuf::from(done["path"].as_str().unwrap_or_default());
                        editor.project.scanned = None;
                        editor.project.selected = Some(renamed.clone());
                        if editor.inspected_file.as_ref().is_some_and(|f| f.path == *path) {
                            editor.inspected_file = Some(crate::file_inspector::Inspected::new(renamed));
                        }
                    }
                    None => {
                        let error = editor.status.clone();
                        editor.project.naming = Some(Naming { error: Some(error), focused: false, text: name, ..naming });
                    }
                }
            }
        }
        Some(Action::OpenExternal(path)) => {
            if let Err(error) = system_open(&path, false) {
                editor.status = crate::i18n::tf("Could not open {path}: {error}", &[("path", &path.display().to_string()), ("error", &error.to_string())]);
            }
        }
        Some(Action::Reveal(path)) => {
            if let Err(error) = system_open(&path, true) {
                editor.status = crate::i18n::tf("Could not show {path}: {error}", &[("path", &path.display().to_string()), ("error", &error.to_string())]);
            }
        }
        Some(Action::Refresh) => editor.project.scanned = None,
        Some(Action::ApplyImportDefaults(folder)) => {
            if let Some(done) = editor.dispatch("asset.importSettings.applyDefaults", &json!({ "folder": folder }), None) {
                let count = done["changed"].as_array().map_or(0, Vec::len);
                editor.status = crate::i18n::tn(count as u64, "Import defaults given to 1 file", "Import defaults given to {n} files");
                // The Inspector shows the file's settings as they are now.
                if let Some(file) = editor.inspected_file.as_ref().map(|f| f.path.clone()) {
                    editor.inspected_file = Some(crate::file_inspector::Inspected::new(file));
                }
            }
        }
        Some(Action::StyleFolder { path, color, badge, back_to }) => style_folder(editor, ui.ctx(), &path, color, badge, back_to),
        Some(Action::AskDelete(paths)) => editor.project.deleting = paths,
        Some(Action::FindUsages(path)) => editor.usages.finding = Some(path),
        Some(Action::Move(paths, folder)) => move_files(editor, paths, &folder),
        Some(Action::Duplicate(paths)) => {
            if let Some(done) = editor.dispatch("asset.duplicate", &json!({ "paths": paths }), None) {
                let copies: Vec<PathBuf> = done["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(PathBuf::from).collect();
                editor.status = crate::i18n::tn(copies.len() as u64, "Made 1 copy", "Made {n} copies");
                editor.project.set_selection(copies, None);
                editor.project.scanned = None;
            }
        }
        Some(Action::BuildScript(dir)) => editor.build_script(&dir),
        Some(Action::AddScript(module)) => {
            if let Some(id) = editor.selected {
                editor.dispatch("scene.script.add", &json!({ "id": id, "module": module }), None);
            }
        }
        Some(Action::AddToGraph(path)) => crate::graph_view::offer_file(editor, path),
        None => {}
    }
    delete_dialog(editor, ui.ctx());
    crate::usages_view::window(editor, ui.ctx());
}

/// Gives a folder a colour or a badge (what is `None` stays) through `project.folder.style`, says
/// so in the status bar, and gives the keyboard back to `back_to`, the widget whose menu it was, so
/// the folder's name, now with its colour and badge, is read again.
fn style_folder(editor: &mut Editor, ctx: &egui::Context, path: &Path, color: Option<FolderColor>, badge: Option<FolderBadge>, back_to: egui::Id) {
    let mut params = json!({ "path": path });
    if let Some(color) = color {
        params["color"] = json!(color.key());
    }
    if let Some(badge) = badge {
        params["badge"] = json!(badge.key());
    }
    if let Some(done) = editor.dispatch("project.folder.style", &params, None) {
        let style = FolderStyle {
            color: done["color"].as_str().and_then(FolderColor::from_key).unwrap_or_default(),
            badge: done["badge"].as_str().and_then(FolderBadge::from_key).unwrap_or_default(),
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        editor.status = match crate::folder_icon::described(style) {
            Some(look) => crate::i18n::tf("{folder}: {look}", &[("folder", &name), ("look", &look)]),
            None => crate::i18n::tf("{folder}: drawn as every folder", &[("folder", &name)]),
        };
        editor.project.scanned = None;
    }
    ctx.memory_mut(|m| m.request_focus(back_to));
}

/// Asks before files and folders go to the Recycle Bin, naming them (a few, and how many more). The
/// confirm button has focus, so Enter deletes and Escape cancels. Several go in one `asset.delete`.
fn delete_dialog(editor: &mut Editor, ctx: &egui::Context) {
    let paths = editor.project.deleting.clone();
    let Some(first) = paths.first().cloned() else { return };
    let t = theme::tokens_for(ctx);
    let name_of = |path: &Path| path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let name = name_of(&first);
    let count = paths.len();
    let mut confirmed = false;
    let mut cancelled = false;
    let modal = egui::Modal::new(egui::Id::unique("delete asset")).show(ctx, |ui| {
        ui.set_max_width(420.0);
        if count == 1 {
            ui.heading(tl("Move to the Recycle Bin?"));
            ui.add_space(theme::GAP);
            let what = if first.is_dir() { crate::i18n::tf("The folder {name} and everything in it", &[("name", &name.to_string())]) } else { name.clone() };
            ui.add(egui::Label::new(egui::RichText::new(what).color(t.text)).wrap());
            ui.label(egui::RichText::new(tl("You can restore it from the Recycle Bin.")).color(t.text_muted));
        } else {
            ui.heading(crate::i18n::tn(count as u64, "Move 1 item to the Recycle Bin?", "Move {n} items to the Recycle Bin?"));
            ui.add_space(theme::GAP);
            for path in paths.iter().take(SHOWN_NAMES) {
                let what = if path.is_dir() { crate::i18n::tf("The folder {name} and everything in it", &[("name", &name_of(path))]) } else { name_of(path) };
                ui.add(egui::Label::new(egui::RichText::new(what).color(t.text)).truncate());
            }
            if count > SHOWN_NAMES {
                let more = (count - SHOWN_NAMES) as u64;
                ui.label(egui::RichText::new(crate::i18n::tn(more, "and 1 more", "and {n} more")).color(t.text));
            }
            ui.label(egui::RichText::new(tl("You can restore them from the Recycle Bin.")).color(t.text_muted));
        }
        ui.add_space(theme::GAP * 2.0);
        ui.horizontal(|ui| {
            let delete = ui.add(egui::Button::new(egui::RichText::new(tl("Move to Recycle Bin")).color(t.on_accent)).fill(t.accent));
            // Focus starts on the confirm button once; Tab still reaches Cancel.
            let opened = egui::Id::unique("delete asset focused");
            if !ui.ctx().data(|d| d.get_temp::<bool>(opened).unwrap_or(false)) {
                delete.request_focus();
                ui.ctx().data_mut(|d| d.insert_temp(opened, true));
            }
            confirmed = delete.clicked();
            cancelled = ui.button(tl("Cancel")).clicked();
        });
    });
    if !(modal.should_close() || cancelled || confirmed) {
        return;
    }
    editor.project.deleting.clear();
    ctx.data_mut(|d| d.remove::<bool>(egui::Id::unique("delete asset focused")));
    if !confirmed {
        return;
    }
    #[cfg(test)]
    let permanent = editor.project.delete_permanently;
    #[cfg(not(test))]
    let permanent = false;
    let params = if count == 1 { json!({ "path": first, "permanent": permanent }) } else { json!({ "paths": paths, "permanent": permanent }) };
    if editor.dispatch("asset.delete", &params, None).is_some() {
        editor.project.scanned = None;
        let gone = |p: &Path| paths.iter().any(|d| p.starts_with(d));
        editor.project.selection.retain(|s| !gone(s));
        if editor.project.selected.as_deref().is_some_and(gone) {
            editor.project.selected = editor.project.selection.last().cloned();
        }
        if editor.inspected_file.as_ref().is_some_and(|f| gone(&f.path)) {
            editor.inspected_file = None;
        }
        editor.status = if count == 1 {
            crate::i18n::tf("Moved {name} to the Recycle Bin.", &[("name", &name.to_string())])
        } else {
            crate::i18n::tn(count as u64, "Moved 1 item to the Recycle Bin.", "Moved {n} items to the Recycle Bin.")
        };
    }
}

/// Most names a question about several files lists; the rest are counted.
const SHOWN_NAMES: usize = 8;

/// The Inspector while several files and folders are selected in the Project panel: how many, of
/// which kinds, and their names (the first few).
pub(crate) fn selection_summary(editor: &Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    let selection = &editor.project.selection;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(crate::i18n::tn(selection.len() as u64, "1 item selected", "{n} items selected")).heading());
        ui.add_space(theme::GAP);
        let mut kinds: BTreeMap<&'static str, usize> = BTreeMap::new();
        for path in selection {
            let kind = if path.join("Cargo.toml").is_file() {
                Kind::ScriptSource
            } else if path.is_dir() {
                Kind::Folder
            } else {
                Kind::of(path)
            };
            *kinds.entry(kind.label()).or_default() += 1;
        }
        for (kind, count) in kinds {
            ui.label(egui::RichText::new(crate::i18n::tf("{kind}: {count}", &[("kind", tl(kind)), ("count", &count.to_string())])).color(t.text));
        }
        ui.add_space(theme::GAP);
        for path in selection.iter().take(SHOWN_NAMES) {
            let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
            ui.add(egui::Label::new(egui::RichText::new(name).color(t.text_muted)).truncate());
        }
        if selection.len() > SHOWN_NAMES {
            let more = (selection.len() - SHOWN_NAMES) as u64;
            ui.label(egui::RichText::new(crate::i18n::tn(more, "and 1 more", "and {n} more")).color(t.text_muted));
        }
        ui.add_space(theme::GAP);
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl("Delete, Duplicate and dragging onto a folder act on all of them; click one to see it alone."))
                    .small()
                    .color(t.text_muted),
            )
            .wrap(),
        );
    });
}

/// Moves files and folders into `folder` in one `asset.move`, says so, and keeps them selected
/// where they went; the Inspector follows a file it showed.
pub(crate) fn move_files(editor: &mut Editor, paths: Vec<PathBuf>, folder: &Path) {
    let Some(done) = editor.dispatch("asset.move", &json!({ "paths": paths, "folder": folder }), None) else { return };
    let moved: Vec<PathBuf> = done["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(PathBuf::from).collect();
    let name = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
    let status = crate::i18n::tn(moved.len() as u64, "Moved 1 item to {folder}", "Moved {n} items to {folder}").replace("{folder}", &name);
    editor.status = crate::usages_view::with_mended(status, &done);
    if let Some(shown) = editor.inspected_file.as_ref().map(|f| f.path.clone())
        && let Some(at) = paths.iter().position(|p| *p == shown)
        && let Some(to) = moved.get(at)
    {
        editor.inspected_file = Some(crate::file_inspector::Inspected::new(to.clone()));
    }
    editor.project.set_selection(moved, None);
    editor.project.scanned = None;
}

/// The name field in a tile or row, `width` wide. It takes focus with the name selected (a file's
/// name without its extension), so typing replaces it. Enter confirms; Escape cancels; clicking
/// elsewhere confirms a rename and cancels a new asset, which nothing has been written for yet.
/// Why a name was refused shows just under the field.
fn name_field(ui: &mut egui::Ui, naming: &mut Option<Naming>, width: f32, outcome: &mut Outcome) {
    let Some(name) = naming.as_mut() else { return };
    let t = theme::tokens(ui);
    let label = match &name.target {
        NameTarget::New { kind, .. } => crate::i18n::tf("Name of the new {kind}", &[("kind", (tl(kind_name(*kind))))]),
        NameTarget::Rename { path, .. } => {
            crate::i18n::tf("New name of {name}", &[("name", &(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string())])
        }
    };
    // A short name sits in the middle; a longer one starts at the left, so the field scrolls to
    // keep what is typed in sight (a centred one would run off both ends).
    let font = egui::TextStyle::Body.resolve(ui.style());
    let wide = ui.fonts_mut(|f| f.layout_no_wrap(name.text.clone(), font, t.text).size().x) > width - 12.0;
    let align = if wide { egui::Align2::LEFT_CENTER } else { egui::Align2::CENTER_CENTER };
    let field = ui.add_sized([width, LIST_ROW + 2.0], egui::TextEdit::singleline(&mut name.text).margin(egui::vec2(4.0, 1.0)).align(align));
    ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(label));
    if let Some(error) = &name.error {
        ui.painter().rect_stroke(field.rect, theme::RADIUS, egui::Stroke::new(1.5, t.error), egui::StrokeKind::Outside);
        egui::Area::new(field.id.with("problem")).order(egui::Order::Foreground).fixed_pos(field.rect.left_bottom() + egui::vec2(0.0, 4.0)).show(
            ui.ctx(),
            |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(280.0);
                    ui.add(egui::Label::new(egui::RichText::new(error).color(t.text)).wrap());
                });
            },
        );
    }
    if !name.focused {
        field.request_focus();
        // A file's name is selected without its extension; a folder's or a new asset's whole.
        let selected = match &name.target {
            NameTarget::Rename { path, hidden: None } if path.is_file() => {
                name.text.rfind('.').filter(|&dot| dot > 0).map_or(name.text.chars().count(), |dot| name.text[..dot].chars().count())
            }
            _ => name.text.chars().count(),
        };
        if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), field.id) {
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(selected))));
            state.store(ui.ctx(), field.id);
        }
        name.focused = true;
        return;
    }
    if !field.lost_focus() {
        return;
    }
    let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    let text = name.text.trim().to_owned();
    match (&name.target, enter, escape) {
        (_, _, true) | (NameTarget::New { .. }, false, false) => *naming = None,
        (NameTarget::New { .. }, true, _) => outcome.action = Some(Action::Create(text)),
        (NameTarget::Rename { .. }, ..) => outcome.action = Some(Action::RenameTo(text)),
    }
}

/// Makes the asset being named, through `asset.create`, and opens what has an editor here: a
/// graph in the graph editor; a Rust script starts building. Returns the new file or folder, or
/// why it was not made.
/// Starts naming a new asset of `kind` (a data file of `shape`, when given) with `text` in `folder`,
/// or else in the open one. New files go into the project only, never into the engine's folder.
fn start_naming(editor: &mut Editor, kind: AssetKind, folder: Option<PathBuf>, shape: Option<String>, text: String) {
    let project = &editor.project;
    let folder = folder
        .filter(|f| project.is_in_project(f))
        .unwrap_or_else(|| if project.in_project() { project.current.clone() } else { project.root.clone().unwrap_or_default() });
    if !folder.as_os_str().is_empty() {
        // The new name is typed where the files are shown: open the folder it goes into.
        editor.project.current = folder.clone();
        editor.project.naming = Some(Naming { target: NameTarget::New { kind, folder, shape }, text, focused: false, error: None });
    }
}

fn create(editor: &mut Editor, naming: &Naming, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a name first.".to_owned());
    }
    let NameTarget::New { kind, folder, shape } = &naming.target else { return Err("this name is not for a new asset".to_owned()) };
    if *kind != AssetKind::Script && !bayleaf_engine::asset_cmds::valid_file_name(name) {
        return Err(r#"A name may have up to 100 characters and none of / \ : * ? " < > |."#.to_owned());
    }
    let mut params = json!({ "kind": kind, "folder": folder, "name": name });
    if let Some(shape) = shape {
        params["shape"] = json!(shape);
    }
    let made = editor.dispatch("asset.create", &params, None).ok_or_else(|| editor.status.clone())?;
    let path = PathBuf::from(made["path"].as_str().unwrap_or_default());
    match kind {
        AssetKind::Material | AssetKind::VisualScript | AssetKind::AnimationStates | AssetKind::BehaviourTree => editor.open_graph(&path),
        AssetKind::Script => editor.build_script(&path),
        // An Input Map opens in the Inspector, where its actions are edited.
        AssetKind::InputMap
        | AssetKind::Lighting
        | AssetKind::PostProcessing
        | AssetKind::InterfaceStyle
        | AssetKind::DataShape
        | AssetKind::DataFile
        | AssetKind::Enum
        | AssetKind::CameraPicture
        | AssetKind::MaterialVariant => {
            editor.inspect_file(path.clone());
        }
        AssetKind::Interface => editor.open_interface(&path),
        AssetKind::GameText => editor.open_game_text(&path),
        AssetKind::Folder | AssetKind::Scene => {}
    }
    Ok(path)
}

/// Breadcrumbs to the open folder on the left; view switch and a compact search on the right.
fn toolbar(ui: &mut egui::Ui, view: &mut ProjectView, outcome: &mut Outcome) {
    let t = theme::tokens(ui);
    ui.horizontal(|ui| {
        // A slim bar: list-row height, thin slider rail, small handle.
        let s = ui.spacing_mut();
        s.item_spacing.x = 2.0;
        s.interact_size.y = LIST_ROW;
        s.button_padding = egui::vec2(6.0, 1.0);
        s.slider_rail_height = 3.0;
        // New files are made in the project only.
        let can_create = view.root.is_some();
        ui.add_enabled_ui(can_create, |ui| {
            create_menu(ui, &view.shape_menus, outcome);
        });
        // The first crumb names the top folder: Project or Engine.
        match view.top_of(&view.current).map(|(name, root)| (name, root.to_path_buf())) {
            Some((top, root)) => {
                let mut crumbs: Vec<PathBuf> = view.current.ancestors().take_while(|p| p.starts_with(&root)).map(Path::to_path_buf).collect();
                crumbs.reverse();
                for (i, crumb) in crumbs.iter().enumerate() {
                    if i > 0 {
                        ui.label(egui::RichText::new("/").color(t.text_muted));
                    }
                    let name = if i == 0 {
                        top.to_owned()
                    } else {
                        crumb.file_name().map_or_else(|| crumb.display().to_string(), |n| n.to_string_lossy().into_owned())
                    };
                    if ui.add(egui::Button::new(name).frame_when_inactive(false).small()).on_hover_text(crumb.display().to_string()).clicked() {
                        outcome.enter = Some(crumb.clone());
                    }
                }
            }
            None => {
                ui.label(egui::RichText::new(tl("Project")).small().color(t.text));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            toolbar_right(ui, view);
        });
    });
}

fn create_menu(ui: &mut egui::Ui, shapes: &[ShapeMenu], outcome: &mut Outcome) {
    let create = ui.menu_button("+", |ui| create_panel(ui, None, shapes, outcome));
    ui.ctx().accesskit_node_builder(create.response.id, |node| node.set_label("Create asset"));
    create.response.on_hover_text(tl("Create a folder, scene, material or script in the open folder"));
}

/// Width of the Create menu and its groups: rows that grow would take all the room a menu offers.
const CREATE_WIDTH: f32 = 300.0;

/// The kinds of asset that can be made, each with its icon and what it is: Folder and Scene, a
/// submenu for each group ([`CREATE_GROUPS`]), then the data files of the shapes that name a menu
/// path, in submenus by it. Choosing one starts naming it in `folder` (the open folder when
/// `None`); nothing is written before the name.
fn create_panel(ui: &mut egui::Ui, folder: Option<&Path>, shapes: &[ShapeMenu], outcome: &mut Outcome) {
    let t = theme::tokens(ui);
    ui.set_width(CREATE_WIDTH);
    ui.label(egui::RichText::new(tl("Create")).small().color(t.text_muted));
    for (kind, _, title, what, _) in CREATABLE.iter().filter(|(_, group, ..)| group.is_none()) {
        create_row(ui, *kind, title, what, folder, outcome);
    }
    ui.separator();
    for (group, holds) in CREATE_GROUPS {
        // Room where the kinds have their icon, so every title starts in one column.
        let room = egui::Atom::paint(egui::vec2(22.0, 22.0), |_, _| {});
        let button = ui.menu_button((room, two_lines(ui, tl(group), tl(holds))), |ui| {
            ui.set_width(CREATE_WIDTH);
            for (kind, _, title, what, _) in CREATABLE.iter().filter(|(_, g, ..)| *g == Some(group)) {
                create_row(ui, *kind, title, what, folder, outcome);
            }
        });
        ui.ctx().accesskit_node_builder(button.response.id, |node| {
            node.set_label(tl(group));
            node.set_description(tl(holds).to_owned());
        });
    }
    if !shapes.is_empty() {
        ui.separator();
        let all: Vec<&ShapeMenu> = shapes.iter().collect();
        shape_tree(ui, &all, 0, folder, outcome);
    }
}

/// The data shapes' entries at menu depth `depth`: their submenus first, by name, then the entries
/// that end here, each making a data file of its shape.
fn shape_tree(ui: &mut egui::Ui, shapes: &[&ShapeMenu], depth: usize, folder: Option<&Path>, outcome: &mut Outcome) {
    let mut submenus: Vec<&str> = shapes.iter().filter(|s| s.menu.len() > depth + 1).map(|s| s.menu[depth].as_str()).collect();
    submenus.sort_unstable();
    submenus.dedup();
    for name in submenus {
        let inside: Vec<&ShapeMenu> = shapes.iter().copied().filter(|s| s.menu.len() > depth + 1 && s.menu[depth] == name).collect();
        let room = egui::Atom::paint(egui::vec2(22.0, 22.0), |_, _| {});
        ui.menu_button((room, name), |ui| {
            ui.set_width(CREATE_WIDTH);
            shape_tree(ui, &inside, depth + 1, folder, outcome);
        });
    }
    for shape in shapes.iter().filter(|s| s.menu.len() == depth + 1) {
        let t = theme::tokens(ui);
        let title = shape.menu[depth].as_str();
        // The shape's own description, else which shape it is.
        let what = if shape.description.is_empty() { crate::i18n::tf("A data file of {shape}", &[("shape", &shape.path)]) } else { shape.description.clone() };
        let icon = egui::Atom::paint(egui::vec2(22.0, 22.0), move |ui, args| paint_icon(ui.painter(), args.rect, Kind::DataFile, t));
        let job = two_lines(ui, title, &what);
        let button = ui.add(egui::Button::new((icon, job, egui::Atom::grow())).frame_when_inactive(false).min_size(egui::vec2(CREATE_WIDTH, 36.0)));
        ui.ctx().accesskit_node_builder(button.id, |node| {
            node.set_label(crate::i18n::tf("New {title}", &[("title", title)]));
            node.set_description(what.clone());
        });
        let button = button.on_hover_text(crate::i18n::tf("A data file of {shape}", &[("shape", &shape.path)]));
        if button.clicked() {
            outcome.action = Some(Action::StartNewData((*shape).clone(), folder.map(Path::to_path_buf)));
            ui.close();
        }
    }
}

/// A title over a small muted line saying what it is.
fn two_lines(ui: &egui::Ui, title: &str, what: &str) -> egui::text::LayoutJob {
    let t = theme::tokens(ui);
    let mut job = egui::text::LayoutJob::default();
    job.append(title, 0.0, egui::TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), t.text));
    job.append("\n", 0.0, egui::TextFormat::default());
    job.append(what, 0.0, egui::TextFormat::simple(egui::TextStyle::Small.resolve(ui.style()), t.text_muted));
    job
}

/// One kind in the Create menu: its icon, its name and what it is.
fn create_row(ui: &mut egui::Ui, kind: AssetKind, title: &str, what: &str, folder: Option<&Path>, outcome: &mut Outcome) {
    let t = theme::tokens(ui);
    let (title, what) = (tl(title), tl(what));
    let icon = egui::Atom::paint(egui::vec2(22.0, 22.0), move |ui, args| paint_icon(ui.painter(), args.rect, kind_icon(kind), t));
    let job = two_lines(ui, title, what);
    let button = ui.add(egui::Button::new((icon, job, egui::Atom::grow())).frame_when_inactive(false).min_size(egui::vec2(CREATE_WIDTH, 36.0)));
    // The name says what is made; the description follows.
    ui.ctx().accesskit_node_builder(button.id, |node| {
        node.set_label(crate::i18n::tf("New {title}", &[("title", title)]));
        node.set_description(what.to_owned());
    });
    if button.clicked() {
        outcome.action = Some(Action::StartNew(kind, folder.map(Path::to_path_buf)));
        ui.close();
    }
}

/// View switch, icon size and search, laid out from the right.
fn toolbar_right(ui: &mut egui::Ui, view: &mut ProjectView) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let search = ui.add_sized([SEARCH_WIDTH, LIST_ROW], egui::TextEdit::singleline(&mut view.filter).hint_text(tl("Search")).align(egui::Align2::LEFT_CENTER));
    ui.ctx().accesskit_node_builder(search.id, |node| node.set_label("Search project files"));
    // A short icon-size slider; Ctrl+mouse wheel over the files does the same.
    let mut size = view.icon();
    ui.spacing_mut().slider_width = SLIDER_WIDTH;
    let slider = ui.add_enabled(
        view.mode == ViewMode::Icons,
        egui::Slider::new(&mut size, ICON_MIN..=ICON_MAX)
            .show_value(false)
            .logarithmic(true)
            .handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.5 }),
    );
    ui.ctx().accesskit_node_builder(slider.id, |node| node.set_label("Icon size"));
    if slider.on_hover_text(tl("Icon size (Ctrl + mouse wheel)")).changed() {
        view.icon_size = size;
    }
    for (mode, label) in [(ViewMode::List, "List"), (ViewMode::Icons, "Icons")] {
        if ui
            .add(egui::Button::selectable(view.mode == mode, label).small())
            .on_hover_text(crate::i18n::tf("Show files as {view}", &[("view", &tl(label).to_lowercase().to_string())]))
            .clicked()
        {
            view.mode = mode;
        }
    }
    pack_filter(ui, view);
    unused_filter(ui, view);
    // How many are selected, read out as it changes, while there are several.
    if view.selection.len() > 1 {
        let t = theme::tokens(ui);
        let said = crate::i18n::tn(view.selection.len() as u64, "1 item selected", "{n} items selected");
        let label = ui.label(egui::RichText::new(said).small().color(t.text_muted));
        ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
    }
}

/// Chooses a pack whose files alone show, when the project names packs.
fn pack_filter(ui: &mut egui::Ui, view: &mut ProjectView) {
    if !view.packs.any() {
        return;
    }
    let every = tl("Every pack");
    let shown = match view.pack_filter.as_deref() {
        None => every.to_owned(),
        Some(BASE) => tl(BASE).to_owned(),
        Some(pack) => pack.to_owned(),
    };
    let names: Vec<String> = std::iter::once(BASE.to_owned()).chain(view.packs.packs.list.iter().map(|p| p.name.clone())).collect();
    let combo = craft_ui::ComboBox::from_id_salt("pack filter").width(110.0).selected_text(shown.clone()).show_ui(ui, |ui| {
        if ui.selectable_label(view.pack_filter.is_none(), every).clicked() {
            view.pack_filter = None;
        }
        for name in names {
            let label = if name == BASE { tl(BASE).to_owned() } else { name.clone() };
            if ui.selectable_label(view.pack_filter.as_deref() == Some(name.as_str()), label).clicked() {
                view.pack_filter = Some(name);
            }
        }
    });
    let spoken = crate::i18n::tf("{pack}, the pack whose files show", &[("pack", &shown)]);
    ui.ctx().accesskit_node_builder(combo.response.id, |node| node.set_label(spoken));
    combo.response.on_hover_text(tl("Show only the files a pack holds"));
}

/// Unused Files: shows only the project's files no other file names, from every folder; off again
/// shows the open folder.
fn unused_filter(ui: &mut egui::Ui, view: &mut ProjectView) {
    if view.root.is_none() {
        return;
    }
    let toggle = ui.add(egui::Button::selectable(view.show_unused, tl("Unused Files")).small()).on_hover_text(tl(
        "Show Unused Files: only the files no other file of the project names (scripts, game text and the scenes the game takes are left out)",
    ));
    if toggle.clicked() {
        view.show_unused = !view.show_unused;
    }
}

/// The two top folders: Project (open) and Engine (closed until opened).
fn top_folders(ui: &mut egui::Ui, view: &ProjectView, rows: &mut Vec<egui::Rect>, outcome: &mut Outcome) {
    let project = view.root.clone().unwrap_or_default();
    let tops = [("Project", Some(project), true), ("Engine", view.engine.clone(), false)];
    for (name, dir, open) in tops {
        let Some(dir) = dir else { continue };
        let at_top = view.current == dir;
        let id = ui.make_persistent_id(("project top folder", name));
        let hover = if dir.as_os_str().is_empty() { "No project folder: open or save a scene".to_owned() } else { dir.display().to_string() };
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            id,
            open || view.current.starts_with(&dir) && !dir.as_os_str().is_empty(),
        );
        if view.reveals_inside(&dir) {
            state.set_open(true);
        }
        let expanded = state.is_open();
        state
            .show_header(ui, |ui| {
                let response = folder_row(ui, name, at_top, expanded, FolderStyle::default()).on_hover_text(hover);
                object_drop(ui, &response, &dir, outcome);
                asset_drop(ui, &response, view, &dir, outcome);
                folder_menu(&response, view, &dir, outcome);
                if response.clicked() {
                    outcome.enter = Some(dir.clone());
                }
                rows.push(response.rect);
            })
            .body(|ui| folder_tree(ui, view, &dir, rows, outcome));
    }
}

fn folder_tree(ui: &mut egui::Ui, view: &ProjectView, dir: &Path, rows: &mut Vec<egui::Rect>, outcome: &mut Outcome) {
    if dir.as_os_str().is_empty() {
        return;
    }
    // The engine's folder is listed only at the top, never inside the project.
    let folders = view.tree.get(dir).map_or(&[][..], Vec::as_slice).iter().filter(|e| e.kind == Kind::Folder && Some(&e.path) != view.engine.as_ref());
    for entry in folders {
        let has_subfolders = view.tree.get(&entry.path).is_some_and(|children| children.iter().any(|c| c.kind == Kind::Folder));
        let is_current = view.current == entry.path;
        if has_subfolders {
            let id = ui.make_persistent_id(("project folder", &entry.path));
            let open_by_default = view.current.starts_with(&entry.path);
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open_by_default);
            // The folders holding a file revealed open, so the folder showing it is in the list.
            if view.reveals_inside(&entry.path) {
                state.set_open(true);
            }
            let expanded = state.is_open();
            state
                .show_header(ui, |ui| {
                    let response = folder_row(ui, &entry.name, is_current, expanded, entry.style);
                    object_drop(ui, &response, &entry.path, outcome);
                    asset_drop(ui, &response, view, &entry.path, outcome);
                    folder_menu(&response, view, &entry.path, outcome);
                    if response.clicked() {
                        outcome.enter = Some(entry.path.clone());
                    }
                    rows.push(response.rect);
                })
                .body(|ui| folder_tree(ui, view, &entry.path, rows, outcome));
        } else {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                let response = folder_row(ui, &entry.name, is_current, false, entry.style);
                object_drop(ui, &response, &entry.path, outcome);
                asset_drop(ui, &response, view, &entry.path, outcome);
                folder_menu(&response, view, &entry.path, outcome);
                if response.clicked() {
                    outcome.enter = Some(entry.path.clone());
                }
                rows.push(response.rect);
            });
        }
    }
}

/// An object dragged from the hierarchy onto a folder (a row, a tile, or the open folder's free
/// space) becomes a prefab in it: the folder is ringed while the object is over it.
fn object_drop(ui: &egui::Ui, response: &egui::Response, folder: &Path, outcome: &mut Outcome) {
    // Files from the system come into the folder the same way.
    if let Some(files) = crate::file_drop::take(ui, response.interact_rect) {
        outcome.action = Some(Action::Import(files, folder.to_path_buf()));
        return;
    }
    let Some(object) = crate::hierarchy::dragged_object(ui.ctx()) else { return };
    // The visible part of the folder; egui does not count it as under the pointer while another
    // widget is being dragged.
    let area = response.interact_rect;
    if !ui.ctx().pointer_interact_pos().is_some_and(|p| area.contains(p)) {
        return;
    }
    let t = theme::tokens(ui);
    ui.painter().rect_stroke(response.rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        outcome.action = Some(Action::MakePrefab(object, folder.to_path_buf()));
    }
}

/// Files and folders dragged from the panel onto a folder (a row or a tile) move into it, all in
/// one `asset.move`: the folder is ringed and the pointer says Move while it takes them; while it
/// does not, the pointer says so and the status bar why.
fn asset_drop(ui: &egui::Ui, response: &egui::Response, view: &ProjectView, folder: &Path, outcome: &mut Outcome) {
    let Some(asset) = egui::DragAndDrop::payload::<DraggedAsset>(ui.ctx()) else { return };
    if !ui.ctx().pointer_interact_pos().is_some_and(|p| response.interact_rect.contains(p)) {
        return;
    }
    if let Some(reason) = move_refusal(view, &asset.paths, folder) {
        drop_feedback(ui.ctx(), egui::CursorIcon::NotAllowed, Some(tl(reason).to_owned()));
        return;
    }
    let t = theme::tokens(ui);
    ui.painter().rect_stroke(response.rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    drop_feedback(ui.ctx(), egui::CursorIcon::Move, None);
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        outcome.action = Some(Action::Move(asset.paths.clone(), folder.to_path_buf()));
    }
}

/// Why `folder` does not take `paths`, if it does not.
fn move_refusal(view: &ProjectView, paths: &[PathBuf], folder: &Path) -> Option<&'static str> {
    if !view.is_in_project(folder) {
        Some("Files move only into the project's folders")
    } else if paths.iter().any(|p| !view.is_in_project(p) || view.root.as_deref() == Some(p.as_path())) {
        Some("The engine's own files stay where they are")
    } else if paths.iter().any(|p| folder.starts_with(p)) {
        Some("A folder cannot go into itself or a folder inside it")
    } else if paths.iter().any(|p| p.parent() == Some(folder)) {
        Some("Already in this folder")
    } else {
        None
    }
}

/// A prefab file for an object named `name` in `folder` that is not there yet: `Crate.bprefab`,
/// then `Crate 2.bprefab`, … Characters file names cannot hold become `_`.
fn new_prefab_path(folder: &Path, name: &str) -> PathBuf {
    let extension = bayleaf_engine::prefab_cmds::PREFAB_EXTENSION;
    let clean: String =
        name.trim().chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    let stem = if clean.trim_matches('.').is_empty() { "Prefab".to_owned() } else { clean };
    (1..)
        .map(|n| folder.join(if n == 1 { format!("{stem}.{extension}") } else { format!("{stem} {n}.{extension}") }))
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join(format!("{stem}.{extension}")))
}

/// A folder in the tree: its icon (open while its folders show), then its name. A screen reader
/// hears its colour and badge after the name.
fn folder_row(ui: &mut egui::Ui, name: &str, selected: bool, open: bool, style: FolderStyle) -> egui::Response {
    let width = ui.available_width();
    let t = theme::tokens(ui);
    let icon = egui::Atom::paint(egui::vec2(14.0, 14.0), move |ui, args| crate::folder_icon::paint(ui.painter(), args.rect, open, style, t));
    let response = ui.add(egui::Button::selectable(selected, (icon, name, egui::Atom::grow())).truncate().min_size(egui::vec2(width, LIST_ROW)));
    let label = match crate::folder_icon::described(style) {
        Some(look) => format!("{name}, {look}"),
        None => name.to_owned(),
    };
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
    response
}

/// The open folder's entries, or every file matching the search.
/// Right-clicking the space between them opens the folder's menu.
fn files(ui: &mut egui::Ui, view: &ProjectView, naming: &mut Option<Naming>, selected_object: bool, thumbnails: &mut Thumbnails, outcome: &mut Outcome) {
    // Sensed before the files, so a file under the pointer takes the click instead. A drag that
    // starts on it draws a selection rectangle.
    let background = ui.interact(ui.max_rect(), egui::Id::unique("project files background"), egui::Sense::click_and_drag());
    background.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Folder contents"));
    if view.focus_contents {
        background.request_focus();
    }
    if background.has_focus() {
        // Escape clears the selection and leaves the keyboard here.
        ui.memory_mut(|m| m.set_focus_lock_filter(background.id, egui::EventFilter { escape: true, ..Default::default() }));
    }
    outcome.focused |= background.has_focus();
    file_entries(ui, view, naming, selected_object, thumbnails, outcome);
    // After the folder tiles, which take a drop onto them first.
    if !view.current.as_os_str().is_empty() {
        object_drop(ui, &background, &view.current, outcome);
    }
    let banding = band(ui, &background, view, outcome);
    let adds = ui.input(|i| i.modifiers.command || i.modifiers.shift);
    if background.clicked() && !adds {
        outcome.deselect = true;
    }
    selection_keys(ui, view, banding, outcome);
    if !view.current.as_os_str().is_empty() {
        folder_menu(&background, view, &view.current, outcome);
    }
}

/// The selection rectangle: a drag that starts on the space between the files draws it (in the
/// theme's accent, see-through, with an outline) and selects every file and folder it touches as it
/// grows; with Ctrl or Shift held they join those selected before. Escape puts the selection back
/// as it was. Returns whether one is being drawn.
fn band(ui: &egui::Ui, background: &egui::Response, view: &ProjectView, outcome: &mut Outcome) -> bool {
    let id = background.id.with("band");
    if background.drag_started_by(egui::PointerButton::Primary)
        && let Some(from) = ui.input(|i| i.pointer.press_origin())
    {
        let adds = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        ui.data_mut(|d| d.insert_temp(id, Band { from, adds, before: view.selection.clone() }));
    }
    let Some(band) = ui.data(|d| d.get_temp::<Band>(id)) else { return false };
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.data_mut(|d| d.remove::<Band>(id));
        outcome.choose = Some(Choice::Set(band.before));
        return true;
    }
    if !background.dragged() {
        // Released: what it touched stays selected.
        ui.data_mut(|d| d.remove::<Band>(id));
        return false;
    }
    let to = ui.ctx().pointer_interact_pos().unwrap_or(band.from);
    let area = egui::Rect::from_two_pos(band.from, to);
    let t = theme::tokens(ui);
    let painter = ui.painter();
    painter.rect_filled(area, 0.0, t.accent.gamma_multiply(0.15));
    painter.rect_stroke(area, 0.0, egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    let touched = outcome.shown.iter().filter(|(_, rect, _)| rect.intersects(area)).map(|(path, ..)| path.clone());
    let paths: Vec<PathBuf> = if band.adds { band.before.iter().cloned().chain(touched).collect() } else { touched.collect() };
    if paths != view.selection {
        outcome.choose = Some(Choice::Set(paths));
    }
    true
}

/// Keys while a file, a folder or the space between them has the keyboard: the arrows move the
/// keyboard to the next one (up and down by rows), Shift and an arrow also selects from the anchor
/// to it; Ctrl+A selects every one shown, Escape none, Ctrl+D copies those selected (or the one
/// with the keyboard).
fn selection_keys(ui: &mut egui::Ui, view: &ProjectView, banding: bool, outcome: &mut Outcome) {
    let at = outcome.shown.iter().position(|(_, _, id)| ui.memory(|m| m.has_focus(*id)));
    if !(view.focused || outcome.focused) {
        return;
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
        outcome.choose = Some(Choice::Set(outcome.shown.iter().map(|(path, ..)| path.clone()).collect()));
    }
    if !banding && view.focused && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        outcome.deselect = true;
        outcome.choose = None;
    }
    let Some(at) = at else { return };
    let here = outcome.shown[at].0.clone();
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) {
        let paths: Vec<PathBuf> = view.acting_on(&here).into_iter().filter(|p| view.is_in_project(p)).collect();
        if !paths.is_empty() {
            outcome.action = Some(Action::Duplicate(paths));
        }
    }
    let step = ui.input_mut(|i| {
        [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight].into_iter().find_map(|key| {
            // Shift first: a key without modifiers also matches one with Shift.
            if i.consume_key(egui::Modifiers::SHIFT, key) {
                Some((key, true))
            } else if i.consume_key(egui::Modifiers::NONE, key) {
                Some((key, false))
            } else {
                None
            }
        })
    });
    let Some((key, extends)) = step else { return };
    let Some(next) = neighbour(&outcome.shown, at, key) else { return };
    let (path, rect, id) = outcome.shown[next].clone();
    ui.memory_mut(|m| m.request_focus(id));
    ui.scroll_to_rect(rect, None);
    if extends {
        outcome.choose = Some(Choice::Range { to: path, adds: false });
    }
}

/// The file or folder an arrow key moves to from the one at `at`: the one before or after it for
/// Left and Right; for Up and Down, the nearest one across in the row above or below.
fn neighbour(shown: &[(PathBuf, egui::Rect, egui::Id)], at: usize, key: egui::Key) -> Option<usize> {
    let here = shown.get(at)?.1;
    match key {
        egui::Key::ArrowLeft => at.checked_sub(1),
        egui::Key::ArrowRight => (at + 1 < shown.len()).then_some(at + 1),
        egui::Key::ArrowUp | egui::Key::ArrowDown => {
            let up = key == egui::Key::ArrowUp;
            let beyond = |rect: &egui::Rect| if up { rect.center().y < here.top() } else { rect.center().y > here.bottom() };
            let distance = |y: f32| (y - here.center().y).abs();
            let row = shown.iter().map(|(_, rect, _)| rect).filter(|r| beyond(r)).map(|r| r.center().y).min_by(|a, b| distance(*a).total_cmp(&distance(*b)))?;
            shown
                .iter()
                .enumerate()
                .filter(|(_, (_, rect, _))| (rect.center().y - row).abs() < 1.0)
                .min_by(|(_, (_, a, _)), (_, (_, b, _))| (a.center().x - here.center().x).abs().total_cmp(&(b.center().x - here.center().x).abs()))
                .map(|(i, _)| i)
        }
        _ => None,
    }
}

fn file_entries(ui: &mut egui::Ui, view: &ProjectView, naming: &mut Option<Naming>, selected_object: bool, thumbnails: &mut Thumbnails, outcome: &mut Outcome) {
    if view.current.as_os_str().is_empty() {
        inspector::empty_state(ui, "No project folder", "Open or save a scene to see its folder here. The engine's own files are under Engine, on the left.");
        return;
    }
    let filter = view.filter.trim().to_lowercase();
    // The engine's folder is never a tile: it is chosen from the folder list only.
    // A Rust script is one entry: its built module beside its folder is not listed again.
    let shown = |e: &&Entry| Some(&e.path) != view.engine.as_ref() && !view.is_built_module(e);
    let entries: Vec<&Entry> = if filter.is_empty() && view.pack_filter.is_none() && !view.show_unused {
        view.tree.get(&view.current).map(|v| v.iter().filter(shown).collect()).unwrap_or_default()
    } else {
        // Search the top folder the open folder belongs to: the project, or the engine.
        let scope = view.top_of(&view.current).map(|(_, root)| root.to_path_buf()).unwrap_or_else(|| view.current.clone());
        let in_scope = |e: &&Entry| e.path.starts_with(&scope);
        let mut found: Vec<&Entry> = view
            .tree
            .values()
            .flatten()
            .filter(|e| e.kind != Kind::Folder && e.name.to_lowercase().contains(&filter) && view.in_pack_filter(e) && view.in_unused_filter(e))
            .filter(in_scope)
            .filter(shown)
            .collect();
        found.sort_by(|a, b| a.path.cmp(&b.path));
        found.dedup_by(|a, b| a.path == b.path);
        found
    };
    // A new asset being named shows first in the folder it goes into.
    let new_here = match naming.as_ref().map(|n| &n.target) {
        Some(NameTarget::New { kind, folder, .. }) if *folder == view.current && filter.is_empty() => Some(*kind),
        _ => None,
    };
    let renamed: Option<PathBuf> = match naming.as_ref().map(|n| &n.target) {
        Some(NameTarget::Rename { path, .. }) => Some(path.clone()),
        _ => None,
    };
    let renaming = |entry: &Entry| renamed.as_ref() == Some(&entry.path);
    if entries.is_empty() && new_here.is_none() {
        let (title, hint) = if view.show_unused && !view.usages.ready() {
            ("Looking for unused files", "The project's files are being read for the files they name.")
        } else if view.show_unused && filter.is_empty() && view.pack_filter.is_none() {
            ("No unused files", "Every file of these kinds is named by another file of the project.")
        } else if view.pack_filter.is_some() && filter.is_empty() {
            ("No files", "No file of the project is in this pack.")
        } else if filter.is_empty() {
            ("Empty folder", "Save files into this folder to see them here.")
        } else {
            ("No matches", "No file name contains the search text.")
        };
        inspector::empty_state(ui, title, hint);
        return;
    }
    match view.mode {
        ViewMode::Icons => {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let gap = if crate::personalization::current(ui.ctx()).compact { 2.0 } else { 4.0 };
                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                if let Some(kind) = new_here {
                    naming_tile(ui, kind_icon(kind), view.icon(), naming, outcome);
                }
                for entry in entries {
                    if renaming(entry) {
                        naming_tile(ui, entry.kind, view.icon(), naming, outcome);
                        continue;
                    }
                    let picture = picture(ui, thumbnails, entry);
                    let packs = view.packs_label(entry);
                    let response = tile(ui, entry, &picture, view.shows_selected(&entry.path), view.icon(), view.hide_extensions, packs.as_deref());
                    let response = with_packs(response, packs);
                    outcome.shown.push((entry.path.clone(), response.rect, response.id));
                    interact(ui, &response, view, entry, selected_object, outcome);
                    reveal_here(&response, view, entry, outcome);
                }
            });
        }
        ViewMode::List => {
            theme::dense(ui);
            let slot = ui.painter().add(egui::Shape::Noop);
            let full_width = ui.max_rect().x_range();
            let mut rows = Vec::new();
            if let Some(kind) = new_here {
                rows.push(naming_row(ui, kind_icon(kind), naming, outcome));
            }
            for entry in entries {
                if renaming(entry) {
                    rows.push(naming_row(ui, entry.kind, naming, outcome));
                    continue;
                }
                let picture = picture(ui, thumbnails, entry);
                let response = list_row(ui, entry, &picture, view.shows_selected(&entry.path), view.hide_extensions, view.packs_label(entry));
                rows.push(response.rect);
                outcome.shown.push((entry.path.clone(), response.rect, response.id));
                interact(ui, &response, view, entry, selected_object, outcome);
                reveal_here(&response, view, entry, outcome);
            }
            theme::stripes(ui, slot, rows.into_iter(), full_width);
        }
    }
}

/// A tile whose name is being typed: the icon, and the name field where the name goes.
fn naming_tile(ui: &mut egui::Ui, kind: Kind, icon_size: f32, naming: &mut Option<Naming>, outcome: &mut Outcome) {
    let t = theme::tokens(ui);
    let tile_size = tile_size(ui, icon_size);
    ui.allocate_ui_with_layout(tile_size, egui::Layout::top_down(egui::Align::Center), |ui| {
        ui.set_min_size(tile_size);
        ui.painter().rect_filled(ui.max_rect(), theme::RADIUS, t.surface_hover);
        let (icon, _) = ui.allocate_exact_size(egui::vec2(icon_size, icon_size + 6.0), egui::Sense::hover());
        paint_icon(ui.painter(), egui::Rect::from_min_size(icon.min + egui::vec2(0.0, 6.0), egui::vec2(icon_size, icon_size)), kind, t);
        name_field(ui, naming, tile_size.x - 4.0, outcome);
    });
}

/// A list row whose name is being typed: the icon, then the name field.
fn naming_row(ui: &mut egui::Ui, kind: Kind, naming: &mut Option<Naming>, outcome: &mut Outcome) -> egui::Rect {
    let t = theme::tokens(ui);
    ui.horizontal(|ui| {
        let (icon, _) = ui.allocate_exact_size(egui::vec2(14.0, LIST_ROW), egui::Sense::hover());
        paint_icon(ui.painter(), egui::Rect::from_center_size(icon.center(), egui::vec2(14.0, 14.0)), kind, t);
        let width = ui.available_width().min(320.0);
        name_field(ui, naming, width, outcome);
    })
    .response
    .rect
}

/// A material's picture, asked for only while its place in the list is on screen.
fn picture(ui: &egui::Ui, thumbnails: &mut Thumbnails, entry: &Entry) -> Thumb {
    let visible = ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width().max(1.0), 160.0)));
    if entry.kind == Kind::Material && visible { thumbnails.get(&entry.path) } else { Thumb::Waiting }
}

/// What a file is called to a screen reader: its name, its kind, and a material that does not
/// compile; a folder's colour and badge, so they are not told by colour and shape alone.
fn spoken(entry: &Entry, name: &str, picture: &Thumb) -> String {
    let kind = tl(entry.kind.label());
    match (picture, crate::folder_icon::described(entry.style)) {
        (Thumb::Failed(_), _) => crate::i18n::tf("{name}, {kind}, does not compile", &[("name", name), ("kind", kind)]),
        (_, Some(look)) => format!("{name}, {kind}, {look}"),
        (_, None) => format!("{name}, {kind}"),
    }
}

/// A folder drawn in its colour and badge, else the file's picture or its kind's icon.
fn paint_entry(painter: &egui::Painter, rect: egui::Rect, kind: Kind, style: FolderStyle, picture: &Thumb, t: &Tokens) {
    if kind == Kind::Folder {
        crate::folder_icon::paint(painter, rect, false, style, t);
    } else {
        paint_picture(painter, rect, kind, picture, t);
    }
}

/// The picture where there is one, else the kind's icon; with a warning mark when it does not compile.
fn paint_picture(painter: &egui::Painter, rect: egui::Rect, kind: Kind, picture: &Thumb, t: &Tokens) {
    match picture {
        Thumb::Ready(texture) => {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.add(egui::epaint::RectShape::filled(rect, theme::RADIUS, egui::Color32::WHITE).with_texture(*texture, uv));
        }
        Thumb::Failed(_) => {
            paint_icon(painter, rect, kind, t);
            crate::thumbnails::paint_warning(painter, rect, t);
        }
        Thumb::Waiting | Thumb::Unavailable => paint_icon(painter, rect, kind, t),
    }
}

/// A name too long for one line of a tile, split where a reader would: after a space, a dash, an
/// underscore or a dot, or where a capital letter or a number starts a word inside it
/// (`MirrorMaterial` as `Mirror` and `Material`). The first line is the longest such start that
/// `fits`; with no such place the name is left whole, to be broken where the row ends.
fn two_line_name(name: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(name) {
        return name.to_owned();
    }
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let mut best = None;
    for pair in chars.windows(2) {
        let ((_, before), (at, after)) = (pair[0], pair[1]);
        let after_mark = matches!(before, ' ' | '-' | '_' | '.');
        let word_starts = (before.is_lowercase() && after.is_uppercase()) || (before.is_alphabetic() && after.is_ascii_digit());
        if !(after_mark || word_starts) {
            continue;
        }
        let first = name[..at].trim_end();
        if first.is_empty() || !fits(first) {
            continue;
        }
        best = Some(at);
    }
    match best {
        Some(at) => format!("{}\n{}", name[..at].trim_end(), name[at..].trim_start()),
        None => name.to_owned(),
    }
}

/// A tile's size in the icon view: room for the icon, a little padding, and two lines of name
/// below. The compact view (Project Settings > Preferences) keeps less room beside the icon, so
/// more files fit in a row; long names take their second line sooner.
fn tile_size(ui: &egui::Ui, icon_size: f32) -> egui::Vec2 {
    if crate::personalization::current(ui.ctx()).compact {
        egui::vec2((icon_size + 24.0).max(64.0), icon_size + 34.0)
    } else {
        egui::vec2((icon_size + 36.0).max(72.0), icon_size + 38.0)
    }
}

/// One file or folder in the icon view: drawn icon (a material's picture), name below. Its spoken
/// name also says which packs hold it, as a list row's does.
fn tile(ui: &mut egui::Ui, entry: &Entry, picture: &Thumb, selected: bool, icon_size: f32, hide: bool, packs: Option<&str>) -> egui::Response {
    let name = entry.shown(hide);
    let t = theme::tokens(ui);
    let tile_size = tile_size(ui, icon_size);
    let (rect, response) = ui.allocate_exact_size(tile_size, egui::Sense::click_and_drag());
    let mut label = spoken(entry, name, picture);
    if let Some(packs) = packs {
        label = crate::i18n::tf("{file}, in {packs}", &[("file", &label), ("packs", packs)]);
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(selected));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if selected {
            Some(t.accent)
        } else if response.hovered() {
            Some(t.surface_hover)
        } else {
            None
        };
        if let Some(fill) = fill {
            painter.rect_filled(rect, theme::RADIUS, fill);
        }
        if response.has_focus() {
            painter.rect_stroke(rect, theme::RADIUS, egui::Stroke::new(1.5, t.focus), egui::StrokeKind::Inside);
        }
        let icon = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 6.0 + icon_size / 2.0), egui::vec2(icon_size, icon_size));
        paint_entry(painter, icon, entry.kind, entry.style, picture, t);
        let color = if selected { t.on_accent } else { t.text };
        let font = egui::TextStyle::Small.resolve(ui.style());
        let room = tile_size.x - 6.0;
        let fits = |text: &str| ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), color).size().x) <= room;
        let mut job = egui::text::LayoutJob::simple(two_line_name(name, fits), font, color, room);
        job.wrap.max_rows = 2;
        // A name with nowhere to break is broken where the row ends; a second line too long ends in "…".
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('\u{2026}');
        job.halign = egui::Align::Center;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(egui::pos2(rect.center().x, icon.bottom() + 4.0), galley, color);
    }
    hover(response, entry, picture)
}

/// The file's full name on hover, and why a material does not compile.
fn hover(response: egui::Response, entry: &Entry, picture: &Thumb) -> egui::Response {
    match picture {
        Thumb::Failed(error) => response.on_hover_text(format!("{}\n{}", entry.name, crate::i18n::tf("Does not compile: {error}", &[("error", error)]))),
        _ => response.on_hover_text(&entry.name),
    }
}

/// One file or folder in the list view: small icon (a material's picture), name, kind.
fn list_row(ui: &mut egui::Ui, entry: &Entry, picture: &Thumb, selected: bool, hide: bool, packs: Option<String>) -> egui::Response {
    let name = entry.shown(hide);
    let t = theme::tokens(ui);
    let width = ui.available_width();
    let kind = entry.kind;
    // The icon is an atom of the button, so it takes its own space before the name.
    let shown = picture.clone();
    let style = entry.style;
    let icon = egui::Atom::paint(egui::vec2(14.0, 14.0), move |ui, args| paint_entry(ui.painter(), args.rect, kind, style, &shown, t));
    let kind = match &packs {
        Some(packs) => format!("{} · {packs}", tl(entry.kind.label())),
        None => tl(entry.kind.label()).to_owned(),
    };
    let button = egui::Button::selectable(selected, (icon, name, egui::Atom::grow(), egui::RichText::new(kind).small().color(t.text_muted)))
        .truncate()
        .min_size(egui::vec2(width, LIST_ROW))
        .sense(egui::Sense::click_and_drag());
    let response = ui.add(button);
    let mut label = spoken(entry, name, picture);
    if let Some(packs) = &packs {
        label = crate::i18n::tf("{file}, in {packs}", &[("file", &label), ("packs", packs)]);
    }
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(label);
        node.set_selected(selected);
    });
    hover(response, entry, picture)
}

/// A tile's hover text names the packs holding its file.
fn with_packs(response: egui::Response, packs: Option<String>) -> egui::Response {
    match packs {
        Some(packs) => response.on_hover_text(crate::i18n::tf("In {packs}", &[("packs", &packs)])),
        None => response,
    }
}

/// Clicks, double-clicks, dragging and the context menu, shared by tiles and list rows.
///
/// A click selects the one clicked; Ctrl+click (or Space on the one with the keyboard) adds it or
/// takes it out; Shift+click selects from the anchor to it as shown, with Ctrl too adding them. A
/// press on one not selected selects it at once, so a drag takes it alone; a drag of one selected
/// takes all those selected.
fn interact(ui: &egui::Ui, response: &egui::Response, view: &ProjectView, entry: &Entry, selected_object: bool, outcome: &mut Outcome) {
    if entry.kind == Kind::Folder {
        object_drop(ui, response, &entry.path, outcome);
        asset_drop(ui, response, view, &entry.path, outcome);
    }
    // Project files are referred to relative to the project; engine files by their full path.
    let relative = match &view.root {
        Some(root) if entry.path.starts_with(root) => relative_path(root, &entry.path),
        _ => relative_path(Path::new(""), &entry.path),
    };
    let modifiers = ui.input(|i| i.modifiers);
    let selected_here = view.shows_selected(&entry.path);
    let space = response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Space));
    if space {
        // Space (with Ctrl or not) adds the one with the keyboard or takes it out; Shift+Space
        // selects up to it.
        outcome.choose =
            Some(if modifiers.shift { Choice::Range { to: entry.path.clone(), adds: modifiers.command } } else { Choice::Toggle(entry.path.clone()) });
    } else if response.clicked() {
        outcome.choose = Some(if modifiers.shift {
            Choice::Range { to: entry.path.clone(), adds: modifiers.command }
        } else if modifiers.command {
            Choice::Toggle(entry.path.clone())
        } else {
            outcome.inspect = Some(entry.path.clone());
            Choice::Only(entry.path.clone())
        });
        // Keyboard keys (Delete) then act on it.
        response.request_focus();
    } else if !selected_here
        && !modifiers.command
        && !modifiers.shift
        && (response.secondary_clicked() || response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()))
    {
        outcome.choose = Some(Choice::Only(entry.path.clone()));
    }
    if response.has_focus() {
        // The arrows and Escape are the panel's while a file has the keyboard.
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false }));
    }
    outcome.focused |= response.has_focus();
    if response.has_focus() && view.is_in_project(&entry.path) && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
        let paths: Vec<PathBuf> = view.acting_on(&entry.path).into_iter().filter(|p| view.is_in_project(p)).collect();
        outcome.action = Some(Action::AskDelete(paths));
    }
    if response.has_focus() && view.is_in_project(&entry.path) && ui.input(|i| i.key_pressed(egui::Key::F2)) {
        outcome.action = Some(Action::StartRename(entry.path.clone()));
    }
    if response.double_clicked() {
        outcome.action = default_action(entry);
        if entry.kind == Kind::Folder {
            outcome.enter = Some(entry.path.clone());
        }
    } else if response.has_focus() && entry.kind == Kind::Material && ui.input(|i| i.key_pressed(egui::Key::Enter)) && is_material_variant(&entry.path) {
        // Enter on a material variant does what its double-click does: its base is selected.
        outcome.action = Some(Action::SelectBase(entry.path.clone()));
    }
    // A Rust script is dragged as its module, and built first when it has none yet.
    let module = (entry.kind == Kind::ScriptSource).then(|| format!("{relative}.wasm"));
    if response.drag_started_by(egui::PointerButton::Primary) {
        // The one grabbed first, then the others selected with it.
        let mut paths = vec![entry.path.clone()];
        if selected_here {
            paths.extend(view.selection.iter().filter(|p| **p != entry.path).cloned());
        }
        let dragged = DraggedAsset {
            relative: module.clone().unwrap_or_else(|| relative.clone()),
            paths,
            kind: entry.kind,
            style: entry.style,
            name: entry.shown(view.hide_extensions).to_owned(),
        };
        if dragged.count() == 1 && module.is_some() && !entry.path.with_extension("wasm").is_file() {
            outcome.action = Some(Action::BuildScript(entry.path.clone()));
        }
        egui::DragAndDrop::set_payload(ui.ctx(), dragged);
    }
    let many = selected_here && view.selection.len() > 1;
    // A right-click, the menu key or Shift+F10 opens the menu; by keyboard its first entry takes focus.
    crate::hierarchy::context_menu(response, crate::hierarchy::menu_key(response), |ui, by_key| {
        if many {
            let said = crate::i18n::tn(view.selection.len() as u64, "1 item selected", "{n} items selected");
            ui.label(egui::RichText::new(said).small().color(theme::tokens(ui).text_muted));
        }
        // What works on one item only is offered, but off, while several are selected.
        let one =
            |ui: &mut egui::Ui, button: egui::Button<'_>| ui.add_enabled(!many, button).on_disabled_hover_text(tl("Works on one item: select only this one"));
        if entry.kind == Kind::ScriptSource
            && one(ui, egui::Button::new(tl("Build Script"))).on_hover_text(tl("Build it to WebAssembly, next to its folder")).clicked()
        {
            outcome.action = Some(Action::BuildScript(entry.path.clone()));
            ui.close();
        }
        if matches!(entry.kind, Kind::Folder | Kind::ScriptSource) && one(ui, egui::Button::new(tl("Open Folder"))).clicked() {
            outcome.enter = Some(entry.path.clone());
            ui.close();
        }
        if entry.kind == Kind::Scene && one(ui, egui::Button::new(tl("Open Scene"))).clicked() {
            outcome.action = Some(Action::OpenScene(entry.path.clone()));
            ui.close();
        }
        if entry.kind == Kind::Prefab
            && one(ui, egui::Button::new(tl("Place in Scene"))).on_hover_text(tl("Adds a linked copy after the selected object")).clicked()
        {
            outcome.action = Some(Action::PlacePrefab(entry.path.clone()));
            ui.close();
        }
        if entry.kind == Kind::Prefab
            && one(ui, egui::Button::new(tl("New Keyframe Animation")))
                .on_hover_text(tl("Make an animation of this prefab's parts, beside it, and open it in the Keyframes panel"))
                .clicked()
        {
            outcome.action = Some(Action::NewKeyframes(entry.path.clone()));
            ui.close();
        }
        variant_item(ui, entry, many, outcome);
        if entry.kind == Kind::KeyframeAnimation && one(ui, egui::Button::new(tl("Open in Keyframes Panel"))).clicked() {
            outcome.action = Some(Action::OpenKeyframes(entry.path.clone()));
            ui.close();
        }
        if entry.kind == Kind::Project && one(ui, egui::Button::new(tl("Open Project"))).clicked() {
            outcome.action = Some(Action::OpenScene(entry.path.clone()));
            ui.close();
        }
        if matches!(entry.kind, Kind::Material | Kind::VisualScript | Kind::AnimationStates | Kind::BehaviourTree)
            && one(ui, egui::Button::new(tl("Open in Graph Editor"))).clicked()
        {
            outcome.action = Some(Action::OpenGraph(entry.path.clone()));
            ui.close();
        }
        if matches!(entry.kind, Kind::Script | Kind::VisualScript | Kind::ScriptSource) {
            let button = ui.add_enabled(selected_object && !many, egui::Button::new(tl("Add to Selected Object")));
            let why = if many { tl("Works on one item: select only this one") } else { tl("Select an object first") };
            if button.on_disabled_hover_text(why).clicked() {
                outcome.action = Some(Action::AddScript(module.clone().unwrap_or_else(|| relative.clone())));
                ui.close();
            }
        }
        // The graph in use makes the nodes that use a file of the project (as dropping it on its canvas).
        add_to_graph(ui, view, (entry, module.as_deref().unwrap_or(&relative)), many, outcome);
        if entry.kind != Kind::Folder
            && one(ui, egui::Button::new(tl("Open with System App"))).on_hover_text(tl("Open it with the program your system uses for it")).clicked()
        {
            outcome.action = Some(Action::OpenExternal(source_file(entry).unwrap_or_else(|| entry.path.clone())));
            ui.close();
        }
        if one(ui, egui::Button::new(tl("Show in File Explorer"))).clicked() {
            outcome.action = Some(Action::Reveal(entry.path.clone()));
            ui.close();
        }
        let acting = view.acting_on(&entry.path);
        let copy =
            if many { crate::i18n::tn(acting.len() as u64, "Copy 1 Relative Path", "Copy {n} Relative Paths") } else { tl("Copy Relative Path").to_owned() };
        if ui.button(copy).clicked() {
            // One path a line, as shown.
            let relative_of = |p: &Path| match &view.root {
                Some(root) if p.starts_with(root) => relative_path(root, p),
                _ => relative_path(Path::new(""), p),
            };
            ui.ctx().copy_text(acting.iter().map(|p| relative_of(p)).collect::<Vec<_>>().join("\n"));
            ui.close();
        }
        if entry.kind == Kind::Folder && view.is_in_project(&entry.path) {
            ui.separator();
            ui.add_enabled_ui(!many, |ui| {
                ui.menu_button(tl("Create"), |ui| create_panel(ui, Some(&entry.path), &view.shape_menus, outcome));
                if ui
                    .button(tl("Apply Import Defaults"))
                    .on_hover_text(tl("Give the images, models and sounds in it, and in the folders in it, the import settings of Project Settings > Import"))
                    .on_disabled_hover_text(tl("Works on one item: select only this one"))
                    .clicked()
                {
                    outcome.action = Some(Action::ApplyImportDefaults(entry.path.clone()));
                    ui.close();
                }
                ui.separator();
                style_menus(ui, &entry.path, entry.style, response.id, outcome);
            });
        }
        if entry.kind != Kind::Folder && view.project_relative(&entry.path).is_some() {
            // The project's files among those selected (those still there), else this one.
            let files: Vec<String> = acting.iter().filter(|p| p.is_file()).filter_map(|p| view.project_relative(p)).collect();
            let title = if files.len() > 1 { crate::i18n::tn(files.len() as u64, "Packs of 1 File", "Packs of {n} Files") } else { tl("Packs").to_owned() };
            ui.menu_button(title, |ui| crate::packs_view::tag_menu(ui, &view.packs.packs, &files, &mut outcome.pack_changes));
        }
        if view.project_relative(&entry.path).is_some()
            && one(ui, egui::Button::new(tl("Find Usages…")))
                .on_hover_text(tl("List the project's files that name it, and open one where it names it"))
                .clicked()
        {
            outcome.action = Some(Action::FindUsages(entry.path.clone()));
            ui.close();
        }
        if view.is_in_project(&entry.path) {
            let in_project: Vec<PathBuf> = acting.iter().filter(|p| view.is_in_project(p)).cloned().collect();
            ui.separator();
            if one(ui, egui::Button::new(tl("Rename")).shortcut_text("F2")).clicked() {
                outcome.action = Some(Action::StartRename(entry.path.clone()));
                ui.close();
            }
            let (duplicate, delete) = if many {
                let n = in_project.len() as u64;
                (crate::i18n::tn(n, "Duplicate 1 Item", "Duplicate {n} Items"), crate::i18n::tn(n, "Delete 1 Item…", "Delete {n} Items…"))
            } else {
                (tl("Duplicate").to_owned(), tl("Delete…").to_owned())
            };
            let keys = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::D));
            if ui.add(egui::Button::new(duplicate).shortcut_text(keys)).on_hover_text(tl("Copy it beside itself")).clicked() {
                outcome.action = Some(Action::Duplicate(in_project.clone()));
                ui.close();
            }
            if ui.button(delete).on_hover_text(tl("Move it to the Recycle Bin (Delete)")).clicked() {
                outcome.action = Some(Action::AskDelete(in_project));
                ui.close();
            }
        }
        focus_first_entry(ui, by_key);
    });
}

/// A project file's menu entry Add to Graph… (while a graph is in use): offers the nodes that graph
/// makes of `file` (the entry's path relative to the project), off with the reason when it uses no
/// such file or several are selected.
fn add_to_graph(ui: &mut egui::Ui, view: &ProjectView, (entry, file): (&Entry, &str), many: bool, outcome: &mut Outcome) {
    let Some(domain) = view.graph_domain.as_deref() else { return };
    if entry.kind == Kind::Folder || view.project_relative(&entry.path).is_none() {
        return;
    }
    let file = file.to_owned();
    let takes = bayleaf_engine::graph_drop::takes(domain, &bayleaf_engine::graph_drop::Dropped::File(file.clone()));
    let why = if many { tl("Works on one item: select only this one").to_owned() } else { takes.clone().err().unwrap_or_default() };
    let button = ui
        .add_enabled(!many && takes.is_ok(), egui::Button::new(tl("Add to Graph…")))
        .on_hover_text(tl("Offer the nodes of the graph in use that use it, as dropping it on the graph does"))
        .on_disabled_hover_text(why);
    if button.clicked() {
        outcome.action = Some(Action::AddToGraph(file));
        ui.close();
    }
}

/// A folder's context menu: create in it and give its files the import defaults (inside the
/// project), show it in the system's file manager, and read the folders again.
fn folder_menu(response: &egui::Response, view: &ProjectView, folder: &Path, outcome: &mut Outcome) {
    crate::hierarchy::context_menu(response, crate::hierarchy::menu_key(response), |ui, by_key| {
        if view.is_in_project(folder) {
            ui.menu_button(tl("Create"), |ui| create_panel(ui, Some(folder), &view.shape_menus, outcome));
            if ui
                .button(tl("Apply Import Defaults"))
                .on_hover_text(tl("Give the images, models and sounds in it, and in the folders in it, the import settings of Project Settings > Import"))
                .clicked()
            {
                outcome.action = Some(Action::ApplyImportDefaults(folder.to_path_buf()));
                ui.close();
            }
            ui.separator();
            // The project folder itself has no style: it is the top of the tree, not one of its folders.
            if view.root.as_deref() != Some(folder) {
                style_menus(ui, folder, view.style_of(folder), response.id, outcome);
                ui.separator();
            }
        }
        if ui.button(tl("Show in File Explorer")).clicked() {
            outcome.action = Some(Action::Reveal(folder.to_path_buf()));
            ui.close();
        }
        if ui.button(tl("Refresh")).on_hover_text(tl("Read the folders again now")).clicked() {
            outcome.action = Some(Action::Refresh);
            ui.close();
        }
        focus_first_entry(ui, by_key);
    });
}

/// Called after a menu's entries: in a menu the keyboard opened (`by_key`), the first entry that
/// can take focus takes it, whichever entries this file or folder has.
fn focus_first_entry(ui: &mut egui::Ui, by_key: bool) {
    // The menu's first frame may only measure it; the focus waits for a frame that draws it.
    let pending = ui.layer_id().id.with("focus first entry");
    if by_key {
        ui.data_mut(|d| d.insert_temp(pending, true));
    }
    if ui.is_sizing_pass() || !ui.data(|d| d.get_temp::<bool>(pending).unwrap_or(false)) {
        return;
    }
    ui.data_mut(|d| d.remove::<bool>(pending));
    let (layer, area) = (ui.layer_id(), ui.min_rect());
    let first =
        ui.ctx().viewport(|v| v.this_pass.widgets.get_layer(layer).find(|w| w.enabled && w.sense.is_focusable() && area.contains_rect(w.rect)).map(|w| w.id));
    if let Some(first) = first {
        ui.memory_mut(|m| m.request_focus(first));
    }
}

/// A folder's Colour and Badge menus, and Reset to draw it as every folder again. Each entry shows
/// what it gives and says whether it is the folder's now.
fn style_menus(ui: &mut egui::Ui, folder: &Path, style: FolderStyle, back_to: egui::Id, outcome: &mut Outcome) {
    let t = theme::tokens(ui);
    let set = |color: Option<FolderColor>, badge: Option<FolderBadge>| Action::StyleFolder { path: folder.to_path_buf(), color, badge, back_to };
    ui.menu_button(tl("Colour"), |ui| {
        for color in FolderColor::ALL {
            let look = FolderStyle { color, badge: FolderBadge::None };
            let swatch = egui::Atom::paint(egui::vec2(14.0, 14.0), move |ui, args| crate::folder_icon::paint(ui.painter(), args.rect, false, look, t));
            if ui.add(egui::Button::selectable(style.color == color, (swatch, tl(color.name())))).clicked() {
                outcome.action = Some(set(Some(color), None));
                ui.close();
            }
        }
    });
    ui.menu_button(tl("Badge"), |ui| {
        for badge in FolderBadge::ALL {
            let mark = egui::Atom::paint(egui::vec2(14.0, 14.0), move |ui, args| crate::folder_icon::paint_badge(ui.painter(), args.rect, badge, t));
            if ui.add(egui::Button::selectable(style.badge == badge, (mark, tl(badge.name())))).clicked() {
                outcome.action = Some(set(None, Some(badge)));
                ui.close();
            }
        }
    });
    let reset = ui.add_enabled(!style.is_default(), egui::Button::new(tl("Reset Colour and Badge")));
    if reset.on_hover_text(tl("Draw it as every folder is drawn")).clicked() {
        outcome.action = Some(set(Some(FolderColor::Default), Some(FolderBadge::None)));
        ui.close();
    }
}

/// What double-clicking a file does: the editor's own tool for what it has one for, else the
/// program the system uses for it. Folders open in the panel instead.
fn default_action(entry: &Entry) -> Option<Action> {
    let path = entry.path.clone();
    match entry.kind {
        // A click already shows an Input Map in the Inspector, where it is edited.
        Kind::Folder
        | Kind::InputMap
        | Kind::Lighting
        | Kind::PostProcessing
        | Kind::InterfaceStyle
        | Kind::DataShape
        | Kind::DataFile
        | Kind::Enum
        | Kind::TileSet
        | Kind::HeightMap
        | Kind::CameraPicture => None,
        Kind::Interface => Some(Action::OpenInterface(path)),
        Kind::GameText => Some(Action::OpenGameText(path)),
        Kind::Scene | Kind::Project => Some(Action::OpenScene(path)),
        // A material variant has no graph of its own: the material it is made from is selected.
        Kind::Material if is_material_variant(&path) => Some(Action::SelectBase(path)),
        Kind::Material | Kind::VisualScript | Kind::AnimationStates | Kind::BehaviourTree => Some(Action::OpenGraph(path)),
        Kind::Prefab => Some(Action::OpenPrefab(path)),
        Kind::KeyframeAnimation => Some(Action::OpenKeyframes(path)),
        // A Rust script: its source, in the code editor.
        Kind::ScriptSource | Kind::Script => source_file(entry).map(Action::OpenExternal),
        Kind::Model | Kind::Image | Kind::Sound | Kind::Font | Kind::Other => Some(Action::OpenExternal(path)),
    }
}

/// The source of the Rust script whose built module is `module` (`scripts/mover.wasm` from the crate
/// `scripts/mover`), if the project has it.
pub(crate) fn rust_source(module: &Path) -> Option<PathBuf> {
    if !module.extension().is_some_and(|e| e == "wasm") {
        return None;
    }
    let source = module.with_extension("").join("src").join("lib.rs");
    source.is_file().then_some(source)
}

/// The source file of a Rust script: `src/lib.rs` of its crate folder, which sits beside a built
/// `.wasm` under the same name.
fn source_file(entry: &Entry) -> Option<PathBuf> {
    let crate_dir = match entry.kind {
        Kind::ScriptSource => entry.path.clone(),
        Kind::Script => entry.path.with_extension(""),
        _ => return None,
    };
    let source = crate_dir.join("src").join("lib.rs");
    source.is_file().then_some(source)
}

/// Opens `path` with the program the system uses for it, or with `reveal`, shows it in the
/// system's file manager.
pub(crate) fn system_open(path: &Path, reveal: bool) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("explorer");
        if reveal {
            command.arg(format!("/select,{}", path.display()));
        } else {
            command.arg(path);
        }
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        if reveal {
            command.arg("-R");
        }
        command.arg(path);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(if reveal { path.parent().unwrap_or(path) } else { path });
        command
    };
    #[cfg(any(target_os = "windows", unix))]
    return command.spawn().map(|_| ());
    #[cfg(not(any(target_os = "windows", unix)))]
    let _ = (path, reveal);
    #[cfg(not(any(target_os = "windows", unix)))]
    return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "opening files with other programs is not supported here"));
}

/// Simple drawn icons, one per kind; no image files needed.
fn paint_icon(painter: &egui::Painter, rect: egui::Rect, kind: Kind, t: &Tokens) {
    let s = rect.width();
    let stroke = |color| egui::Stroke::new((s / 20.0).max(1.0), color);
    let at = |x: f32, y: f32| rect.min + egui::vec2(x * s, y * s);
    match kind {
        Kind::Folder => crate::folder_icon::paint(painter, rect, false, FolderStyle::default(), t),
        Kind::Scene | Kind::Project | Kind::Prefab | Kind::Model => {
            // A cube seen from above and in front: outlined for a scene, filled for a project file,
            // a prefab and a model, each in its own colour.
            let filled = kind != Kind::Scene;
            let color = match kind {
                Kind::Prefab => t.pin_vector,
                Kind::Model => t.pin_color,
                _ => t.brand,
            };
            let (top, left, right, mid, bottom, lb, rb) =
                (at(0.5, 0.12), at(0.14, 0.32), at(0.86, 0.32), at(0.5, 0.52), at(0.5, 0.9), at(0.14, 0.7), at(0.86, 0.7));
            // Faces first, without lines; then the outline and the inner edges as whole paths, so
            // the corners join cleanly instead of lines overlapping.
            let (lid, near, far) = if filled {
                (color.gamma_multiply(0.9), color.gamma_multiply(0.6), color.gamma_multiply(0.45))
            } else {
                (color.gamma_multiply(0.35), t.surface_active, t.surface_active)
            };
            painter.add(egui::Shape::convex_polygon(vec![top, right, mid, left], lid, egui::Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(vec![left, mid, bottom, lb], near, egui::Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(vec![mid, right, rb, bottom], far, egui::Stroke::NONE));
            painter.add(egui::Shape::closed_line(crate::folder_icon::round_corners(&[top, right, rb, bottom, lb, left], s * 0.05), stroke(color)));
            painter.add(egui::Shape::line(vec![left, mid, right], stroke(color)));
            painter.line_segment([mid, bottom], stroke(color));
        }
        Kind::KeyframeAnimation => {
            // A time line with keys on it.
            let y = rect.center().y;
            painter.hline(at(0.1, 0.0).x..=at(0.9, 0.0).x, y, stroke(t.text_muted));
            for x in [0.22, 0.5, 0.78] {
                let c = egui::pos2(at(x, 0.0).x, y);
                let r = s * 0.12;
                let diamond = vec![c - egui::vec2(0.0, r), c + egui::vec2(r, 0.0), c + egui::vec2(0.0, r), c - egui::vec2(r, 0.0)];
                painter.add(egui::Shape::convex_polygon(diamond, t.pin_number, stroke(t.pin_number)));
            }
        }
        Kind::Material => {
            // A shaded ball with a highlight.
            let center = rect.center();
            painter.circle(center, s * 0.36, t.surface_active, stroke(t.pin_color));
            painter.circle_filled(center + egui::vec2(-s * 0.1, -s * 0.1), s * 0.14, t.pin_color);
        }
        Kind::DataShape => {
            // A blank form: an outlined table with a filled heading and empty cells.
            let color = t.pin_motion;
            let frame = egui::Rect::from_min_max(at(0.1, 0.16), at(0.9, 0.84));
            painter.rect_filled(frame, s * 0.06, t.surface_active);
            let heading = egui::Rect::from_min_max(frame.min, egui::pos2(frame.right(), frame.top() + frame.height() * 0.28));
            painter.rect_filled(heading, egui::CornerRadius { nw: (s * 0.06) as u8, ne: (s * 0.06) as u8, sw: 0, se: 0 }, color);
            painter.rect_stroke(frame, s * 0.06, stroke(color), egui::StrokeKind::Inside);
            let split = frame.left() + frame.width() * 0.4;
            painter.vline(split, heading.bottom()..=frame.bottom(), stroke(color));
            if s >= 24.0 {
                let row = heading.bottom() + (frame.bottom() - heading.bottom()) * 0.5;
                painter.hline(frame.left()..=frame.right(), row, stroke(color));
            }
        }
        Kind::Enum => {
            // A list to choose from: a closed box with an arrow, and the choices under it.
            let color = t.pin_component;
            let field = egui::Rect::from_min_max(at(0.1, 0.12), at(0.9, 0.42));
            painter.rect_filled(field, s * 0.06, t.surface_active);
            painter.rect_stroke(field, s * 0.06, stroke(color), egui::StrokeKind::Inside);
            let arrow = egui::pos2(field.right() - field.height() * 0.5, field.center().y);
            let r = field.height() * 0.2;
            painter.add(egui::Shape::convex_polygon(
                vec![arrow + egui::vec2(-r, -r * 0.5), arrow + egui::vec2(r, -r * 0.5), arrow + egui::vec2(0.0, r * 0.7)],
                color,
                egui::Stroke::NONE,
            ));
            let rows = if s >= 24.0 { vec![0.58, 0.74, 0.9] } else { vec![0.62, 0.86] };
            for y in rows {
                let y = at(0.0, y).y;
                painter.circle_filled(egui::pos2(at(0.2, 0.0).x, y), (s * 0.05).max(1.0), color);
                painter.hline(at(0.34, 0.0).x..=at(0.86, 0.0).x, y, stroke(color));
            }
        }
        Kind::Script
        | Kind::ScriptSource
        | Kind::DataFile
        | Kind::VisualScript
        | Kind::AnimationStates
        | Kind::BehaviourTree
        | Kind::InputMap
        | Kind::Lighting
        | Kind::PostProcessing
        | Kind::Interface
        | Kind::InterfaceStyle
        | Kind::GameText
        | Kind::Image
        | Kind::CameraPicture
        | Kind::Sound
        | Kind::Font
        | Kind::TileSet
        | Kind::HeightMap
        | Kind::Other => {
            // A page with a folded corner.
            let fold = s * 0.22;
            let (l, r, top, bottom) = (rect.left() + s * 0.18, rect.right() - s * 0.18, rect.top() + s * 0.08, rect.bottom() - s * 0.08);
            let page = vec![egui::pos2(l, top), egui::pos2(r - fold, top), egui::pos2(r, top + fold), egui::pos2(r, bottom), egui::pos2(l, bottom)];
            let accent = match kind {
                Kind::Script | Kind::ScriptSource => t.axis_z,
                Kind::VisualScript => t.pin_any,
                Kind::AnimationStates => t.pin_motion,
                Kind::BehaviourTree => t.pin_behaviour,
                Kind::InputMap => t.pin_bool,
                Kind::Lighting => t.warning,
                Kind::PostProcessing => t.pin_vector,
                Kind::Interface | Kind::InterfaceStyle => t.pin_object,
                Kind::Image | Kind::CameraPicture => t.axis_y,
                Kind::TileSet => t.pin_int,
                Kind::HeightMap => t.axis_x,
                Kind::DataFile => t.pin_number,
                Kind::Sound | Kind::GameText | Kind::Font => t.pin_text,
                _ => t.text_muted,
            };
            let page = crate::folder_icon::round_corners(&page, s * 0.06);
            painter.add(egui::Shape::convex_polygon(page.clone(), t.surface_active, egui::Stroke::NONE));
            painter.add(egui::Shape::closed_line(page, stroke(accent)));
            let crease = crate::folder_icon::round_corners(&[egui::pos2(r - fold, top), egui::pos2(r - fold, top + fold), egui::pos2(r, top + fold)], s * 0.04);
            let crease: Vec<egui::Pos2> =
                std::iter::once(egui::pos2(r - fold, top)).chain(crease[5..10].iter().copied()).chain(std::iter::once(egui::pos2(r, top + fold))).collect();
            painter.add(egui::Shape::line(crease, stroke(accent)));
            let inner = egui::Rect::from_min_max(egui::pos2(l + s * 0.1, top + fold + s * 0.06), egui::pos2(r - s * 0.1, bottom - s * 0.1));
            // A square in the page's body for the drawings that need one.
            let glyph = egui::Rect::from_center_size(egui::pos2((l + r) * 0.5, (top + fold + bottom) * 0.5 + s * 0.02), egui::Vec2::splat((r - l) * 0.66));
            page_drawing(painter, kind, s, inner, glyph, accent, t);
        }
    }
}

/// The drawing inside a file's page: `inner` is the page's body, `glyph` a square in it.
fn page_drawing(painter: &egui::Painter, kind: Kind, s: f32, inner: egui::Rect, glyph: egui::Rect, accent: egui::Color32, t: &Tokens) {
    let stroke = |color| egui::Stroke::new((s / 20.0).max(1.0), color);
    match kind {
        Kind::VisualScript | Kind::BehaviourTree | Kind::AnimationStates | Kind::DataFile | Kind::TileSet | Kind::HeightMap if s >= 24.0 => {
            diagram_drawing(painter, kind, s, inner, glyph, accent, t);
        }
        Kind::InputMap if s >= 24.0 => {
            // Four keys.
            let key = inner.size() * egui::vec2(0.42, 0.36);
            for (x, y) in [(0.0, 0.0), (0.58, 0.0), (0.0, 0.64), (0.58, 0.64)] {
                let min = inner.min + inner.size() * egui::vec2(x, y);
                painter.rect_stroke(egui::Rect::from_min_size(min, key), 2.0, stroke(accent), egui::StrokeKind::Inside);
            }
        }
        Kind::Interface if s >= 24.0 => {
            // A window: a heading, two lines of text and a button.
            let radius = (s * 0.03).max(1.0);
            let heading = egui::Rect::from_min_size(inner.min, egui::vec2(inner.width(), inner.height() * 0.24));
            painter.rect_filled(heading, radius, accent);
            for (y, w) in [(0.42, 0.8), (0.58, 0.55)] {
                let y = inner.top() + inner.height() * y;
                painter.line_segment([egui::pos2(inner.left(), y), egui::pos2(inner.left() + inner.width() * w, y)], stroke(accent));
            }
            let button = egui::Rect::from_min_max(egui::pos2(inner.left() + inner.width() * 0.45, inner.bottom() - inner.height() * 0.24), inner.max);
            painter.rect_filled(button, radius, accent);
        }
        Kind::InterfaceStyle if s >= 24.0 => {
            // Lines of rules, indented.
            for (i, (x, w)) in [(0.0, 0.7), (0.2, 0.6), (0.2, 0.45), (0.0, 0.7)].into_iter().enumerate() {
                let y = inner.top() + inner.height() * (0.15 + 0.23 * i as f32);
                painter.line_segment([egui::pos2(inner.left() + inner.width() * x, y), egui::pos2(inner.left() + inner.width() * (x + w), y)], stroke(accent));
            }
        }
        Kind::GameText if s >= 24.0 => {
            // Two columns of lines side by side: a text and its translation.
            for column in [0.0, 0.56] {
                for (i, w) in [0.4, 0.3, 0.44].into_iter().enumerate() {
                    let y = inner.top() + inner.height() * (0.2 + 0.3 * i as f32);
                    let x = inner.left() + inner.width() * column;
                    painter.line_segment([egui::pos2(x, y), egui::pos2(x + inner.width() * w, y)], stroke(accent));
                }
            }
        }
        Kind::PostProcessing if s >= 24.0 => {
            // A lens: a ring with a glint.
            let center = inner.center();
            let radius = inner.width().min(inner.height()) * 0.36;
            painter.circle_stroke(center, radius, stroke(accent));
            painter.circle_filled(center + egui::vec2(-radius * 0.35, -radius * 0.35), radius * 0.25, accent);
        }
        Kind::Lighting if s >= 24.0 => {
            // A sun: a disc with rays.
            let center = inner.center();
            let radius = inner.width().min(inner.height()) * 0.22;
            painter.circle_filled(center, radius, accent);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::TAU / 8.0;
                let dir = egui::vec2(angle.cos(), angle.sin());
                painter.line_segment([center + dir * radius * 1.4, center + dir * radius * 2.0], stroke(accent));
            }
        }
        Kind::Script if s >= 24.0 => {
            painter.text(inner.center(), egui::Align2::CENTER_CENTER, "{ }", egui::FontId::monospace(s * 0.24), accent);
        }
        Kind::ScriptSource if s >= 24.0 => {
            painter.text(inner.center(), egui::Align2::CENTER_CENTER, "rs", egui::FontId::monospace(s * 0.24), accent);
        }
        Kind::Image => {
            painter.add(egui::Shape::convex_polygon(
                vec![inner.left_bottom(), inner.center_top() + egui::vec2(-s * 0.05, s * 0.1), inner.right_bottom()],
                accent,
                egui::Stroke::NONE,
            ));
            painter.circle_filled(inner.right_top() + egui::vec2(-s * 0.06, s * 0.06), s * 0.05, t.warning);
        }
        Kind::CameraPicture if s >= 24.0 => {
            // A camera's frame: a screen with a lens above it.
            let screen = egui::Rect::from_min_max(inner.left_top() + egui::vec2(0.0, inner.height() * 0.3), inner.right_bottom());
            painter.rect_stroke(screen, (s * 0.03).max(1.0), stroke(accent), egui::StrokeKind::Inside);
            painter.circle_filled(egui::pos2(inner.center().x, inner.top() + inner.height() * 0.12), s * 0.06, accent);
            painter.add(egui::Shape::convex_polygon(
                vec![screen.left_bottom(), screen.center() + egui::vec2(-s * 0.02, -s * 0.04), screen.right_bottom()],
                accent,
                egui::Stroke::NONE,
            ));
        }
        Kind::Sound => {
            // A sound wave: bars of different heights.
            let bars = [0.35, 0.8, 0.55, 1.0, 0.45];
            let width = inner.width() / bars.len() as f32;
            for (i, height) in bars.into_iter().enumerate() {
                let x = inner.left() + width * (i as f32 + 0.5);
                let half = inner.height() * height * 0.5;
                painter.line_segment([egui::pos2(x, inner.center().y - half), egui::pos2(x, inner.center().y + half)], stroke(accent));
            }
        }
        Kind::Font => {
            // A capital and a small letter, as a font's sample shows them.
            let size = (glyph.height() * 0.8).max(6.0);
            painter.text(glyph.center(), egui::Align2::CENTER_CENTER, "Aa", egui::FontId::proportional(size), accent);
        }
        Kind::Other if s >= 24.0 => {
            for i in 0..3 {
                let y = inner.top() + inner.height() * (0.2 + 0.3 * i as f32);
                painter.line_segment([egui::pos2(inner.left(), y), egui::pos2(inner.right(), y)], stroke(accent));
            }
        }
        _ => {}
    }
}

/// The diagrams some pages carry (node graphs, trees, states, stores, tiles and hills), in the
/// page's body `inner` or the square `glyph` in it.
fn diagram_drawing(painter: &egui::Painter, kind: Kind, s: f32, inner: egui::Rect, glyph: egui::Rect, accent: egui::Color32, t: &Tokens) {
    let stroke = |color| egui::Stroke::new((s / 20.0).max(1.0), color);
    let node_radius = (s * 0.035).max(1.0);
    match kind {
        Kind::VisualScript => {
            // A node graph: one node on the left wired to two on the right.
            let g = glyph;
            let side = g.width() * 0.32;
            let node = |x: f32, y: f32| egui::Rect::from_min_size(g.min + egui::vec2(x, y) * g.width(), egui::Vec2::splat(side));
            let (from, up, down) = (node(0.0, 0.34), node(0.68, 0.0), node(0.68, 0.68));
            for to in [up, down] {
                let (a, b) = (from.right_center(), to.left_center());
                let bend = (b.x - a.x) * 0.5;
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [a, a + egui::vec2(bend, 0.0), b - egui::vec2(bend, 0.0), b],
                    false,
                    egui::Color32::TRANSPARENT,
                    stroke(accent),
                ));
            }
            for n in [from, up, down] {
                painter.rect_filled(n, node_radius, accent);
            }
        }
        Kind::BehaviourTree => {
            // A tree: a root above two children, joined by square-cornered branches.
            let g = glyph;
            let node = egui::vec2(g.width() * 0.36, g.height() * 0.28);
            let root = egui::Rect::from_min_size(egui::pos2(g.center().x - node.x * 0.5, g.top()), node);
            let left = egui::Rect::from_min_size(egui::pos2(g.left(), g.bottom() - node.y), node);
            let right = egui::Rect::from_min_size(g.max - node, node);
            let mid = (root.bottom() + left.top()) * 0.5;
            painter.add(egui::Shape::line(
                vec![
                    egui::pos2(left.center().x, left.top()),
                    egui::pos2(left.center().x, mid),
                    egui::pos2(right.center().x, mid),
                    egui::pos2(right.center().x, right.top()),
                ],
                stroke(accent),
            ));
            painter.line_segment([root.center_bottom(), egui::pos2(root.center().x, mid)], stroke(accent));
            for n in [root, left, right] {
                painter.rect_filled(n, node_radius, accent);
            }
        }
        Kind::AnimationStates => {
            // States: a filled one over an outlined one, a move down from the first to the second.
            let g = glyph;
            let state = egui::vec2(g.width(), g.height() * 0.3);
            let first = egui::Rect::from_min_size(g.min, state);
            let second = egui::Rect::from_min_size(egui::pos2(g.left(), g.bottom() - state.y), state);
            let pill = egui::CornerRadius::same((state.y * 0.5) as u8);
            painter.rect_filled(first, pill, accent);
            painter.rect_stroke(second, pill, stroke(accent), egui::StrokeKind::Inside);
            let head = (s * 0.06).max(2.0);
            let (start, end) = (egui::pos2(g.center().x, first.bottom() + s * 0.02), egui::pos2(g.center().x, second.top() - s * 0.02));
            painter.line_segment([start, end - egui::vec2(0.0, head)], stroke(accent));
            painter.add(egui::Shape::convex_polygon(
                vec![end, end + egui::vec2(head, -head * 1.3), end + egui::vec2(-head, -head * 1.3)],
                accent,
                egui::Stroke::NONE,
            ));
        }
        Kind::DataFile => {
            // A store of values: a drum of three stacked discs.
            let g = glyph;
            let radius = egui::vec2(g.width() * 0.5, g.height() * 0.14);
            let x = g.center().x;
            let (top, bottom) = (g.top() + radius.y, g.bottom() - radius.y);
            let lower_half = |y: f32| -> Vec<egui::Pos2> {
                (0..=16)
                    .map(|i| {
                        let angle = std::f32::consts::PI * i as f32 / 16.0;
                        egui::pos2(x - radius.x * angle.cos(), y + radius.y * angle.sin())
                    })
                    .collect()
            };
            let body = accent.gamma_multiply(0.75);
            painter.add(egui::Shape::ellipse_filled(egui::pos2(x, bottom), radius, body));
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(g.left(), top), egui::pos2(g.right(), bottom)), 0.0, body);
            let gap = egui::Stroke::new((s / 28.0).max(1.0), t.surface_active);
            for k in [1.0, 2.0] {
                painter.add(egui::Shape::line(lower_half(top + (bottom - top) * k / 3.0), gap));
            }
            painter.add(egui::Shape::ellipse_filled(egui::pos2(x, top), radius, accent));
        }
        Kind::TileSet => {
            // Tiles cut from a sheet: a grid of squares, every other one filled.
            let gap = (s * 0.03).max(1.0);
            let side = (inner.width().min(inner.height()) - gap * 2.0) / 3.0;
            let origin = inner.center() - egui::vec2(side * 1.5 + gap, side * 1.5 + gap);
            for row in 0..3 {
                for column in 0..3 {
                    let min = origin + egui::vec2(column as f32, row as f32) * (side + gap);
                    let tile = egui::Rect::from_min_size(min, egui::vec2(side, side));
                    if (row + column) % 2 == 0 {
                        painter.rect_filled(tile, 1.0, accent);
                    } else {
                        painter.rect_stroke(tile, 1.0, egui::Stroke::new((s / 40.0).max(1.0), accent), egui::StrokeKind::Inside);
                    }
                }
            }
        }
        Kind::HeightMap => {
            // Hills: a far peak in a paler shade behind a near one, standing on the ground.
            let ground = inner.bottom();
            let (w, h) = (inner.width(), inner.height());
            let far = vec![
                egui::pos2(inner.left() + w * 0.3, ground),
                egui::pos2(inner.left() + w * 0.68, inner.top() + h * 0.05),
                egui::pos2(inner.right(), ground),
            ];
            painter.add(egui::Shape::convex_polygon(crate::folder_icon::round_corners(&far, s * 0.03), accent.gamma_multiply(0.55), egui::Stroke::NONE));
            let near = vec![
                egui::pos2(inner.left(), ground),
                egui::pos2(inner.left() + w * 0.34, inner.top() + h * 0.35),
                egui::pos2(inner.left() + w * 0.72, ground),
            ];
            painter.add(egui::Shape::convex_polygon(crate::folder_icon::round_corners(&near, s * 0.03), accent, egui::Stroke::NONE));
        }
        _ => {}
    }
}

/// The project folder, the open scene's folder, or the folder the editor runs in.
fn project_root(editor: &Editor, engine: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = editor.session.project_dir() {
        return Some(dir.to_path_buf());
    }
    let scene_folder = editor.session.scene_path().and_then(Path::parent).map(Path::to_path_buf);
    let folder = scene_folder.filter(|f| !f.as_os_str().is_empty()).or_else(|| std::env::current_dir().ok())?;
    project_folder(folder, engine)
}

/// `folder` as the project, unless it is the engine's folder or holds it: then there is no project,
/// so the engine's files are never shown as the project's.
fn project_folder(folder: PathBuf, engine: Option<&Path>) -> Option<PathBuf> {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    match engine {
        Some(engine) if canonical(engine).starts_with(canonical(&folder)) => None,
        _ => Some(folder),
    }
}

/// The engine's own folder: `BAYLEAF_ENGINE_DIR` when set; else, from the editor program, an
/// `engine` folder beside it (an installed engine) or the source checkout it was built in.
fn engine_root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("BAYLEAF_ENGINE_DIR").map(PathBuf::from).filter(|d| d.is_dir()) {
        return Some(dir);
    }
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.join("engine");
    if beside.is_dir() {
        return Some(beside);
    }
    exe.ancestors().find(|dir| dir.join("crates").join("engine").join("Cargo.toml").is_file()).map(Path::to_path_buf)
}

fn relative_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    // A path outside the root stays whole, with `/`: its drive and root are not parts to join
    // (joined, `C:\Folder` would read `C:/\/Folder`).
    if relative.has_root() || relative.is_absolute() {
        return relative.to_string_lossy().replace('\\', "/");
    }
    relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

impl ProjectView {
    /// Reads the project folder and the engine's folder again, each with its own entry budget.
    fn rescan(&mut self, root: Option<PathBuf>) {
        self.tree.clear();
        self.truncated = false;
        for top in [root.clone(), self.engine.clone()].into_iter().flatten() {
            self.scan(&top);
        }
        // A new project folder (another scene opened) keeps the open folder when it is still listed,
        // so opening a file never jumps back to the top.
        if self.root != root && !self.tree.contains_key(&self.current) {
            self.current = root.clone().unwrap_or_default();
            self.selected = None;
        }
        // Files selected that were renamed, moved or deleted are no longer selected, nor are those
        // of another project.
        if self.root != root {
            self.selection.clear();
        }
        self.selection.retain(|p| p.exists());
        if self.selected.as_ref().is_some_and(|p| !p.exists()) {
            self.selected = self.selection.last().cloned();
        }
        self.root = root;
        self.scanned = Some(Instant::now());
    }

    fn scan(&mut self, top: &Path) {
        let mut count = 0;
        let mut truncated = false;
        let mut pending = vec![top.to_path_buf()];
        while let Some(dir) = pending.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else { continue };
            let mut entries: Vec<Entry> = read
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
                    if name.starts_with('.') || (is_dir && SKIPPED.contains(&name.as_str())) {
                        return None;
                    }
                    let path = e.path();
                    let kind = match (is_dir, is_dir && path.join("Cargo.toml").is_file()) {
                        (_, true) => Kind::ScriptSource,
                        (true, false) => Kind::Folder,
                        _ => Kind::of(&path),
                    };
                    // The project file is the project itself, opened from the File menu; it is not listed.
                    if kind == Kind::Project {
                        return None;
                    }
                    Some(Entry { path, name, kind, style: FolderStyle::default() })
                })
                .collect();
            entries.sort_by(|a, b| (a.kind != Kind::Folder).cmp(&(b.kind != Kind::Folder)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
            count += entries.len();
            if count > MAX_ENTRIES {
                truncated = true;
                entries.truncate(entries.len().saturating_sub(count - MAX_ENTRIES));
            }
            pending.extend(entries.iter().filter(|e| e.kind == Kind::Folder).map(|e| e.path.clone()));
            self.tree.insert(dir, entries);
            if truncated {
                break;
            }
        }
        self.truncated |= truncated;
    }
}

/// The item of a prefab's or a material's menu that makes a variant of it beside it.
fn variant_item(ui: &mut egui::Ui, entry: &Entry, many: bool, outcome: &mut Outcome) {
    let (label, hint, action): (&str, &str, fn(PathBuf) -> Action) = match entry.kind {
        Kind::Prefab => ("Create Variant", "Make a prefab from this one, beside it, that keeps its own changes and follows this one's", Action::CreateVariant),
        Kind::Material => (
            "Create Material Variant",
            "Make a material from this one, beside it, that draws with its graph and sets values of its own",
            Action::CreateMaterialVariant,
        ),
        _ => return,
    };
    let button = ui.add_enabled(!many, egui::Button::new(tl(label))).on_disabled_hover_text(tl("Works on one item: select only this one"));
    if button.on_hover_text(tl(hint)).clicked() {
        outcome.action = Some(action(entry.path.clone()));
        ui.close();
    }
}

/// Whether the `.bmaterial` at `path` is a material variant (it names a base) rather than a graph.
fn is_material_variant(path: &Path) -> bool {
    bayleaf_engine::material_props::read_variant_file(path).is_some()
}

/// Gives the keyboard to the file being revealed once its tile or row is drawn, and scrolls to it.
fn reveal_here(response: &egui::Response, view: &ProjectView, entry: &Entry, outcome: &mut Outcome) {
    if view.reveal.as_ref() == Some(&entry.path) {
        response.request_focus();
        response.scroll_to_me(Some(egui::Align::Center));
        outcome.revealed = true;
    }
}

/// Selects the material the variant at `variant` is made from (its own base, also when that is a
/// variant too) in the panel: its folder opens with it in view and the keyboard on it, and the
/// Inspector shows it, where a double-click or Open in Graph Editor opens its graph. A base that is
/// missing or outside the project is said in the status bar, read out, and the selection stays.
fn select_base(editor: &mut Editor, variant: &Path) {
    let name = variant.file_name().map_or_else(|| variant.display().to_string(), |n| n.to_string_lossy().into_owned());
    let base = match bayleaf_engine::material_props::read_variant_file(variant) {
        Some(Ok(read)) => read.base,
        Some(Err(problem)) => return say(editor, crate::i18n::tf("{name} cannot be read: {problem}", &[("name", &name), ("problem", &problem)])),
        // A graph again (changed on disk): it opens as one.
        None => return editor.open_graph(variant),
    };
    let full = bayleaf_core::files::plain(&editor.session.script_dir().join(&base));
    if !editor.project.is_in_project(&full) {
        return say(editor, crate::i18n::tf("The base of {name}, {base}, is outside the project", &[("name", &name), ("base", &base)]));
    }
    if !full.is_file() {
        return say(editor, crate::i18n::tf("The base of {name}, {base}, is missing", &[("name", &name), ("base", &base)]));
    }
    editor.project.reveal(full.clone(), &editor.packs, &editor.usages);
    editor.select_only(None);
    editor.inspected_file = Some(crate::file_inspector::Inspected::new(full));
    say(editor, crate::i18n::tf("Selected {base}, the base of {name}", &[("base", &base), ("name", &name)]));
}

/// Shows `text` in the status bar and reads it out: it tells of a change away from the focus.
fn say(editor: &mut Editor, text: String) {
    editor.status = text.clone();
    editor.said = Some(text);
}

/// Makes a variant of the material `base` beside it, named after it, and shows it in the Inspector.
fn create_material_variant(editor: &mut Editor, base: &Path) {
    let folder = base.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = base.file_stem().map_or_else(|| "Material".to_owned(), |s| s.to_string_lossy().into_owned());
    let root = editor.session.script_dir();
    let relative = base.strip_prefix(&root).map_or_else(|_| base.to_string_lossy().into_owned(), |p| p.to_string_lossy().replace('\\', "/"));
    // A free name beside it: "<name> Variant", then "<name> Variant 2" and on.
    let name = (1..1000)
        .map(|i| if i == 1 { format!("{stem} Variant") } else { format!("{stem} Variant {i}") })
        .find(|n| !folder.join(format!("{n}.bmaterial")).exists());
    if let Some(name) = name
        && let Some(made) =
            editor.dispatch("asset.create", &json!({ "kind": AssetKind::MaterialVariant, "folder": folder, "name": name, "base": relative }), None)
    {
        let path = PathBuf::from(made["path"].as_str().unwrap_or_default());
        editor.project.scanned = None;
        editor.project.selected = Some(path.clone());
        editor.inspect_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::{CREATABLE, CREATE_GROUPS, Kind, ProjectView, project_folder, relative_path, two_line_name};
    use std::path::Path;

    #[test]
    fn long_names_split_at_spaces_marks_and_word_starts() {
        let up_to = |n: usize| move |text: &str| text.chars().count() <= n;
        assert_eq!(two_line_name("Short", up_to(10)), "Short", "a name that fits stays on one line");
        // The latest place that still fits: a space, a mark, or a capital starting a word.
        assert_eq!(two_line_name("Third Person Mirror", up_to(13)), "Third Person\nMirror");
        assert_eq!(two_line_name("ground_checker_floor", up_to(15)), "ground_checker_\nfloor");
        assert_eq!(two_line_name("MirrorMaterialTest", up_to(15)), "MirrorMaterial\nTest");
        assert_eq!(two_line_name("Level2Boss", up_to(7)), "Level\n2Boss", "a number starts a word too");
        // Neither a word nor a mark to break at: left whole, for the row to break.
        assert_eq!(two_line_name("abcdefghijklmnop", up_to(8)), "abcdefghijklmnop");
    }

    #[test]
    fn every_kind_that_can_be_made_is_in_the_create_menu_or_one_of_its_groups() {
        for (_, group, title, ..) in CREATABLE {
            assert!(group.is_none_or(|g| CREATE_GROUPS.iter().any(|(shown, _)| *shown == g)), "{title} is in a group the menu does not show");
        }
    }

    #[test]
    fn scans_folders_first_and_skips_hidden_and_build_folders_and_the_project_file() {
        let dir = std::env::temp_dir().join(format!("bayleaf-project-{}", std::process::id()));
        for sub in ["scripts", "target", ".git"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(dir.join("a.bscene"), "{}").unwrap();
        std::fs::write(dir.join("game.bproject"), "{}").unwrap();
        std::fs::write(dir.join("scripts").join("spin.wasm"), [0u8]).unwrap();
        let mut view = ProjectView::default();
        view.rescan(Some(dir.clone()));
        let top: Vec<_> = view.tree[&dir].iter().map(|e| (e.name.as_str(), e.kind)).collect();
        assert_eq!(top, [("scripts", Kind::Folder), ("a.bscene", Kind::Scene)]);
        assert_eq!(view.tree[&dir.join("scripts")][0].kind, Kind::Script);
        assert_eq!(view.current, dir, "a new project opens at its root");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn opening_another_project_keeps_an_open_folder_that_is_still_listed() {
        let base = std::env::temp_dir().join(format!("bayleaf-keep-folder-{}", std::process::id()));
        let (first, second, engine) = (base.join("first"), base.join("second"), base.join("engine"));
        for dir in [&first, &second, &engine.join("examples")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut view = ProjectView { engine: Some(engine.clone()), ..ProjectView::default() };
        view.rescan(Some(first.clone()));
        view.current = engine.join("examples");
        // A scene opened from the engine's examples: the project changes, the open folder stays.
        view.rescan(Some(second.clone()));
        assert_eq!(view.current, engine.join("examples"));
        // A folder that is no longer listed goes back to the new project's top.
        view.current = first.clone();
        view.rescan(Some(second.clone()));
        view.rescan(Some(base.join("missing")));
        assert_eq!(view.current, base.join("missing"));
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn the_engine_folder_and_folders_holding_it_are_never_the_project() {
        let engine = std::env::temp_dir().join(format!("bayleaf-engine-root-{}", std::process::id()));
        let demo = engine.join("examples").join("demo");
        std::fs::create_dir_all(&demo).unwrap();
        assert_eq!(project_folder(engine.clone(), Some(&engine)), None, "running from the engine's folder");
        assert_eq!(project_folder(std::env::temp_dir(), Some(&engine)), None, "a folder that holds the engine");
        assert_eq!(project_folder(demo.clone(), Some(&engine)), Some(demo.clone()), "a project inside the engine's examples");
        assert_eq!(project_folder(demo.clone(), None), Some(demo));
        std::fs::remove_dir_all(&engine).ok();
    }

    #[test]
    fn relative_paths_use_forward_slashes() {
        let root = Path::new("project");
        assert_eq!(relative_path(root, &root.join("scripts").join("spin.wasm")), "scripts/spin.wasm");
    }

    /// A file outside the project (the engine's) is named by its whole path, which reads as the
    /// same path again, with no stray separator after the drive.
    #[test]
    fn a_path_outside_the_root_is_named_whole() {
        let outside = std::env::temp_dir().join("art").join("logo.png");
        let named = relative_path(Path::new("project"), &outside);
        assert_eq!(Path::new(&named), outside.as_path(), "{named}");
        assert!(!named.contains('\\') && !named.contains("//"), "{named}");
    }
}
