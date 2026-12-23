//! The Inspector for a file clicked in the Project panel: what it is, what it holds (from
//! `asset.info`), a picture of an image, the start of a text file, a model's or image's import
//! settings, and the actions that fit it.

use crate::i18n::tl;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bayleaf_engine::asset_info::{self, Info};
use bayleaf_render::assets::import::{AtlasKind, ColorSpace, Compression, FontImport, ImageImport, ImportSettings, ModelImport, SoundImport, UpAxis};

use crate::Editor;
use crate::drag_wrap::WrapDrag;
use crate::theme::{self, ROW_HEIGHT};

/// Largest preview, in points.
const PREVIEW_HEIGHT: f32 = 240.0;
/// How tall the text preview gets before it scrolls.
const TEXT_HEIGHT: f32 = 320.0;

/// The file the Inspector shows, read once and again when it changes on disk.
pub(crate) struct Inspected {
    pub path: PathBuf,
    info: Info,
    modified: Option<SystemTime>,
    /// An image's picture, made the first time it is shown.
    texture: Option<egui::TextureHandle>,
    /// A Markdown file's contents, read and parsed, and its text.
    markdown: Option<(craft_flow::Flow, String)>,
    /// An Input Map being edited, or why it could not be read.
    input: Option<Result<crate::input_editor::Draft, String>>,
    /// Shows a Markdown file's text as written instead of formatted.
    show_source: bool,
    /// A lighting asset as read, or why it could not be.
    lighting: Option<Result<bayleaf_engine::scene::lighting::Lighting, String>>,
    /// A post-processing asset as read, or why it could not be.
    post: Option<Result<bayleaf_engine::scene::post::PostProcessing, String>>,
    /// A model's or image's import settings as read, or why they could not be.
    import: Option<Result<ImportSettings, String>>,
    /// An interface style file as read (and being edited), or why it could not be.
    style: Option<Result<bayleaf_interface::StyleSheet, String>>,
    /// A data shape as read (and being edited), or why it could not be.
    shape: Option<Result<bayleaf_engine::scene::data::DataShape, String>>,
    /// A data file as read, or why it could not be.
    data: Option<Result<bayleaf_engine::scene::data::DataFile, String>>,
    /// The shape a data file names, as read, and its time on disk; `None` when it names none.
    data_shape: Option<Result<bayleaf_engine::scene::data::DataShape, String>>,
    data_shape_modified: Option<SystemTime>,
    /// An enum as read (and being edited), or why it could not be.
    enum_list: Option<Result<bayleaf_engine::scene::enums::EnumList, String>>,
    /// The tile chosen in a tile set's palette.
    tile: u32,
    /// What a tile set's joined group and animation rows are making.
    tile_rules: crate::tile_palette::RulesForm,
    /// The tile size Make Tile Set cuts an image into, in pixels.
    tile_size: [u32; 2],
    /// What Make Sprite Sheet gives a numbered image's sequence: frames a second, and whether the
    /// object stands at the frames' bottom middle (their centre if not).
    sequence_rate: f32,
    sequence_feet: bool,
    /// A Camera Picture's size as read (and being edited), or why it could not be read.
    picture: Option<Result<[u32; 2], String>>,
    /// A material variant as read, or why it could not be; `None` for other files.
    variant: Option<Result<bayleaf_engine::render::material::variant::MaterialVariant, String>>,
}

impl Inspected {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            info: Info::default(),
            modified: None,
            texture: None,
            markdown: None,
            show_source: false,
            input: None,
            lighting: None,
            post: None,
            import: None,
            style: None,
            shape: None,
            data: None,
            data_shape: None,
            data_shape_modified: None,
            enum_list: None,
            tile: 0,
            tile_rules: crate::tile_palette::RulesForm::default(),
            tile_size: [16, 16],
            sequence_rate: bayleaf_engine::sequence_cmds::DEFAULT_RATE,
            sequence_feet: false,
            picture: None,
            variant: None,
        }
    }

    /// The file a data file's shape is in, when it names one.
    fn data_shape_path(&self, editor_session: &bayleaf_engine::Session) -> Option<PathBuf> {
        let Some(Ok(data)) = &self.data else { return None };
        (!data.shape.is_empty()).then(|| editor_session.script_dir().join(&data.shape))
    }

    /// Reads the file again when it changed since it was last read.
    fn refresh(&mut self, editor_session: &bayleaf_engine::Session) {
        let modified = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        // A data file shows again when its shape changes, too.
        let shape_modified = self.data_shape_path(editor_session).and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        if self.info.kind.is_empty() || modified != self.modified || shape_modified != self.data_shape_modified {
            self.info = asset_info::describe(editor_session, &self.path);
            self.modified = modified;
            self.texture = None;
            self.markdown = if crate::markdown_view::is_markdown(&self.path) { crate::markdown_view::read(&self.path) } else { None };
            let is_input = self.path.extension().is_some_and(|e| e == bayleaf_engine::input_cmds::INPUT_EXTENSION);
            self.input = is_input.then(|| bayleaf_engine::input_cmds::read_asset(editor_session, &self.path).map(|a| crate::input_editor::Draft::of(&a)));
            let is_lighting = self.path.extension().is_some_and(|e| e == bayleaf_engine::scene::lighting::EXTENSION);
            self.lighting = is_lighting.then(|| bayleaf_engine::scene::lighting::Lighting::load(&self.path).map_err(|e| e.to_string()));
            let is_post = self.path.extension().is_some_and(|e| e == bayleaf_engine::scene::post::EXTENSION);
            self.post = is_post.then(|| bayleaf_engine::scene::post::PostProcessing::load(&self.path).map_err(|e| e.to_string()));
            self.import = ImportSettings::defaults_for(&self.path).map(|defaults| ImportSettings::read_for(&self.path).map(|s| s.unwrap_or(defaults)));
            let is_style = self.path.extension().is_some_and(|e| e == bayleaf_interface::STYLE_EXTENSION);
            self.style = is_style.then(|| bayleaf_interface::StyleSheet::load(&self.path));
            let extension = self.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            let data = bayleaf_engine::scene::data::DataFile::load;
            let shape = bayleaf_engine::scene::data::DataShape::load;
            self.shape = (extension == bayleaf_engine::scene::data::SHAPE_EXTENSION).then(|| shape(&self.path).map_err(|e| e.to_string()));
            self.data = (extension == bayleaf_engine::scene::data::DATA_EXTENSION).then(|| data(&self.path).map_err(|e| e.to_string()));
            let shape_path = self.data_shape_path(editor_session);
            self.data_shape = shape_path.as_ref().map(|p| shape(p).map_err(|e| e.to_string()));
            self.data_shape_modified = shape_path.and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
            let enum_list = bayleaf_engine::scene::enums::EnumList::load;
            self.enum_list = (extension == bayleaf_engine::scene::enums::EXTENSION).then(|| enum_list(&self.path).map_err(|e| e.to_string()));
            let picture = bayleaf_render::assets::picture::PictureFile::load;
            self.picture = (extension == bayleaf_render::assets::picture::EXTENSION).then(|| picture(&self.path).map(|p| [p.width, p.height]));
            self.variant = if extension == "bmaterial" { bayleaf_engine::material_props::read_variant_file(&self.path) } else { None };
        }
    }
}

/// What a button on the file card asks for.
enum Action {
    OpenScene,
    OpenGraph,
    PlacePrefab,
    BuildScript,
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let Some(mut file) = editor.inspected_file.take() else { return };
    file.refresh(&editor.session);
    let t = theme::tokens(ui);
    let name = file.path.file_name().map_or_else(|| file.path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let shown_path = file.path.strip_prefix(editor.session.script_dir()).map_or_else(|_| file.path.clone(), Path::to_path_buf);
    let mut action = None;
    let mut save_input = None;
    let mut changed_lighting = None;
    let mut changed_post = None;
    let mut make_lookup = false;
    let mut changed_style = None;
    let mut changed_import = None;
    let mut changed_shape = None;
    let mut data_edit = None;
    let mut changed_enum = None;
    let mut make_tiles = None;
    let mut picture_size = None;
    let mut solid_tile = None;
    let mut one_way_tile = None;
    let mut tile_normal = None;
    let mut tile_rules = None;
    let mut make_sheet = None;
    let mut bake_font = false;
    let mut pack_changes = Vec::new();
    let mut variant_changes = (Vec::new(), false);
    let images = if file.info.kind == "Tile Set" || file.lighting.is_some() || file.post.is_some() { editor.project.image_files() } else { Vec::new() };
    let tile_set = (file.info.kind == "Tile Set").then(|| editor.tiles.get(ui.ctx(), &editor.session.script_dir(), &file.path.to_string_lossy()));
    // The files a data file's fields may name, and the project's shapes.
    let files: Vec<String> =
        [editor.project.prefab_files(), editor.project.sound_files(), editor.project.material_files(), editor.project.data_files()].concat();
    let shapes = editor.project.shape_files();
    let enum_files = editor.project.enum_files();
    let base = editor.session.script_dir();

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(file.info.kind).small().color(t.text_muted));
        ui.add(egui::Label::new(egui::RichText::new(&name).heading()).truncate()).on_hover_text(shown_path.display().to_string());
        ui.add(egui::Label::new(egui::RichText::new(shown_path.display().to_string()).small().color(t.text_muted)).truncate());
        ui.add_space(6.0);

        variant_changes = variant_section(editor, ui, t, &file.path, file.variant.as_ref());
        if file.info.kind == "Image" {
            image_preview(ui, &mut file, &name);
            // Cut into tiles, for tile maps to paint with.
            if let Ok(relative) = file.path.strip_prefix(&base) {
                theme::section(t).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let label = ui.label(tl("Tile size"));
                        ui.add(crate::number::whole(&mut file.tile_size[0], |d| d.range(1..=4096).suffix(" px"))).labelled_by(label.id);
                        ui.add(crate::number::whole(&mut file.tile_size[1], |d| d.range(1..=4096).suffix(" px"))).labelled_by(label.id);
                        if ui.button(tl("Make Tile Set")).on_hover_text(tl("Cut the image into tiles of this size, in a .btileset file beside it")).clicked() {
                            make_tiles = Some((relative.to_string_lossy().replace('\\', "/"), file.tile_size));
                        }
                    });
                });
                ui.add_space(theme::SECTION_GAP);
                // A frame of a rendered sequence (walk_0001.png): its frames packed into a sheet.
                let numbered = bayleaf_render::assets::sequence::numbered(&name).filter(|(_, _, normal)| !normal);
                if let Some((sequence, number, _)) = numbered {
                    let from = relative.to_string_lossy().replace('\\', "/");
                    make_sheet = sequence_section(ui, t, &mut file, &sequence, number, &from);
                    ui.add_space(theme::SECTION_GAP);
                }
            }
        }
        // A tile set's tiles; right-click or Solid makes a tile solid for 2D Physics.
        match &tile_set {
            Some(Ok(shown)) => {
                let picked = crate::tile_palette::palette(ui, shown, &mut file.tile, tl("Tiles"));
                let mut toggle = picked.toggle;
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::tf("Tile {tile}", &[("tile", &file.tile.to_string())]));
                    let mut solid = shown.set.is_solid(file.tile);
                    if ui.checkbox(&mut solid, tl("Solid")).on_hover_text(tl("2D Physics gives this tile a collider wherever it is painted")).changed() {
                        toggle = Some(file.tile);
                    }
                    // A solid tile may be solid from one side only, turned by its angle.
                    let one_way = shown.set.one_way(file.tile).copied();
                    if shown.set.is_solid(file.tile) {
                        let mut is_one_way = one_way.is_some();
                        let hint = tl("Solid from one side only: bodies land on it and pass through it from the others");
                        if ui.checkbox(&mut is_one_way, tl("One Way")).on_hover_text(hint).changed() {
                            one_way_tile = Some((file.tile, is_one_way, one_way.map_or(0.0, |o| o.angle)));
                        }
                    }
                    if let Some(o) = one_way {
                        let mut angle = o.angle;
                        let label = ui.label(tl("Angle"));
                        let field = ui
                            .add(egui::DragValue::new(&mut angle).range(-360.0..=360.0).suffix("°"))
                            .labelled_by(label.id)
                            .on_hover_text(tl("Degrees counter-clockwise the solid side is turned from the tile's top"));
                        if field.changed() {
                            one_way_tile = Some((file.tile, true, angle));
                        }
                    }
                });
                solid_tile = toggle.map(|tile| (tile, !shown.set.is_solid(tile)));
                // Joined groups, and the chosen tile's animation.
                ui.add_space(4.0);
                tile_rules = crate::tile_palette::rules_rows(ui, &shown.set, file.tile, &mut file.tile_rules);
                // Its normal map turns tiles and frames toward point and spot 2D lights.
                let field = crate::inspector::FileField {
                    component: "tileSet",
                    field: "normal",
                    label: "Normal Map",
                    none: "None (flat)",
                    no_files: "No .png files in the project folder",
                    files: images.clone(),
                    problem: None,
                    editable: false,
                };
                tile_normal = crate::inspector::file_row(ui, t, &field, &shown.set.normal, &base, &mut None);
                // A sheet made from rendered frames is made again from them.
                if let Some(source) = &shown.set.sequence {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(crate::i18n::tf("Made from {frames}", &[("frames", &source.from)])).color(t.text_muted));
                        if ui.button(tl("Update from Frames")).on_hover_text(tl("Pack the frames again, as they are rendered now")).clicked() {
                            make_sheet = Some(serde_json::json!({ "path": shown_relative(&file.path, &base) }));
                        }
                    });
                }
                ui.add_space(theme::SECTION_GAP);
            }
            Some(Err(problem)) => {
                ui.add(egui::Label::new(crate::i18n::tf("This tile set does not read: {problem}", &[("problem", problem)])).wrap());
                ui.add_space(theme::SECTION_GAP);
            }
            None => {}
        }
        // A Camera Picture's size; its pixels come from the camera that names it.
        picture_size = file.picture.as_mut().and_then(|read| read.as_mut().ok()).and_then(|size| picture_section(ui, t, size));
        if file.info.kind == "Material" {
            material_picture(ui, &mut editor.thumbnails, &file.path, &name);
        }
        if file.info.kind == "Interface" {
            interface_preview(ui, editor, &file.path);
        }
        if file.info.kind == "Font" {
            bake_font = font_preview(ui, editor, &file.path, &name);
        }
        // The open scene's own settings, under its file.
        if editor.session.scene_path() == Some(file.path.as_path()) {
            crate::scene_settings::show(editor, ui);
            ui.add_space(theme::SECTION_GAP);
        }
        // A lighting asset is edited here; every scene that names it changes.
        if let Some(Ok(lighting)) = file.lighting.as_mut()
            && crate::scene_settings::lighting_editor(ui, lighting, &images)
        {
            changed_lighting = Some(lighting.clone());
        }
        // A post-processing asset is edited here; every scene and camera that names it changes.
        if let Some(Ok(post)) = file.post.as_mut() {
            if crate::scene_settings::post_editor(ui, post, &images, &mut make_lookup) {
                changed_post = Some(post.clone());
            }
            if make_lookup {
                changed_post = Some(post.clone());
            }
        }

        // An interface style file is edited here; every layout using it changes.
        if let Some(Ok(style)) = file.style.as_mut()
            && crate::style_editor::show(ui, style)
        {
            changed_style = Some(style.clone());
        }

        // A data shape's fields are edited here; every data file naming it reads them.
        match file.shape.as_mut() {
            Some(Ok(shape)) => {
                let mut enums = crate::data_editor::Enums { files: &enum_files, base: &base, names: &mut editor.enums };
                changed_shape = crate::data_editor::shape_editor(ui, shape, &files, &mut enums);
                ui.add_space(theme::SECTION_GAP);
            }
            Some(Err(problem)) => {
                ui.add(egui::Label::new(crate::i18n::tf("This data shape does not read: {problem}", &[("problem", problem)])).wrap());
                ui.add_space(theme::SECTION_GAP);
            }
            None => {}
        }
        // A data file's values are edited here; every script and scene naming it reads them.
        match file.data.as_ref() {
            Some(Ok(data)) => {
                let mut enums = crate::data_editor::Enums { files: &enum_files, base: &base, names: &mut editor.enums };
                data_edit = crate::data_editor::data_editor(ui, data, file.data_shape.as_ref(), &shapes, &files, &mut enums);
                ui.add_space(theme::SECTION_GAP);
            }
            Some(Err(problem)) => {
                ui.add(egui::Label::new(crate::i18n::tf("This data file does not read: {problem}", &[("problem", problem)])).wrap());
                ui.add_space(theme::SECTION_GAP);
            }
            None => {}
        }

        // An enum's names are edited here; every field and property taking its choices offers them.
        match file.enum_list.as_mut() {
            Some(Ok(list)) => {
                changed_enum = crate::data_editor::enum_editor(ui, list);
                ui.add_space(theme::SECTION_GAP);
            }
            Some(Err(problem)) => {
                ui.add(egui::Label::new(crate::i18n::tf("This enum does not read: {problem}", &[("problem", problem)])).wrap());
                ui.add_space(theme::SECTION_GAP);
            }
            None => {}
        }

        // How a model or image is read; saved beside it, and every scene using it reads it again.
        match file.import.as_mut() {
            Some(Ok(settings)) => {
                if import_settings(ui, settings) {
                    changed_import = Some(settings.clone());
                }
                ui.add_space(theme::SECTION_GAP);
            }
            Some(Err(problem)) => {
                ui.add(egui::Label::new(crate::i18n::tf("Its import settings do not read: {problem}", &[("problem", problem)])).wrap());
                ui.add_space(theme::SECTION_GAP);
            }
            None => {}
        }

        theme::section(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("file rows").num_columns(2).spacing([12.0, 4.0]).min_row_height(ROW_HEIGHT - 4.0).show(ui, |ui| {
                if file.info.kind != "Folder" && file.info.kind != "Script Source" {
                    ui.label(egui::RichText::new(tl("Size on disk")).color(t.text_muted));
                    ui.label(file_size(file.info.bytes));
                    ui.end_row();
                }
                for (label, value) in &file.info.rows {
                    ui.label(egui::RichText::new(label).color(t.text_muted));
                    ui.add(egui::Label::new(value).wrap());
                    ui.end_row();
                }
            });
        });
        ui.add_space(theme::SECTION_GAP);

        if !file.info.problems.is_empty() {
            theme::section(t).fill(t.warning).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(tl("Problems")).strong().color(t.on_warning));
                for problem in &file.info.problems {
                    ui.add(egui::Label::new(egui::RichText::new(problem).color(t.on_warning)).wrap());
                }
            });
            ui.add_space(theme::SECTION_GAP);
        }

        let button = match file.info.kind {
            "Scene" | "Project" => Some(("Open Scene", "Open it in place of the current scene", Action::OpenScene)),
            "Material" | "Visual Script" => Some(("Open in Graph Editor", "Edit its nodes in the Graph panel", Action::OpenGraph)),
            "Prefab" => Some(("Place in Scene", "Adds a linked copy to the scene", Action::PlacePrefab)),
            "Script Source" => Some(("Build Script", "Build it to WebAssembly, next to its folder", Action::BuildScript)),
            _ => None,
        };
        if let Some((label, hint, chosen)) = button
            && ui.button(label).on_hover_text(hint).clicked()
        {
            action = Some(chosen);
        }

        if let Some(draft) = file.input.as_mut() {
            ui.add_space(6.0);
            match draft {
                Ok(draft) => save_input = crate::input_editor::show(ui, draft),
                Err(problem) => {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(crate::i18n::tf("This Input Map does not read: {problem}", &[("problem", &problem.to_string())])).color(t.text),
                        )
                        .wrap(),
                    );
                }
            }
        } else if file.markdown.is_some() {
            markdown_contents(ui, &mut file);
        } else if let Some(text) = &file.info.text {
            ui.add_space(6.0);
            let label = ui.label(egui::RichText::new(tl("Contents")).small().color(t.text_muted));
            theme::section(t).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::both().id_salt("file text").max_height(TEXT_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
                    let response = ui.add(egui::Label::new(egui::RichText::new(text).monospace()).extend().selectable(true));
                    response.labelled_by(label.id);
                });
            });
        }
        // The packs it is tagged with, for a file of the project.
        if file.path.is_file()
            && let Ok(relative) = file.path.strip_prefix(&base)
        {
            ui.add_space(theme::SECTION_GAP);
            pack_changes = crate::packs_view::file_section(editor, ui, t, &relative.to_string_lossy().replace('\\', "/"));
        }
        // The project's files that name it (or, for a folder, a file in it).
        if editor.session.project_dir().is_some_and(|project| file.path.starts_with(project) && file.path != project) {
            ui.add_space(theme::SECTION_GAP);
            crate::usages_view::file_section(editor, ui, t, &file.path);
        }
    });
    crate::packs_view::apply(editor, pack_changes);
    write_variant(editor, &file.path, variant_changes);

    // An edited Input Map is saved; its new time on disk is taken, so the edits are not read back.
    if let Some(asset) = save_input
        && editor.dispatch("input.asset.set", &serde_json::json!({ "path": file.path, "asset": { "start": asset.start, "maps": asset.maps } }), None).is_some()
    {
        file.modified = std::fs::metadata(&file.path).and_then(|m| m.modified()).ok();
    }
    // An edited lighting asset is written; its new time on disk is taken, so it is not read back.
    if let Some(lighting) = changed_lighting
        && editor.dispatch("lighting.set", &serde_json::json!({ "path": file.path, "lighting": lighting }), None).is_some()
    {
        file.modified = std::fs::metadata(&file.path).and_then(|m| m.modified()).ok();
    }
    // A style that does not read is not written; the status bar says why, and the edit stays to fix.
    if let Some(style) = changed_style
        && editor.dispatch("ui.style.set", &serde_json::json!({ "path": file.path, "style": style }), None).is_some()
    {
        file.modified = std::fs::metadata(&file.path).and_then(|m| m.modified()).ok();
    }
    if make_lookup && let Some(mut post) = changed_post.take() {
        // A free name beside the asset: "<name> lookup.png", then "<name> lookup 2.png" and on.
        let stem = file.path.file_stem().map_or_else(|| "post".to_owned(), |s| s.to_string_lossy().into_owned());
        let folder = file.path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let free = (1..1000).map(|i| folder.join(if i == 1 { format!("{stem} lookup.png") } else { format!("{stem} lookup {i}.png") })).find(|p| !p.exists());
        if let Some(target) = free
            && let Some(made) = editor.dispatch("post.lookup.neutral", &serde_json::json!({ "path": target }), None)
        {
            post.color.lookup = made["relative"].as_str().unwrap_or_default().to_owned();
            post.color.enabled = true;
            if let Some(Ok(shown)) = file.post.as_mut() {
                *shown = post.clone();
            }
            changed_post = Some(post);
        }
    }
    if let Some(post) = changed_post
        && editor.dispatch("post.set", &serde_json::json!({ "path": file.path, "post": post }), None).is_some()
    {
        file.modified = std::fs::metadata(&file.path).and_then(|m| m.modified()).ok();
    }
    // An edited shape is written; its time on disk is taken, so the edits stay as typed.
    if let Some(shape) = changed_shape
        && editor.dispatch("data.shape.set", &serde_json::json!({ "path": file.path, "shape": shape }), None).is_some()
    {
        file.modified = std::fs::metadata(&file.path).and_then(|m| m.modified()).ok();
    }
    // An edited enum is written; its time on disk is taken, so the edits stay as typed.
    if let Some(list) = changed_enum
        && editor.dispatch("enum.set", &serde_json::json!({ "path": file.path, "values": list.values, "flags": list.flags }), None).is_some()
    {
        file.modified = std::fs::metadata(&file.path).and_then(|m| m.modified()).ok();
    }
    // A data file's change is written, and the file read again with what it now holds.
    if let Some(edit) = data_edit {
        let written = match (edit, file.data.as_ref()) {
            (crate::data_editor::DataEdit::Shape(shape), Some(Ok(data))) => {
                let mut data = data.clone();
                data.shape = shape;
                editor.dispatch("data.set", &serde_json::json!({ "path": file.path, "data": data }), None)
            }
            (crate::data_editor::DataEdit::Field(name, value), _) => {
                editor.dispatch("data.field.set", &serde_json::json!({ "path": file.path, "name": name, "value": value }), None)
            }
            _ => None,
        };
        if written.is_some() {
            file.modified = None;
        }
    }
    if let Some(settings) = changed_import {
        let mut given = serde_json::Map::new();
        if let Some(model) = &settings.model {
            given.insert("model".to_owned(), serde_json::json!(model));
        }
        if let Some(image) = &settings.image {
            given.insert("image".to_owned(), serde_json::json!(image));
        }
        if let Some(sound) = &settings.sound {
            given.insert("sound".to_owned(), serde_json::json!(sound));
        }
        if let Some(font) = &settings.font {
            given.insert("font".to_owned(), serde_json::json!(font));
        }
        if editor.dispatch("asset.importSettings.set", &serde_json::json!({ "path": file.path, "settings": given }), None).is_none() {
            // Refused (the status line says why): show what is saved again.
            file.import = ImportSettings::defaults_for(&file.path).map(|defaults| ImportSettings::read_for(&file.path).map(|s| s.unwrap_or(defaults)));
        }
    }
    if bake_font {
        editor.dispatch("asset.font.rebuild", &serde_json::json!({ "path": file.path }), None);
        file.info = asset_info::describe(&editor.session, &file.path);
    }
    if let Some((tile, solid)) = solid_tile {
        editor.dispatch("tileset.solid.set", &serde_json::json!({ "path": file.path, "tiles": [tile], "solid": solid }), None);
    }
    if let Some((tile, one_way, angle)) = one_way_tile {
        editor.dispatch("tileset.oneWay.set", &serde_json::json!({ "path": file.path, "tiles": [tile], "oneWay": one_way, "angle": angle }), None);
    }
    if let Some(normal) = tile_normal {
        editor.dispatch("tileset.normal.set", &serde_json::json!({ "path": file.path, "normal": normal }), None);
    }
    if let Some((command, mut params)) = tile_rules {
        params["path"] = serde_json::json!(file.path);
        editor.dispatch(command, &params, None);
    }
    picture_size.map(|[width, height]| editor.dispatch("picture.setSize", &serde_json::json!({ "path": file.path, "width": width, "height": height }), None));
    let mut made_tiles = None;
    if let Some((image, tile_size)) = make_tiles
        && let Some(made) = editor.dispatch("tileset.create", &serde_json::json!({ "image": image, "tileSize": tile_size }), None)
    {
        made_tiles = made["path"].as_str().map(PathBuf::from);
    }
    if let Some(params) = make_sheet
        && let Some(made) = editor.dispatch("asset.sequence.import", &params, None)
    {
        // Shown in place of the frame; a sheet made again stays shown, and reads again as it changed.
        made_tiles = made["path"].as_str().map(PathBuf::from).filter(|p| *p != file.path);
    }
    let path = file.path.clone();
    // Something on the card (Edit on the scene's lighting) may have chosen another file to show.
    if editor.inspected_file.is_none() {
        editor.inspected_file = Some(file);
    }
    // A tile set just made is shown in place of its image.
    if let Some(made) = made_tiles {
        editor.inspect_file(made);
    }
    match action {
        Some(Action::OpenScene) => editor.open_scene(&path),
        Some(Action::OpenGraph) => editor.open_graph(&path),
        Some(Action::PlacePrefab) => editor.place_prefab(&path),
        Some(Action::BuildScript) => editor.build_script(&path),
        None => {}
    }
}

/// `path` relative to the project folder, with forward slashes.
/// A Camera Picture's width and height, from 16 to 2048 pixels: the size to write when one changes
/// and is let go.
fn picture_section(ui: &mut egui::Ui, t: &theme::Tokens, size: &mut [u32; 2]) -> Option<[u32; 2]> {
    use bayleaf_render::assets::picture::{MAX_SIDE, MIN_SIDE};
    let mut chosen = None;
    theme::section(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(tl("Size"));
            for (side, hover) in [(0, tl("Width of the picture in pixels")), (1, tl("Height of the picture in pixels"))] {
                let field =
                    ui.add(crate::number::whole(&mut size[side], |d| d.range(MIN_SIDE..=MAX_SIDE).suffix(" px"))).labelled_by(label.id).on_hover_text(hover);
                if field.drag_stopped() || (field.changed() && !field.dragged()) {
                    chosen = Some(*size);
                }
            }
        });
        let note = tl("The camera whose Camera Picture names this file draws into it, before each frame; materials, sprites and interface images show it.");
        ui.add(egui::Label::new(egui::RichText::new(note).small().color(t.text_muted)).wrap());
    });
    ui.add_space(theme::SECTION_GAP);
    chosen
}

fn shown_relative(path: &Path, base: &Path) -> String {
    path.strip_prefix(base).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// Make Sprite Sheet for a frame of a rendered sequence: the frames a second and the pivot, then
/// a button for this sequence and one for every sequence in its folder. Returns the import to run.
fn sequence_section(ui: &mut egui::Ui, t: &theme::Tokens, file: &mut Inspected, sequence: &str, number: u64, from: &str) -> Option<serde_json::Value> {
    let mut chosen = None;
    theme::headed(t, "Image Sequence").show(ui, |ui| {
        let said = if sequence.is_empty() {
            crate::i18n::tf("Frame {number} of a numbered sequence", &[("number", &number.to_string())])
        } else {
            crate::i18n::tf("Frame {number} of the sequence {name}", &[("number", &number.to_string()), ("name", sequence)])
        };
        ui.add(egui::Label::new(egui::RichText::new(said).color(t.text_muted)).wrap());
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(tl("Frame rate"));
            ui.add(egui::DragValue::new(&mut file.sequence_rate).range(1.0..=bayleaf_engine::scene::components::MAX_FRAME_RATE).suffix(tl(" fps")))
                .labelled_by(label.id);
        });
        ui.checkbox(&mut file.sequence_feet, tl("Stands on the frame's bottom edge"))
            .on_hover_text(tl("The object's position is the frames' bottom middle, where feet are, instead of their centre"));
        let params = |from: &str| {
            let pivot = if file.sequence_feet { [0.5, 0.0] } else { [0.5, 0.5] };
            serde_json::json!({ "from": from, "rate": file.sequence_rate, "pivot": pivot })
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button(tl("Make Sprite Sheet")).on_hover_text(tl("Pack this sequence's frames, trimmed, into one image with a tile set and a clip")).clicked()
            {
                chosen = Some(params(from));
            }
            let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
            if ui.button(tl("From the Whole Folder")).on_hover_text(tl("One sheet with a clip for each sequence in this folder")).clicked() {
                chosen = Some(params(folder));
            }
        });
    });
    chosen
}

/// An interface layout as a game shows it, at a screen size chosen above it.
fn interface_preview(ui: &mut egui::Ui, editor: &mut Editor, path: &Path) {
    let t = theme::tokens(ui);
    let screens = crate::game_interface::PREVIEW_SCREENS;
    let chosen = editor.interface_preview_screen.min(screens.len() - 1);
    crate::value_editor::row(ui, t, "Screen", |ui, label, width| {
        craft_ui::ComboBox::from_id_salt("interface preview screen")
            .selected_text(tl(screens[chosen].0))
            .width(width)
            .show_ui(ui, |ui| {
                for (i, (name, _)) in screens.iter().enumerate() {
                    if ui.selectable_label(i == chosen, tl(name)).clicked() {
                        editor.interface_preview_screen = i;
                    }
                }
            })
            .response
            .labelled_by(label);
    });
    if ui.button(tl("Edit in Interface Panel")).on_hover_text(tl("Change its elements and their style, with the preview beside them")).clicked() {
        editor.open_interface(path);
    }
    let base = editor.session.script_dir();
    let relative = path.strip_prefix(&base).unwrap_or(path).to_string_lossy().into_owned();
    let screen = screens[editor.interface_preview_screen.min(screens.len() - 1)].1;
    if let Err(problem) =
        crate::game_interface::preview(ui, egui::vec2(ui.available_width(), f32::INFINITY), screen, &base, &relative, &mut editor.game_interfaces)
    {
        ui.add(
            egui::Label::new(egui::RichText::new(crate::i18n::tf("This interface does not read: {problem}", &[("problem", &problem)])).color(t.text)).wrap(),
        );
    }
    ui.add_space(theme::SECTION_GAP);
}

/// A model's scale and up axis, an image's mipmaps, colour space and compression, or whether a
/// sound streams. True when a change is finished (a drag let
/// go, a number typed in, a choice made), so the file is not written on every step of a drag.
fn import_settings(ui: &mut egui::Ui, settings: &mut ImportSettings) -> bool {
    let t = theme::tokens(ui);
    let mut done = false;
    theme::headed(t, "Import Settings").show(ui, |ui| {
        if let Some(model) = settings.model.as_mut() {
            done |= model_import(ui, model);
        }
        if let Some(image) = settings.image.as_mut() {
            done |= image_import(ui, image);
        }
        if let Some(sound) = settings.sound.as_mut() {
            done |= sound_import(ui, sound);
        }
        if let Some(font) = settings.font.as_mut() {
            done |= font_import(ui, font);
        }
    });
    done
}

/// The characters a font's atlas bakes ahead, its size and what it holds; true when a change is
/// finished. Characters outside them are added as text needs them.
pub(crate) fn font_import(ui: &mut egui::Ui, font: &mut FontImport) -> bool {
    use bayleaf_render::assets::font::{ATLAS_SIZES, CharRange};
    let t = theme::tokens(ui);
    let mut done = false;
    crate::value_editor::row(ui, t, "Characters", |ui, _, _| {
        ui.vertical(|ui| {
            for (range, label, hint) in [
                (CharRange::Digits, "Digits and Punctuation", "0 to 9, the space and the marks between words"),
                (CharRange::Latin, "Latin", "English and the languages of western Europe"),
                (CharRange::LatinExtended, "Latin Extended", "Polish, Czech, Turkish and the other languages written in Latin letters"),
                (CharRange::Greek, "Greek", "The Greek alphabet"),
                (CharRange::Cyrillic, "Cyrillic", "Russian, Ukrainian, Bulgarian, Serbian and others"),
            ] {
                let mut on = font.ranges.contains(&range);
                // The last one left stays, unless more characters are written below.
                let last = on && font.ranges.len() == 1 && font.text.is_empty();
                let response = ui.add_enabled(!last, egui::Checkbox::new(&mut on, tl(label))).on_hover_text(tl(hint));
                if response.changed() {
                    if on {
                        font.ranges.push(range);
                    } else {
                        font.ranges.retain(|r| *r != range);
                    }
                    done = true;
                }
            }
        });
    });
    crate::value_editor::row(ui, t, "More Characters", |ui, label, width| {
        let response = ui
            .add(egui::TextEdit::singleline(&mut font.text).desired_width(width).char_limit(bayleaf_render::assets::import::MAX_FONT_TEXT))
            .labelled_by(label)
            .on_hover_text(tl("Other letters to bake ahead, written out: a title's, or a language's own"));
        done |= response.lost_focus() && !(font.text.is_empty() && font.ranges.is_empty());
    });
    crate::value_editor::row(ui, t, "Atlas Size", |ui, label, width| {
        craft_ui::ComboBox::from_id_salt("font atlas size")
            .selected_text(format!("{0} × {0}", font.atlas_size))
            .width(width)
            .show_ui(ui, |ui| {
                for size in ATLAS_SIZES {
                    done |= ui.selectable_value(&mut font.atlas_size, size, format!("{size} × {size}")).changed();
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(tl("The baked picture's side in pixels; a bigger one holds more letters, each drawn larger"));
    });
    crate::value_editor::row(ui, t, "Atlas Holds", |ui, _, _| {
        ui.vertical(|ui| {
            for (kind, label, hint) in [
                (AtlasKind::Distance, "Distance Field", "How far each pixel is from the letters' edge: sharp at any size, with outlines"),
                (AtlasKind::Coverage, "Coverage", "How much of each pixel the letters cover: exact at the size baked, for pixel fonts"),
            ] {
                done |= ui.radio_value(&mut font.atlas, kind, tl(label)).on_hover_text(tl(hint)).changed();
            }
        });
    });
    done
}

/// A line of text in the font, drawn as game interfaces draw it, and a button that bakes its atlas
/// now. True when the button is pressed.
fn font_preview(ui: &mut egui::Ui, editor: &mut Editor, path: &Path, name: &str) -> bool {
    let base = editor.session.script_dir();
    let relative = path.strip_prefix(&base).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let mut style = bayleaf_interface::Style::defaults(bayleaf_interface::Kind::Text);
    style.font_family = relative;
    style.font_size = 22.0;
    let family = editor.game_interfaces.fonts_mut().family(ui.ctx(), &base, &style, "en");
    let t = theme::tokens(ui);
    let sample = tl("The quick brown fox jumps over the lazy dog. 0123456789");
    let response = ui.add(egui::Label::new(egui::RichText::new(sample).font(egui::FontId::new(22.0, family)).color(t.text)).wrap());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, crate::i18n::tf("Preview of {name}: {sample}", &[("name", name), ("sample", sample)]))
    });
    let pressed = ui
        .button(tl("Bake Atlas Now"))
        .on_hover_text(tl("Bakes the letters its import settings choose into the atlas now, instead of when text first draws in it"))
        .clicked();
    ui.add_space(theme::SECTION_GAP);
    pressed
}

/// A model's scale, up axis and whether it is placed as objects; true when a change is finished.
pub(crate) fn model_import(ui: &mut egui::Ui, model: &mut ModelImport) -> bool {
    let t = theme::tokens(ui);
    let mut done = false;
    crate::value_editor::row(ui, t, "Scale", |ui, label, width| {
        let response = ui
            .add_sized([width.min(120.0), ROW_HEIGHT - 4.0], egui::DragValue::new(&mut model.scale).speed(0.01).range(0.0001..=10_000.0).max_decimals(4))
            .wrap_drag()
            .labelled_by(label)
            .on_hover_text(tl("Every position times this: 0.01 for a model made in centimetres"));
        done |= response.drag_stopped() || response.lost_focus() || (response.changed() && !response.dragged() && !response.has_focus());
    });
    crate::value_editor::row(ui, t, "Up Axis", |ui, _, _| {
        for (axis, label, hint) in [
            (UpAxis::Y, "Y Up", "The model was made with Y up, as the engine uses"),
            (UpAxis::Z, "Z Up", "The model was made with Z up: it is turned to stand up"),
        ] {
            if ui.radio_value(&mut model.up_axis, axis, tl(label)).on_hover_text(tl(hint)).changed() {
                done = true;
            }
        }
    });
    if ui
        .checkbox(&mut model.objects, tl("Place as Objects"))
        .on_hover_text(tl(
            "Placing the model makes an object for each of its parts, with their names and places, linked to the file: exporting it again updates them and keeps your changes",
        ))
        .changed()
    {
        done = true;
    }
    // When a model with levels of detail switches to a simpler one, as a share of the screen.
    crate::value_editor::row(ui, t, "Simpler Below", |ui, label, width| {
        let mut percent = model.detail_size() * 100.0;
        let response = ui
            .add_sized([width.min(120.0), ROW_HEIGHT - 4.0], egui::DragValue::new(&mut percent).speed(0.5).range(0.1..=100.0).max_decimals(1).suffix(tl("% of the screen")))
            .wrap_drag()
            .labelled_by(label)
            .on_hover_text(tl(
                "A model with levels of detail (parts named Rock_LOD0, Rock_LOD1 and on) draws its next simpler level when it covers less of the screen's height than this; each further level at half that",
            ));
        if response.changed() {
            model.detail_size = percent / 100.0;
        }
        done |= response.drag_stopped() || response.lost_focus() || (response.changed() && !response.dragged() && !response.has_focus());
    });
    done
}

/// An image's mipmaps, sharp pixels, colour space and compression; true when a change is made.
pub(crate) fn image_import(ui: &mut egui::Ui, image: &mut ImageImport) -> bool {
    let t = theme::tokens(ui);
    let mut done = false;
    if ui
        .checkbox(&mut image.mipmaps, tl("Mipmaps"))
        .on_hover_text(tl("Smaller copies for far away, so it does not shimmer; off keeps every pixel sharp, as pixel art wants"))
        .changed()
    {
        done = true;
    }
    if ui
        .checkbox(&mut image.sharp, tl("Sharp Pixels"))
        .on_hover_text(tl("Shown larger than it is, each pixel stays a sharp square instead of blending into the next, as pixel art wants"))
        .changed()
    {
        done = true;
    }
    crate::value_editor::row(ui, t, "Pixels Are", |ui, _, _| {
        for (space, label, hint) in [
            (ColorSpace::Color, "Colors", "Colours, stored as sRGB: shown as they look"),
            (ColorSpace::Data, "Data", "Plain numbers, read as stored: normal maps, roughness, masks"),
        ] {
            done |= ui.radio_value(&mut image.color_space, space, tl(label)).on_hover_text(tl(hint)).changed();
        }
    });
    crate::value_editor::row(ui, t, "Compression", |ui, _, _| {
        ui.vertical(|ui| {
            for (kind, label, hint) in [
                (Compression::None, "None", "Every pixel as it is: 4 bytes each"),
                (Compression::Bc1, "BC1", "Half a byte a pixel; transparency only on or off. Sides must be multiples of 4"),
                (Compression::Bc3, "BC3", "A byte a pixel, with smooth transparency. Sides must be multiples of 4"),
            ] {
                done |= ui.radio_value(&mut image.compression, kind, tl(label)).on_hover_text(tl(hint)).changed();
            }
        });
    });
    done
}

/// Whether a sound streams; true when changed.
pub(crate) fn sound_import(ui: &mut egui::Ui, sound: &mut SoundImport) -> bool {
    ui.checkbox(&mut sound.stream, tl("Stream"))
        .on_hover_text(tl("Read from the file as it plays, for long music: WAV, AIFF, MP3, Opus and AAC. Off decodes it whole the first time it plays"))
        .changed()
}

/// The image, fitted to the panel's width and the preview height, over a checkerboard so
/// transparent parts show.
fn image_preview(ui: &mut egui::Ui, file: &mut Inspected, name: &str) {
    if file.texture.is_none()
        && let Ok(image) = bayleaf_engine::render::assets::load_image(&file.path)
    {
        let pixels = egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
        file.texture = Some(ui.ctx().load_texture(format!("file preview {}", file.path.display()), pixels, egui::TextureOptions::LINEAR));
    }
    let Some(texture) = &file.texture else { return };
    let size = texture.size_vec2();
    let scale = (ui.available_width() / size.x).min(PREVIEW_HEIGHT / size.y).clamp(f32::MIN_POSITIVE, 1.0);
    let shown = size * scale;
    let t = theme::tokens(ui);
    ui.vertical_centered(|ui| {
        let (rect, response) = ui.allocate_exact_size(shown, egui::Sense::hover());
        checkerboard(ui.painter(), rect, t.surface, t.surface_hover);
        ui.painter().image(texture.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        let label =
            crate::i18n::tf("Preview of {name}, {width} × {height} pixels", &[("name", name), ("width", &size.x.to_string()), ("height", &size.y.to_string())]);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    });
    ui.add_space(6.0);
}

/// The material on a sphere, as its Project panel tile shows it, or why there is no picture.
fn material_picture(ui: &mut egui::Ui, thumbnails: &mut crate::thumbnails::Thumbnails, path: &Path, name: &str) {
    use crate::thumbnails::Thumb;
    let t = theme::tokens(ui);
    let thumb = thumbnails.get(path);
    let side = ui.available_width().min(PREVIEW_HEIGHT).min(crate::thumbnails::PIXELS as f32);
    ui.vertical_centered(|ui| {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
        let painter = ui.painter();
        let label = match &thumb {
            Thumb::Ready(texture) => {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                painter.add(egui::epaint::RectShape::filled(rect, theme::RADIUS, egui::Color32::WHITE).with_texture(*texture, uv));
                crate::i18n::tf("Preview of {name}: the material on a sphere", &[("name", name)])
            }
            other => {
                painter.rect_filled(rect, theme::RADIUS, t.surface);
                let text = match other {
                    Thumb::Failed(_) => tl("Does not compile"),
                    Thumb::Unavailable => tl("Drawing previews needs a graphics adapter"),
                    _ => tl("Drawing the preview…"),
                };
                let color = if matches!(other, Thumb::Failed(_)) { t.warning } else { t.text_muted };
                let galley = painter.layout(text.to_owned(), egui::FontId::proportional(12.0), color, side - 16.0);
                painter.galley(rect.center() - galley.size() / 2.0, galley, color);
                if matches!(other, Thumb::Failed(_)) {
                    crate::thumbnails::paint_warning(painter, rect.shrink(6.0), t);
                }
                crate::i18n::tf("Preview of {name}: {text}", &[("name", name), ("text", text)])
            }
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    });
    if let Thumb::Failed(error) = &thumb {
        ui.add(egui::Label::new(egui::RichText::new(error).small().color(t.warning)).wrap());
    }
    ui.add_space(6.0);
}

fn checkerboard(painter: &egui::Painter, rect: egui::Rect, a: egui::Color32, b: egui::Color32) {
    const CELL: f32 = 8.0;
    painter.rect_filled(rect, 0.0, a);
    let (columns, rows) = ((rect.width() / CELL).ceil() as usize, (rect.height() / CELL).ceil() as usize);
    for row in 0..rows {
        for column in (row % 2..columns).step_by(2) {
            let min = rect.min + egui::vec2(column as f32 * CELL, row as f32 * CELL);
            painter.rect_filled(egui::Rect::from_min_size(min, egui::vec2(CELL, CELL)).intersect(rect), 0.0, b);
        }
    }
}

/// A byte count in the unit that reads best.
pub(crate) fn file_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return crate::i18n::tf("{bytes} bytes", &[("bytes", &bytes.to_string())]);
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// A Markdown file's contents, formatted, or as written with Source.
fn markdown_contents(ui: &mut egui::Ui, file: &mut Inspected) {
    let t = theme::tokens(ui);
    let Some((flow, text)) = &file.markdown else { return };
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tl("Contents")).small().color(t.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let source = ui.add(egui::Button::selectable(file.show_source, "Source").small()).on_hover_text(tl("Show the Markdown as written"));
            if source.clicked() {
                file.show_source = !file.show_source;
            }
        });
    });
    theme::section(t).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if file.show_source {
            ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap().selectable(true));
        } else {
            crate::markdown_view::show(ui, flow);
        }
        if file.info.bytes > crate::markdown_view::MAX_BYTES {
            ui.label(
                egui::RichText::new(crate::i18n::tf("Only the first {kb} KB are shown.", &[("kb", &(crate::markdown_view::MAX_BYTES / 1024).to_string())]))
                    .small()
                    .color(t.text_muted),
            );
        }
    });
}

/// Writes a variant's changes (`material.variant.set` without the path), one at a time, stopping
/// at one refused. Each is an undo step; a value dragged or typed is one until the gesture `ended`.
fn write_variant(editor: &mut Editor, path: &Path, (changes, ended): (Vec<serde_json::Value>, bool)) {
    for mut params in changes {
        let key = params["name"].as_str().map(|name| format!("variant:{}:{name}:{}", path.display(), editor.gesture));
        params["path"] = serde_json::json!(path);
        if editor.dispatch("material.variant.set", &params, key.as_deref()).is_none() {
            break;
        }
    }
    if ended {
        editor.gesture += 1;
    }
}

/// A material variant's base, and the values it sets over the base's: each property of the base
/// with the variant's own value or the base's (muted), and Reset where it has its own. Returns the
/// changes to make, as `material.variant.set` takes them (without the path), and whether a drag or
/// typing of a value ended.
fn variant_section(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    path: &Path,
    variant: Option<&Result<bayleaf_engine::render::material::variant::MaterialVariant, String>>,
) -> (Vec<serde_json::Value>, bool) {
    use serde_json::{Value, json};
    let (mut changes, mut ended) = (Vec::new(), false);
    let variant = match variant {
        None => return (changes, ended),
        Some(Ok(variant)) => variant,
        Some(Err(problem)) => {
            ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tf("Warning: {problem}", &[("problem", problem)])).color(t.warning)).wrap());
            return (changes, ended);
        }
    };
    let root = editor.session.script_dir();
    let own = path.strip_prefix(&root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let materials: Vec<String> = editor.project.material_files().into_iter().filter(|m| *m != own).collect();
    let base = bayleaf_engine::material_props::material_at(&editor.session, &variant.base);
    theme::section(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(tl("A material made from another: its graph, with values of its own")).small().color(t.text_muted));
        crate::value_editor::row(ui, t, "Base", |ui, label, width| {
            let choice = crate::asset_picker::Choice { current: &variant.base, files: &materials, none: None, no_files: "No materials in the project" };
            let (list, picked) = crate::asset_picker::pick(ui, ("variant base", &own), &choice, |p| materials.iter().any(|m| m == p), width);
            list.labelled_by(label);
            if let Some(picked) = picked.filter(|p| *p != variant.base) {
                changes.push(json!({ "base": picked }));
            }
        });
        if ui.button(tl("Open Base")).on_hover_text(tl("Open the material this one is made from")).clicked() {
            editor.open_graph(&root.join(&variant.base));
        }
        match &base {
            Ok(material) if material.properties.is_empty() && variant.values.is_empty() => {
                ui.label(egui::RichText::new(tl("The base declares no properties to set.")).color(t.text_muted));
            }
            Ok(material) => {
                let held = serde_json::to_value(&variant.values).unwrap_or(Value::Null);
                let images = editor.project.image_files();
                let (made, done) = crate::inspector::material_rows(ui, t, &material.properties, Some(&held), &images, true);
                ended = done;
                if let Some(Value::Object(made)) = made {
                    let names: std::collections::BTreeSet<&String> = variant.values.keys().chain(made.keys()).collect();
                    for name in names {
                        let (before, after) = (variant.values.get(name), made.get(name));
                        if before != after {
                            changes.push(json!({ "name": name, "value": after.cloned().unwrap_or(Value::Null) }));
                        }
                    }
                }
            }
            Err(problem) => {
                ui.add(
                    egui::Label::new(egui::RichText::new(crate::i18n::tf("Warning: {problem}", &[("problem", &problem.to_string())])).color(t.warning)).wrap(),
                );
            }
        }
    });
    ui.add_space(theme::SECTION_GAP);
    (changes, ended)
}
