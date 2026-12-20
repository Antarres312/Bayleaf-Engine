//! L6: the egui editor shell. Panels change engine state only through registered commands.
//!
//! The menu bar and keyboard shortcuts are built from the command registry, so every menu entry
//! is also reachable from the CLI, the control channel and MCP. Panels are docked (see [`dock`])
//! and every colour and size comes from the theme tokens in [`theme`].

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod asset_picker;
mod bake_progress;
mod behaviour_panel;
pub mod brand;
mod console;
mod data_editor;
mod dialog;
mod disk_prompt;
mod dock;
mod drag_wrap;
mod enum_choices;
mod export_progress;
mod export_window;
mod file_drop;
mod file_inspector;
mod fonts;
pub mod frame_readout;
pub mod game_fonts;
pub mod game_interface;
mod game_size;
mod game_view;
pub mod picture_textures;
pub use game_view::picture_rect;
mod area_select;
mod bounds_tool;
mod folder_icon;
mod game_text_view;
pub mod gamepad;
mod gizmo;
mod graph_view;
mod guide;
mod hierarchy;
mod hint;
pub mod i18n;
mod input_editor;
mod inspector;
pub mod interface_picture;
mod interface_view;
mod markdown_view;
mod material_panel;
mod merge_window;
mod modules_window;
mod new_project_window;
mod node_inspector;
mod number;
mod outside_offer;
mod overlay;
mod packs_view;
pub mod personalization;
mod placing;
mod plane_panel;
mod plugin_parts;
mod plugins_view;
pub mod pointer_lock;
mod profiler_view;
mod project;
mod project_settings;
mod ramp_editor;
mod rebuild_view;
mod saves_section;
mod scene_settings;
mod scene_tools;
mod scene_view;
mod script_drawings;
mod script_info;
mod script_panel;
mod slice_tool;
mod spline_tool;
mod sprite_card;
mod style_editor;
mod terrain_brush;
mod theme;
mod thumbnails;
mod tile_palette;
mod timeline_view;
mod usages_view;
mod value_editor;
mod view_palette;
pub mod world_interface;

/// The window's GPU settings: egui's own, also asking for timestamp queries where the adapter has
/// them, so the Profiler can show the GPU's time, block-compressed images (BC) where it has those,
/// and the adapter's own sample counts, so multisampling can use 2 or 8 where the GPU has them. On
/// a computer, the backends are [`bayleaf_render::native_backends`] (OpenGL only without another).
pub fn wgpu_configuration() -> egui_wgpu::WgpuConfiguration {
    let mut config = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        #[cfg(not(target_arch = "wasm32"))]
        {
            setup.instance_descriptor.backends = bayleaf_render::native_backends();
        }
        let base = std::sync::Arc::clone(&setup.device_descriptor);
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut descriptor = base(adapter);
            let wanted = egui_wgpu::wgpu::Features::TIMESTAMP_QUERY
                | egui_wgpu::wgpu::Features::TEXTURE_COMPRESSION_BC
                | egui_wgpu::wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
            descriptor.required_features |= adapter.features() & wanted;
            descriptor
        });
    }
    config
}

pub use dock::{Layout, Panel};
pub use fonts::install_fonts;

use crate::i18n::tl;
use bayleaf_core::StableId;
use bayleaf_engine::scene::doc::EXTENSION;
use bayleaf_engine::{CommandInfo, CommandRegistry, Prompt, Session};
use serde_json::{Value, json};

/// Menus in the order they appear; menus not listed here follow in registry order. The Window
/// menu is the editor's own and sits before Help.
const MENU_ORDER: &[&str] = &["File", "Edit", "Object", "Play", "Help"];

/// Editor state shared by every panel.
pub struct Editor {
    registry: CommandRegistry,
    session: Session,
    status: String,
    /// A status line read out when shown, for a change away from the focus (an Active switch's).
    said: Option<String>,
    /// The primary selection: the object the Inspector shows and the handles act from.
    selected: Option<StableId>,
    /// The other selected objects (Ctrl or Shift + click), in the order they were added.
    also_selected: Vec<StableId>,
    profiler_view: profiler_view::ProfilerView,
    /// The Keyframes panel: the selected keys and where its keyboard is.
    keyframes_view: timeline_view::KeyframesView,
    /// What is typed in Add Component, and what was added lately.
    add_component: inspector::AddComponentSearch,
    /// The selection of each level underneath an open prefab, the scene's first.
    prefab_selections: Vec<(Option<StableId>, Vec<StableId>)>,
    /// Bumped when an edit gesture (a drag, a text field) ends, so the next edit gets its own undo step.
    gesture: u64,
    title: String,
    scene_view: scene_view::SceneView,
    game_view: game_view::GameView,
    /// What scripts drew for the frame, which the Scene and Game views paint.
    script_drawings: script_drawings::Cache,
    /// Game interfaces drawn over the Game view.
    game_interfaces: game_interface::GameInterfaces,
    /// Interfaces standing in the world, as the Game view and the Scene view draw them.
    world_game: world_interface::WorldInterfaces,
    world_scene: world_interface::WorldInterfaces,
    /// The Interface panel: the layout open in it and what is picked.
    interface_view: interface_view::InterfaceView,
    /// The Game Text panel: the text table open in it and what is being typed.
    game_text_view: game_text_view::GameTextView,
    /// The screen size the Inspector previews an interface layout at (an index of the sizes offered).
    interface_preview_screen: usize,
    /// Material pictures for the Project panel and the Inspector.
    thumbnails: thumbnails::Thumbnails,
    /// Play mode as last frame saw it: starting raises the Game view, stopping the scene view.
    was_playing: bool,
    /// Where play last stopped in a visual script, so its graph is brought forward once.
    script_stop: Option<(String, u32)>,
    /// When the model files that objects were placed from last changed, and when they were last
    /// looked at: a model exported again updates its objects.
    model_copies: ModelCopies,
    /// Projects opened lately, newest first, for File > Open Recent.
    recent_projects: Vec<std::path::PathBuf>,
    /// The project folder as last frame saw it, to notice when another one opens.
    last_project: Option<std::path::PathBuf>,
    dock: egui_dock::DockState<Panel>,
    /// The panel filling the whole dock area, when one is maximised (double-click its tab).
    maximized: Option<Panel>,
    hierarchy_filter: String,
    /// The object being renamed in the hierarchy, if any.
    renaming: Option<hierarchy::Rename>,
    /// Shown in the status bar while an agent can control the editor, e.g. its address.
    automation_note: Option<String>,
    theme_installed: bool,
    /// Logo texture and whether it was made for the dark theme.
    logo: Option<(egui::TextureHandle, bool)>,
    project: project::ProjectView,
    script_info: script_info::ScriptInfo,
    /// The names of the enums properties and fields take their choices from.
    enums: enum_choices::EnumChoices,
    graph_view: graph_view::GraphView,
    /// The views of the open graphs other than the one in use, by graph id.
    graph_views: std::collections::HashMap<u64, graph_view::GraphView>,
    /// The graph last worked in (pressed in, opened): it stays the one in use between frames.
    graph_focus: Option<u64>,
    /// A gamepad the UI tests hold, instead of the real one.
    #[cfg(test)]
    pub(crate) pad_for_tests: Option<bayleaf_engine::script::Pad>,
    /// The graphs whose tabs were drawn this frame, and last frame.
    graphs_drawn: Vec<u64>,
    graphs_drawn_before: Vec<u64>,
    /// A panel to bring to the front after this frame's panels are drawn.
    raise_panel: Option<Panel>,
    /// The objects last copied, as clipboard text, for Paste from a menu.
    clipboard: Option<String>,
    /// Text to put on the system clipboard at the end of the frame.
    copy_out: Option<String>,
    /// The window was asked to close while there are unsaved changes.
    close_asked: bool,
    /// The form a command asks with, while it is open.
    form: Option<Form>,
    /// The scene's own row in the hierarchy is selected.
    pub(crate) scene_selected: bool,
    /// The Export Game window, while it is open.
    export_window: Option<export_window::ExportWindow>,
    /// An edit naming a file outside the project, held while the editor asks whether to copy it in.
    outside_offer: Option<outside_offer::Offer>,
    /// The open files another program changed: looked at twice a second, and what is asked.
    pub(crate) disk: disk_prompt::DiskWatch,
    /// The held edit runs as asked, outside file and all.
    outside_allowed: bool,
    /// The New Project window, while it is open.
    pub(crate) new_project_window: Option<new_project_window::NewProjectWindow>,
    /// The Modules window, while it is open.
    pub(crate) modules_window: Option<modules_window::ModulesWindow>,
    /// The Mend Merge Conflicts window, while it is open.
    pub(crate) mend_window: Option<merge_window::MendWindow>,
    /// The sample counts the window's GPU can draw with, once it is known.
    pub(crate) gpu_samples: Option<Vec<u32>>,
    /// The export running in the background, from Export Game, and how the last one went.
    pub(crate) exports: export_progress::Exports,
    /// Light baking in the background (Bake Light).
    pub(crate) bakes: bake_progress::Bakes,
    /// The interface language setting (Window > Language).
    language: String,
    /// How the editor looks to the person using it (Project Settings > Preferences).
    pub(crate) personalization: personalization::Personalization,
    /// The language the fonts were last installed for.
    fonts_language: &'static str,
    /// Closing was confirmed; the next close request is let through.
    close_confirmed: bool,
    /// The editor rebuilding itself with the project's built-in plugins: what it asked and knows.
    pub(crate) rebuild: rebuild_view::RebuildView,
    /// The editor build to start once this editor has closed (`project.plugins.restart`).
    pub(crate) restarting: Option<bayleaf_engine::plugins::rebuild::Restart>,
    /// Script builds running in the background: the script's name and where the result arrives.
    builds: Vec<(String, std::sync::mpsc::Receiver<Result<bayleaf_engine::code_scripts::Built, String>>)>,
    /// The file clicked in the Project panel, shown in the Inspector while no object is selected.
    inspected_file: Option<file_inspector::Inspected>,
    /// Nodes selected in the Graph panel, which the Inspector shows until an object or a file is
    /// selected.
    inspected_nodes: Option<node_inspector::InspectedNodes>,
    /// Tile sets as shown, and the brush tile maps are painted with.
    tiles: tile_palette::Tiles,
    /// The Scene view's ground brushes (Sculpt Terrain, Paint Terrain, Paint Scatter).
    terrain_brush: terrain_brush::Brush,
    /// The chosen point of the selected Spline, and what the last change to its points did.
    spline: spline_tool::SplineState,
    /// The plugins' panels' fields, their tools' options, and what their parts showed last.
    parts: plugin_parts::PartsState,
    /// The Sprite Animation card's clip and frame being edited.
    sprite_clips: sprite_card::ClipEditing,
    /// Gamepads, read in play mode.
    gamepads: gamepad::Gamepads,
    /// The settings the Project Settings panel shows.
    project_settings: project_settings::Shown,
    /// The open project's packs and what each holds, as last read.
    packs: packs_view::PackCache,
    /// Which project files name which, as last looked at, and the file Find Usages lists.
    usages: usages_view::UsageCache,
    /// A graph node to select and show once its graph (the file) shows, asked by opening a usage.
    show_node: Option<(std::path::PathBuf, u32)>,
}

/// `session`, drawing the game's interfaces into the pictures `scene.render` makes.
pub fn with_interface_pictures(mut session: Session) -> Session {
    session.set_interface_painter(Box::new(interface_picture::InterfacePictures::default()));
    session
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            registry: CommandRegistry::with_builtins(),
            session: with_interface_pictures(Session::default()),
            status: String::new(),
            said: None,
            selected: None,
            also_selected: Vec::new(),
            gesture: 0,
            prefab_selections: Vec::new(),
            profiler_view: profiler_view::ProfilerView::default(),
            keyframes_view: timeline_view::KeyframesView::default(),
            add_component: inspector::AddComponentSearch::default(),
            title: String::new(),
            scene_view: scene_view::SceneView::new(),
            game_view: game_view::GameView::default(),
            script_drawings: script_drawings::Cache::default(),
            game_interfaces: game_interface::GameInterfaces::default(),
            world_game: world_interface::WorldInterfaces::default(),
            world_scene: world_interface::WorldInterfaces::default(),
            interface_view: interface_view::InterfaceView::default(),
            game_text_view: game_text_view::GameTextView::default(),
            interface_preview_screen: 0,
            thumbnails: thumbnails::Thumbnails::default(),
            was_playing: false,
            script_stop: None,
            model_copies: ModelCopies::default(),
            recent_projects: Vec::new(),
            last_project: None,
            dock: Layout::Standard.build(),
            maximized: None,
            hierarchy_filter: String::new(),
            renaming: None,
            automation_note: None,
            theme_installed: false,
            logo: None,
            project: project::ProjectView::default(),
            script_info: script_info::ScriptInfo::default(),
            enums: enum_choices::EnumChoices::default(),
            graph_view: graph_view::GraphView::default(),
            graph_views: std::collections::HashMap::new(),
            graph_focus: None,
            #[cfg(test)]
            pad_for_tests: None,
            graphs_drawn: Vec::new(),
            graphs_drawn_before: Vec::new(),
            raise_panel: None,
            clipboard: None,
            copy_out: None,
            close_asked: false,
            form: None,
            scene_selected: false,
            export_window: None,
            outside_offer: None,
            disk: disk_prompt::DiskWatch::default(),
            outside_allowed: false,
            new_project_window: None,
            modules_window: None,
            mend_window: None,
            gpu_samples: None,
            exports: export_progress::Exports::default(),
            bakes: bake_progress::Bakes::default(),
            language: "en".to_owned(),
            personalization: personalization::Personalization::default(),
            fonts_language: "en",
            close_confirmed: false,
            rebuild: rebuild_view::RebuildView::default(),
            restarting: None,
            builds: Vec::new(),
            inspected_file: None,
            inspected_nodes: None,
            tiles: tile_palette::Tiles::default(),
            terrain_brush: terrain_brush::Brush::default(),
            spline: spline_tool::SplineState::default(),
            parts: plugin_parts::PartsState::default(),
            sprite_clips: sprite_card::ClipEditing::default(),
            gamepads: gamepad::Gamepads::default(),
            project_settings: project_settings::Shown::default(),
            packs: packs_view::PackCache::default(),
            usages: usages_view::UsageCache::default(),
            show_node: None,
        }
    }
}

impl Editor {
    /// Samples a pixel the views draw with: the project's count, or the most the GPU has below it.
    pub(crate) fn view_samples(&mut self) -> u32 {
        let asked = project_settings::current(self).graphics.samples();
        self.gpu_samples.as_deref().map_or(asked, |supported| bayleaf_render::usable_samples(asked, supported))
    }

    /// Draws the editor for one frame. `gpu` is the window's wgpu state; without it the scene view
    /// shows a notice instead of the scene.
    pub fn ui(&mut self, ui: &mut egui::Ui, gpu: Option<&egui_wgpu::RenderState>) {
        if !self.theme_installed {
            theme::install(ui.ctx());
            self.theme_installed = true;
        }
        personalization::apply(ui.ctx(), self.personalization);
        if self.gpu_samples.is_none()
            && let Some(gpu) = gpu
        {
            self.gpu_samples = Some(bayleaf_render::supported_samples(&gpu.adapter, &gpu.device));
        }
        let t = theme::tokens(ui);
        // A new language may need another CJK face first.
        if i18n::language() != self.fonts_language {
            self.fonts_language = i18n::language();
            fonts::install_fonts(ui.ctx());
        }
        self.handle_shortcuts(ui.ctx());
        file_drop::begin(ui.ctx());
        self.poll_builds(ui.ctx());
        self.update_model_copies(ui.ctx());
        disk_prompt::poll(self, ui.ctx());
        self.run_play_frame(ui.ctx());
        self.note_recent_project();
        if self.session.is_playing() != self.was_playing {
            self.was_playing = self.session.is_playing();
            self.show_panel(if self.was_playing { Panel::Game } else { Panel::Scene });
        }
        self.show_script_stop();
        egui::Panel::top("menu_bar").frame(egui::Frame::new().fill(t.backdrop).inner_margin(egui::Margin::symmetric(8, 4))).show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                self.logo_mark(ui);
                self.menus(ui);
            });
        });
        egui::Panel::bottom("status_bar").frame(egui::Frame::new().fill(t.backdrop).inner_margin(egui::Margin::symmetric(10, 4))).show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.session.is_dirty() {
                    theme::tag(ui, tl("Modified"), t.surface_active, t.text);
                }
                if let Some(note) = &self.automation_note {
                    // A visible sign that an agent can change the scene.
                    theme::tag(ui, &crate::i18n::tf("Open to agents: {note}", &[("note", &note.to_string())]), t.accent, t.on_accent);
                }
                export_progress::status_indicator(self, ui);
                bake_progress::status_indicator(self, ui);
                rebuild_view::status_indicator(self, ui);
                let status = ui.label(egui::RichText::new(&self.status).color(t.text_muted));
                // How a bake went, a file read again, and what a switch did to the objects under
                // it are read out: they happen away from where the person works.
                if self.bakes.said.as_ref() == Some(&self.status) || self.disk.said.as_ref() == Some(&self.status) || self.said.as_ref() == Some(&self.status) {
                    ui.ctx().accesskit_node_builder(status.id, |node| node.set_live(egui::accesskit::Live::Polite));
                }
            });
        });
        self.follow_prefab_levels();
        self.graph_view.panel_rect = None;
        for view in self.graph_views.values_mut() {
            view.panel_rect = None;
        }
        self.sync_graph_tabs();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.backdrop)).show(ui, |ui| dock::show(self, ui, gpu));
        // The material pictures the panels asked for, drawn off screen for the next frame.
        let base = self.session.script_dir();
        self.thumbnails.update(ui.ctx(), gpu, &base, &mut self.scene_view.assets);
        // A press outside the graph panel (or while it is not shown) hands the keys back from the graph.
        // A graph whose tab just came to the front (clicked, or opened) becomes the one in use.
        let shown = std::mem::take(&mut self.graphs_drawn);
        if let Some(id) = shown.iter().rev().find(|id| !self.graphs_drawn_before.contains(id)) {
            self.graph_focus = Some(*id);
        }
        self.graphs_drawn_before = shown;
        // The graph pressed in becomes the one in use; drawing several graph tabs does not change it.
        let pressed = ui.input(|i| if i.pointer.any_pressed() { i.pointer.press_origin() } else { None });
        if let Some(pressed) = pressed {
            let in_use = self.session.graph().map(|g| g.id);
            let hit = in_use
                .filter(|_| self.graph_view.panel_rect.is_some_and(|r| r.contains(pressed)))
                .or_else(|| self.graph_views.iter().find(|(_, v)| v.panel_rect.is_some_and(|r| r.contains(pressed))).map(|(id, _)| *id));
            if hit.is_some() {
                self.graph_focus = hit;
            }
        }
        if let Some(focus) = self.graph_focus.filter(|id| self.session.graph_by_id(*id).is_some()) {
            graph_view::use_graph(self, focus);
        }
        if let Some(pressed) = pressed {
            self.graph_view.active = self.graph_view.panel_rect.is_some_and(|panel| panel.contains(pressed));
            // A press elsewhere (the Scene view, the hierarchy) takes the keyboard from a focused
            // node or pin, so Delete and the clipboard keys then act on what was pressed.
            if !self.graph_view.active && self.graph_view.focused {
                ui.ctx().memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
                self.graph_view.focused = false;
            }
        }
        file_drop::finish(self, ui.ctx());
        project::finish_drag(self, ui.ctx());
        self.apply_raise();
        self.update_title(ui.ctx());
        if let Some(text) = self.copy_out.take() {
            ui.ctx().copy_text(text);
        }
        self.show_form(ui.ctx());
        export_progress::poll(self, ui.ctx());
        bake_progress::poll(self, ui.ctx());
        export_window::show(self, ui.ctx());
        export_progress::toast(self, ui.ctx());
        new_project_window::show(self, ui.ctx());
        modules_window::show(self, ui.ctx());
        merge_window::show(self, ui.ctx());
        rebuild_view::show(self, ui.ctx());
        outside_offer::show(self, ui.ctx());
        disk_prompt::show(self, ui.ctx());
        self.guard_close(ui.ctx());
        // Before objects that left with a level are pruned from the selection, it waits for that level.
        self.follow_prefab_levels();
        if self.selected.is_some_and(|id| !self.session.scene().contains(id)) {
            self.selected = self.also_selected.pop();
        }
        let scene = self.session.scene();
        let primary = self.selected;
        self.also_selected.retain(|id| scene.contains(*id) && Some(*id) != primary);
        if self.selected.is_none() {
            self.also_selected.clear();
        }
    }

    /// Every selected object, the primary one first.
    pub(crate) fn selection(&self) -> Vec<StableId> {
        self.selected.into_iter().chain(self.also_selected.iter().copied()).collect()
    }

    pub(crate) fn is_selected(&self, id: StableId) -> bool {
        self.selected == Some(id) || self.also_selected.contains(&id)
    }

    /// Selects only `id` (or nothing).
    pub(crate) fn select_only(&mut self, id: Option<StableId>) {
        self.scene_selected = false;
        self.inspected_nodes = None;
        self.selected = id;
        self.also_selected.clear();
    }

    /// Selects the scene itself (its row at the top of the hierarchy): the Inspector shows its file
    /// and settings.
    pub(crate) fn select_scene(&mut self) {
        self.select_only(None);
        self.scene_selected = true;
        self.inspected_file = self.session.scene_path().map(|path| file_inspector::Inspected::new(path.to_path_buf()));
    }

    /// Adds `id` to the selection, keeping the primary object (it becomes primary only when nothing
    /// was selected); an object already selected leaves the selection as it is.
    pub(crate) fn add_to_selection(&mut self, id: StableId) {
        if self.is_selected(id) {
            return;
        }
        self.scene_selected = false;
        self.inspected_nodes = None;
        if self.selected.is_some() {
            self.also_selected.push(id);
        } else {
            self.selected = Some(id);
        }
    }

    /// Adds `id` to the selection as the primary object, or takes it out if it is already in.
    pub(crate) fn toggle_selected(&mut self, id: StableId) {
        self.inspected_nodes = None;
        if self.is_selected(id) {
            if self.selected == Some(id) {
                self.selected = self.also_selected.pop();
            } else {
                self.also_selected.retain(|o| *o != id);
            }
        } else {
            if let Some(previous) = self.selected {
                self.also_selected.push(previous);
            }
            self.selected = Some(id);
        }
    }

    /// The primary selection, unless the Scene view hides it (Hidden in Scene View): what the
    /// view's handles and tools act on. The Hierarchy and the Inspector still have it.
    pub(crate) fn selected_in_scene_view(&self) -> Option<StableId> {
        self.selected.filter(|id| !self.session.is_hidden_in_scene_view(*id))
    }

    /// The selected objects that are not inside another selected object, the primary one first.
    pub(crate) fn selection_roots(&self) -> Vec<StableId> {
        let all = self.selection();
        let scene = self.session.scene();
        all.iter().copied().filter(|id| !all.iter().any(|other| other != id && scene.is_inside(*id, *other))).collect()
    }

    /// Runs `command` with `{"id"}` for every selected object, as one undo step.
    pub(crate) fn for_each_selected(&mut self, command: &str) -> Vec<Value> {
        let key = format!("selection {command} {}", self.gesture);
        let results: Vec<Value> = self.selection_roots().into_iter().filter_map(|id| self.dispatch(command, &json!({ "id": id }), Some(&key))).collect();
        self.gesture += 1;
        results
    }

    /// Shows (or hides, with `None`) the agent-control badge in the status bar.
    pub fn set_automation_note(&mut self, note: Option<String>) {
        self.automation_note = note;
    }

    /// The command list, as automation's `engine.commands` returns it.
    pub fn automation_commands(&self) -> serde_json::Value {
        serde_json::to_value(self.registry.list(&self.session)).unwrap_or(serde_json::Value::Null)
    }

    /// Runs a command for an agent, with file access confined to its folders. The status bar shows
    /// what the agent did, so the person at the editor can follow along.
    pub fn execute_automation(
        &mut self,
        command: &str,
        params: &serde_json::Value,
        confinement: &bayleaf_engine::confine::Confinement,
    ) -> Result<serde_json::Value, String> {
        self.session.set_confinement(Some(confinement.clone()));
        let result = self.registry.execute(&mut self.session, command, params).map_err(|e| crate::i18n::failure(&e));
        self.session.set_confinement(None);
        let label = self.registry.get(command).map_or(command, |c| c.label).trim_end_matches(['…', '.']);
        self.status = match &result {
            Ok(_) => crate::i18n::tf("Agent: {command}: done", &[("command", label)]),
            Err(e) => crate::i18n::tf("Agent: {command}: {error}", &[("command", label), ("error", &e.to_string())]),
        };
        result
    }

    /// Opens a scene file, asking first if the open scene has unsaved changes.
    pub fn open_scene(&mut self, path: &std::path::Path) {
        if self.session.is_dirty() && !confirm_discard() {
            return;
        }
        // A project file opens the project's main scene.
        let command = if path.extension().is_some_and(|e| e == bayleaf_engine::project_cmds::PROJECT_EXTENSION) { "project.open" } else { "scene.open" };
        // A scene a merge left conflicts in is mended first.
        if command == "scene.open" && merge_window::conflicted(path) {
            merge_window::open(self, path);
            return;
        }
        self.dispatch(command, &json!({ "path": path }), None);
    }

    /// Opens a material graph or visual script in a tab of its own, or brings its tab forward
    /// when it is open already.
    pub fn open_graph(&mut self, path: &std::path::Path) {
        // A material variant has no graph of its own: its base and values show in the Inspector.
        if path.extension().is_some_and(|e| e == "bmaterial") && bayleaf_engine::material_props::read_variant_file(path).is_some() {
            self.inspect_file(path.to_path_buf());
            return;
        }
        self.dispatch("graph.open", &json!({ "path": path }), None);
    }

    /// One tab per open graph: a graph opened by a command (an agent, a script) gets its tab, a
    /// closed one loses it, and the start tab goes once a graph has a tab.
    fn sync_graph_tabs(&mut self) {
        if self.dock.iter_all_tabs().next().is_none() {
            return;
        }
        let open: Vec<u64> = self.session.graphs().iter().map(|g| g.id).collect();
        self.dock.retain_tabs(|tab| !matches!(tab, Panel::Graph(id) if *id != 0 && !open.contains(id)));
        for id in &open {
            if !dock::is_open(&self.dock, Panel::Graph(*id)) {
                dock::set_open(&mut self.dock, Panel::Graph(*id), true);
            }
        }
        if !open.is_empty() {
            self.dock.retain_tabs(|tab| *tab != Panel::Graph(0));
        }
    }

    /// Opens a panel if it is hidden and brings its tab to the front, once the panels are drawn
    /// (while they draw, the dock is out of the editor).
    /// Shows a file in the Inspector in place of the selected objects, bringing the Inspector up.
    pub(crate) fn inspect_file(&mut self, path: std::path::PathBuf) {
        self.select_only(None);
        self.inspected_file = Some(file_inspector::Inspected::new(path));
        self.show_panel(Panel::Inspector);
    }

    pub(crate) fn show_panel(&mut self, panel: Panel) {
        self.raise_panel = Some(panel);
        self.apply_raise();
    }

    fn apply_raise(&mut self) {
        if self.dock.iter_all_tabs().next().is_none() {
            return;
        }
        // Tabs come and go first, so the one raised stays in front.
        self.sync_graph_tabs();
        if let Some(panel) = self.raise_panel.take() {
            dock::set_open(&mut self.dock, panel, true);
            if let Some(path) = self.dock.find_tab(&panel) {
                let _ = self.dock.set_active_tab(path);
            }
        }
    }

    /// In play mode: passes the held keys to the scripts and advances the simulation by one frame.
    fn run_play_frame(&mut self, ctx: &egui::Context) {
        // Keys typed into a text field are not game input; Esc frees a pointer the game locked.
        let mut keys = if self.session.is_playing() && !ctx.text_edit_focused() { ctx.input(held_keys) } else { Default::default() };
        self.game_view.pointer_lock.begin_frame(ctx, &mut self.session, &mut keys);
        if !self.session.is_playing() {
            self.gamepads.stop_vibrating();
            // Outside play mode only the animation previews move.
            if self.session.animation_previewing() {
                self.session.animate(ctx.input(|i| i.stable_dt).min(0.1));
                ctx.request_repaint();
            }
            return;
        }
        self.session.set_keys(keys);
        #[cfg(test)]
        let pad = self.pad_for_tests.or_else(|| self.gamepads.read());
        #[cfg(not(test))]
        let pad = self.gamepads.read();
        self.game_interfaces.set_pad(pad.as_ref());
        self.session.set_pad(pad);
        self.session.set_pad_vibrates(self.gamepads.can_vibrate());
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.session.tick(dt);
        // A vibration the game asked for, where the gamepad can.
        if let Some(asked) = self.session.take_vibration() {
            self.gamepads.vibrate(asked.strong, asked.weak, asked.seconds);
        }
        // The Game view sets the pointer again while it is shown; hidden, the game sees none.
        self.session.set_pointer(None, 0);
        if !self.session.is_paused() {
            ctx.request_repaint();
        }
    }

    /// Most projects File > Open Recent lists.
    const MAX_RECENT: usize = 10;

    /// Puts a project that just opened first in the recent list.
    fn note_recent_project(&mut self) {
        let current = self.session.project_dir().map(std::path::Path::to_path_buf);
        if current == self.last_project {
            return;
        }
        self.last_project = current.clone();
        if let Some(dir) = current {
            self.recent_projects.retain(|p| *p != dir);
            self.recent_projects.insert(0, dir);
            self.recent_projects.truncate(Self::MAX_RECENT);
        }
    }

    /// File > Open Recent: the projects opened lately. One whose folder is gone shows, greyed out.
    fn recent_menu(&mut self, ui: &mut egui::Ui, open: &mut Option<std::path::PathBuf>) {
        ui.menu_button(tl("Open Recent"), |ui| {
            if self.recent_projects.is_empty() {
                ui.add_enabled(false, egui::Button::new(tl("No recent projects")));
                return;
            }
            for dir in &self.recent_projects {
                let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
                let here = self.session.project_dir() == Some(dir.as_path());
                let button = ui.add_enabled(dir.is_dir() && !here, egui::Button::new(name)).on_hover_text(dir.display().to_string());
                let button = if here {
                    button.on_disabled_hover_text(tl("Open now"))
                } else {
                    button.on_disabled_hover_text(crate::i18n::tf("Not found: {folder}", &[("folder", &dir.display().to_string())]))
                };
                if button.clicked() {
                    *open = Some(dir.clone());
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(tl("Clear Recent")).clicked() {
                self.recent_projects.retain(|p| Some(p.as_path()) == self.session.project_dir());
                ui.close();
            }
        });
    }

    /// The recent projects as text, for saving between runs.
    pub fn recent_projects_text(&self) -> String {
        serde_json::to_string(&self.recent_projects).unwrap_or_default()
    }

    /// Restores the recent projects saved by [`Self::recent_projects_text`]; broken text is ignored.
    pub fn restore_recent_projects(&mut self, text: &str) {
        if let Ok(list) = serde_json::from_str::<Vec<std::path::PathBuf>>(text) {
            self.recent_projects = list.into_iter().take(Self::MAX_RECENT).collect();
        }
    }

    /// The panel layout as text, for saving between runs.
    pub fn saved_layout(&self) -> Option<String> {
        let readout = frame_readout::Remembered { shown: self.session.profiler().is_watching(), rows: self.game_view.readout.rows };
        let view = &self.scene_view;
        let scene_view = view_palette::Remembered { shown: view.palette_shown, mode: view.mode, overlays: view.overlays };
        let views = dock::Views { readout, scene_view, game_view: self.game_view.sizes.kept.clone() };
        dock::to_text(&self.dock, views)
    }

    /// Plays sounds out loud in play mode (the app does; tests stay silent).
    pub fn hear_sounds(&mut self) {
        self.session.set_sound(true);
    }

    /// Restores a layout saved by [`Self::saved_layout`]. Returns false and keeps the current
    /// layout when the data is from another version or broken.
    pub fn restore_layout(&mut self, text: &str) -> bool {
        match dock::from_text(text) {
            Some((dock, dock::Views { readout, scene_view, game_view })) => {
                self.dock = dock;
                self.game_view.sizes.restore(game_view);
                self.scene_view.palette_shown = scene_view.shown;
                self.scene_view.mode = scene_view.mode;
                self.scene_view.overlays = scene_view.overlays;
                self.game_view.readout.rows = readout.rows;
                if readout.shown {
                    self.dispatch("profile.readout", &json!({ "show": true }), None);
                }
                true
            }
            None => false,
        }
    }

    /// The logo at the start of the menu bar, in the theme's brand colour.
    fn logo_mark(&mut self, ui: &mut egui::Ui) {
        let dark = ui.visuals().dark_mode;
        if self.logo.as_ref().is_none_or(|(_, made_dark)| *made_dark != dark)
            && let Some(image) = brand::logo(64, theme::tokens(ui).brand)
        {
            let color = egui::ColorImage::from_rgba_unmultiplied([image.size as usize, image.size as usize], &image.rgba);
            self.logo = Some((ui.ctx().load_texture("bayleaf logo", color, egui::TextureOptions::LINEAR), dark));
        }
        if let Some((texture, _)) = &self.logo {
            ui.add(egui::Image::new(egui::load::SizedTexture::new(texture.id(), egui::vec2(18.0, 18.0))).alt_text("Bayleaf Engine"));
            ui.add_space(4.0);
        }
    }

    /// The interface language setting: [`i18n::AUTOMATIC`] or a language code.
    pub fn language_setting(&self) -> &str {
        &self.language
    }

    /// Shows the interface in a language: [`i18n::AUTOMATIC`] for the system's, or a code from
    /// Window > Language. An unknown code shows English.
    pub fn set_language(&mut self, setting: &str) {
        self.language = setting.to_owned();
        i18n::set_language(setting);
    }

    /// How the editor looks to the person using it, as kept with the editor's settings.
    pub fn personalization_text(&self) -> String {
        self.personalization.to_text()
    }

    /// The personalization kept with the editor's settings; text that does not read keeps the defaults.
    pub fn restore_personalization(&mut self, text: &str) {
        if let Some(personalization) = personalization::Personalization::from_text(text) {
            self.personalization = personalization;
        }
    }

    fn window_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(tl("Window"), |ui| {
            for panel in Panel::ALL {
                let mut open = dock::is_open(&self.dock, panel);
                let response = ui.add_enabled(panel != Panel::Scene, egui::Checkbox::new(&mut open, panel.title()));
                if response.changed() {
                    dock::set_open(&mut self.dock, panel, open);
                }
                // The project's modules have a window of their own, beside its settings.
                if panel == Panel::ProjectSettings && ui.button(tl("Modules…")).clicked() {
                    self.open_modules_window();
                    ui.close();
                }
            }
            // The panels of the project's plugins, by the titles they give them.
            let plugin_panels = plugin_parts::panels(self);
            if !plugin_panels.is_empty() {
                ui.separator();
                for (key, title) in plugin_panels {
                    let panel = Panel::Plugin(key);
                    let mut open = dock::is_open(&self.dock, panel);
                    if ui.checkbox(&mut open, title).changed() {
                        dock::set_open(&mut self.dock, panel, open);
                    }
                }
            }
            ui.separator();
            for layout in Layout::ALL {
                if ui.button(layout.label()).clicked() {
                    self.dock = layout.build();
                    self.status = crate::i18n::tf("{layout}: applied", &[("layout", layout.label())]);
                    ui.close();
                }
            }
            ui.separator();
            ui.menu_button(tl("Language"), |ui| {
                let automatic = crate::i18n::tf("Automatic ({language})", &[("language", crate::i18n::system_language_name())]);
                if ui.radio(self.language == crate::i18n::AUTOMATIC, automatic).clicked() {
                    self.set_language(crate::i18n::AUTOMATIC);
                    ui.close();
                }
                // Each language by its own name, untranslated.
                for (code, name) in crate::i18n::languages() {
                    if ui.radio(self.language == code, name).clicked() {
                        self.set_language(code);
                        ui.close();
                    }
                }
            });
        });
    }

    /// Opens the Modules window, or keeps the one open.
    pub(crate) fn open_modules_window(&mut self) {
        if self.modules_window.is_none() {
            self.modules_window = Some(modules_window::ModulesWindow::new());
        }
    }

    fn menus(&mut self, ui: &mut egui::Ui) {
        let entries: Vec<CommandInfo> = self.registry.list(&self.session).into_iter().filter(|c| !c.menu.is_empty()).collect();
        let mut top_menus: Vec<&str> = MENU_ORDER.to_vec();
        for top in entries.iter().filter_map(|c| c.menu.split('/').next()) {
            if !top_menus.contains(&top) {
                top_menus.push(top);
            }
        }
        let mut clicked = None;
        let mut clipboard_action = None;
        let mut open_recent = None;
        let mut open_guide = false;
        let mut as_exported = self.session.packs_as_exported();
        for top in top_menus {
            let items: Vec<&CommandInfo> = entries.iter().filter(|c| c.menu.split('/').next() == Some(top)).collect();
            if top == "Help" {
                self.window_menu(ui);
            }
            if items.is_empty() {
                continue;
            }
            ui.menu_button(crate::i18n::tc("menu", top), |ui| {
                if top == "Help" {
                    if ui.add(egui::Button::new(tl("Editor Guide")).shortcut_text("F1")).clicked() {
                        open_guide = true;
                        ui.close();
                    }
                    ui.separator();
                }
                for entry in items {
                    let label = entry.menu.rsplit('/').next().unwrap_or(entry.label);
                    let label = crate::i18n::tid(entry.id, label);
                    let enabled = entry.enabled && (entry.prompt != Prompt::SelectedObject || self.selected.is_some());
                    let button = egui::Button::new(label).shortcut_text(entry.shortcut);
                    let response = ui.add_enabled(enabled, button);
                    let response = match &entry.disabled_message {
                        Some(reason) => response.on_disabled_hover_text(crate::i18n::said(reason)),
                        None => response,
                    };
                    if response.clicked() {
                        clicked = Some(entry.id);
                        ui.close();
                    }
                }
                if top == "File" {
                    ui.separator();
                    self.recent_menu(ui, &mut open_recent);
                }
                if top == "Play" {
                    ui.separator();
                    ui.checkbox(&mut as_exported, tl("Play with Packs as Exported")).on_hover_text(tl(
                        "From the next Play, the game reads only the files of the packs loaded, as the exported game does; a file asked for from a pack not loaded is an error in the console.",
                    ));
                }
                if top == "Edit" {
                    // Clipboard entries belong to the editor: they use the system clipboard.
                    ui.separator();
                    let has_selection = self.selected.is_some();
                    if ui.add_enabled(has_selection, egui::Button::new(tl("Cut")).shortcut_text("Ctrl+X")).clicked() {
                        clipboard_action = Some("cut");
                        ui.close();
                    }
                    if ui.add_enabled(has_selection, egui::Button::new(tl("Copy")).shortcut_text("Ctrl+C")).clicked() {
                        clipboard_action = Some("copy");
                        ui.close();
                    }
                    let paste = ui.add_enabled(self.clipboard.is_some(), egui::Button::new(tl("Paste")).shortcut_text("Ctrl+V"));
                    if paste.on_disabled_hover_text(tl("Copy an object first")).clicked() {
                        clipboard_action = Some("paste");
                        ui.close();
                    }
                }
            });
        }
        if let Some(id) = clicked {
            self.run_with_prompt(id);
        }
        if as_exported != self.session.packs_as_exported() {
            self.dispatch("play.packsAsExported", &json!({ "on": as_exported }), None);
        }
        if open_guide {
            self.show_panel(Panel::Guide);
        }
        if let Some(path) = open_recent
            && !(self.session.is_dirty() && !confirm_discard())
        {
            self.dispatch("project.open", &json!({ "path": path }), None);
        }
        match clipboard_action {
            Some("cut") => self.copy_selection(true),
            Some("copy") => self.copy_selection(false),
            Some("paste") => self.paste(None),
            _ => {}
        }
    }

    /// Lets `project.plugins.restart` end this editor and start another build of it: the editor
    /// program calls it, and starts [`Self::restart_pending`] once the window has closed.
    pub fn allow_restart(&mut self) {
        bayleaf_engine::plugins::rebuild::allow_restart(&mut self.session);
    }

    /// The editor build to start now that this editor closed for it, if it did.
    pub fn restart_pending(&self) -> Option<&bayleaf_engine::plugins::rebuild::Restart> {
        self.restarting.as_ref().filter(|_| self.close_confirmed)
    }

    /// Starts closing the editor for a restart `project.plugins.restart` asked for, asking about
    /// unsaved changes first.
    pub(crate) fn take_restart(&mut self, ctx: &egui::Context) {
        let Some(restart) = bayleaf_engine::plugins::rebuild::take_restart(&mut self.session) else { return };
        self.restarting = Some(restart);
        if self.has_unsaved_changes() {
            self.close_asked = true;
        } else {
            self.close_now(ctx);
        }
    }

    /// True when the scene or the open graph has changes that are not saved.
    pub fn has_unsaved_changes(&self) -> bool {
        self.session.is_dirty() || self.session.graphs().iter().any(|g| g.dirty)
    }

    /// Copies the selected objects and their children to the clipboard; `cut` then deletes them.
    pub(crate) fn copy_selection(&mut self, cut: bool) {
        let roots = self.selection_roots();
        if roots.is_empty() {
            self.status = "Copy: select an object first.".to_owned();
            return;
        }
        let Some(data) = self.dispatch("scene.object.copy", &json!({ "ids": roots }), None) else { return };
        let text = serde_json::to_string_pretty(&data).unwrap_or_default();
        self.clipboard = Some(text.clone());
        self.copy_out = Some(text);
        let count = roots.len() as u64;
        if cut {
            self.for_each_selected("scene.object.delete");
            self.status = crate::i18n::tn(count, "Cut: the object is on the clipboard", "Cut: {n} objects are on the clipboard");
        } else {
            self.status = crate::i18n::tn(count, "Copy: the object is on the clipboard", "Copy: {n} objects are on the clipboard");
        }
    }

    /// Pastes copied objects after the selected object (or at the end), and selects the first.
    /// `text` is the system clipboard; `None` uses the objects this editor copied last.
    pub(crate) fn paste(&mut self, text: Option<String>) {
        let Some(text) = text.or_else(|| self.clipboard.clone()) else {
            self.status = "Paste: copy an object first.".to_owned();
            return;
        };
        let Ok(objects) = serde_json::from_str::<Value>(&text) else {
            self.status = "Paste: the clipboard holds no objects.".to_owned();
            return;
        };
        if objects.get("format").and_then(Value::as_str) != Some(bayleaf_engine::CLIPBOARD_FORMAT) {
            self.status = "Paste: the clipboard holds no objects.".to_owned();
            return;
        }
        let scene = self.session.scene();
        let (parent, index) = match self.selected {
            Some(id) => {
                let parent = scene.parent(id);
                (parent, scene.children(parent).iter().position(|c| *c == id).map(|i| i + 1))
            }
            None => (None, None),
        };
        if let Some(result) = self.dispatch("scene.object.paste", &json!({ "objects": objects, "parent": parent, "index": index }), None) {
            // Everything pasted is selected, the first one as the primary object.
            let ids: Vec<StableId> =
                result["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().and_then(|s| StableId::parse_hex(s).ok())).collect();
            self.select_only(ids.first().copied());
            self.also_selected = ids.into_iter().skip(1).collect();
        }
    }

    /// Builds a Rust script's crate in the background; the console reports how it went.
    pub(crate) fn build_script(&mut self, dir: &std::path::Path) {
        let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
        let (sender, receiver) = std::sync::mpsc::channel();
        let (dir, target) = (dir.to_path_buf(), bayleaf_engine::code_scripts::target_dir_for(&self.session));
        let spawned = std::thread::Builder::new().name("bayleaf script build".into()).spawn(move || {
            let _ = sender.send(bayleaf_engine::code_scripts::build_script(&dir, &target));
        });
        match spawned {
            Ok(_) => {
                self.status = crate::i18n::tf("Building {name}…", &[("name", &name.to_string())]);
                self.builds.push((name, receiver));
            }
            Err(error) => self.status = crate::i18n::tf("Build Script: {error}", &[("error", &error.to_string())]),
        }
    }

    /// Once a second, outside play mode: the objects placed from a model file that changed since
    /// (exported again) read it again, keeping what was changed here.
    fn update_model_copies(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if self.session.is_playing() || now < self.model_copies.next {
            return;
        }
        self.model_copies.next = now + 1.0;
        let scene = self.session.scene();
        let mut sources: Vec<String> = scene
            .world_matrices()
            .into_iter()
            .filter_map(|(id, _)| scene.get::<bayleaf_engine::scene::components::Prefab>(id).map(|l| l.source.clone()))
            .filter(|s| {
                std::path::Path::new(s).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("glb") || e.eq_ignore_ascii_case("gltf"))
            })
            .collect();
        sources.sort();
        sources.dedup();
        let base = self.session.script_dir();
        let mut changed = Vec::new();
        for source in sources {
            let path = base.join(&source);
            let stamp = (bayleaf_core::files::modified(&path), bayleaf_core::files::modified(bayleaf_render::assets::import::settings_path(&path)));
            match self.model_copies.seen.insert(source.clone(), stamp) {
                Some(before) if before != stamp && stamp.0.is_some() => changed.push(source),
                _ => {}
            }
        }
        if !changed.is_empty() {
            self.dispatch("scene.prefab.update", &json!({ "sources": changed }), None);
        }
    }

    /// Reports finished script builds in the console and the status bar.
    fn poll_builds(&mut self, ctx: &egui::Context) {
        let mut finished = Vec::new();
        self.builds.retain(|(name, receiver)| match receiver.try_recv() {
            Ok(result) => {
                finished.push((name.clone(), result));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                finished.push((name.clone(), Err("the build stopped without a result".to_owned())));
                false
            }
        });
        for (name, result) in finished {
            match result {
                Ok(built) => {
                    let module = built.module.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.status =
                        crate::i18n::tf("Built {name}: {module} is ready to add to objects", &[("name", &name.to_string()), ("module", &module.to_string())]);
                    self.session.log_line(bayleaf_engine::Level::Info, format!("Built {name} into {module}."));
                }
                Err(error) => {
                    self.status = crate::i18n::tf("{name} did not build; the console says why", &[("name", &name.to_string())]);
                    self.session.log_line(bayleaf_engine::Level::Error, format!("{name}: {error}"));
                }
            }
            self.project.rescan_soon();
        }
        if !self.builds.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Asks where to save `id` and its children as a prefab, then links `id` to the new file.
    pub(crate) fn save_as_prefab(&mut self, id: StableId) {
        let extension = bayleaf_engine::prefab_cmds::PREFAB_EXTENSION;
        let base = self.session.script_dir();
        let folder = base.join("prefabs");
        let name = self.session.scene().name(id).unwrap_or("Prefab").to_owned();
        let dialog = crate::dialog::FileDialog::new()
            .add_filter("Bayleaf prefab", &[extension])
            .set_directory(if folder.is_dir() { &folder } else { &base })
            .set_file_name(format!("{name}.{extension}"));
        if let Some(path) = dialog.save_file() {
            self.dispatch("scene.prefab.create", &json!({ "id": id, "path": path.with_extension(extension) }), None);
        }
    }

    /// Places a linked copy of a prefab file after the selected object (or at the end) and selects it.
    /// Opens an interface layout in the Interface panel, with its root picked.
    pub(crate) fn open_interface(&mut self, path: &std::path::Path) {
        self.interface_view = interface_view::InterfaceView::open(path);
        self.show_panel(Panel::Interface);
    }

    /// Opens a game text table in the Game Text panel, opening the panel when it is closed.
    pub(crate) fn open_game_text(&mut self, path: &std::path::Path) {
        self.game_text_view = game_text_view::GameTextView::open(path, self.session.project_dir());
        self.show_panel(Panel::GameText);
    }

    pub(crate) fn place_prefab(&mut self, path: &std::path::Path) {
        let scene = self.session.scene();
        let (parent, index) = match self.selected {
            Some(id) => {
                let parent = scene.parent(id);
                (parent, scene.children(parent).iter().position(|c| *c == id).map(|i| i + 1))
            }
            None => (None, None),
        };
        if let Some(result) = self.dispatch("scene.prefab.place", &json!({ "path": path, "parent": parent, "index": index }), None) {
            self.select_only(result["id"].as_str().and_then(|s| StableId::parse_hex(s).ok()));
        }
    }

    /// Shows the form a [`Prompt::Fields`] command asks with, and runs the command when sent.
    fn show_form(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.form.take() else { return };
        let t = theme::tokens_for(ctx);
        let mut send = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique(("command form", form.id))).show(ctx, |ui| {
            ui.set_max_width(420.0);
            let title = crate::i18n::tid(form.id, form.label).trim_end_matches('…');
            ui.heading(title);
            ui.add_space(theme::GAP);
            egui::Grid::new("form fields").num_columns(2).spacing([theme::GAP * 2.0, theme::GAP]).show(ui, |ui| {
                for (index, (field, value)) in form.fields.iter().zip(form.values.iter_mut()).enumerate() {
                    let label = ui.label(tl(field.label));
                    let edit = ui.add(egui::TextEdit::singleline(value).desired_width(220.0)).labelled_by(label.id);
                    if index == 0 && std::mem::take(&mut form.focus) {
                        edit.request_focus();
                    }
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        send = true;
                    }
                    ui.end_row();
                }
            });
            if let Some(problem) = &form.problem {
                ui.add_space(theme::GAP);
                ui.label(egui::RichText::new(crate::i18n::tf("Not done: {problem}", &[("problem", problem)])).color(t.error));
            }
            ui.add_space(theme::GAP * 2.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new(title).color(t.on_accent)).fill(t.accent)).clicked() {
                    send = true;
                }
                if ui.button(tl("Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel || modal.should_close() {
            return;
        }
        if send {
            let mut params = serde_json::Map::new();
            for (field, value) in form.fields.iter().zip(&form.values) {
                let value = if field.number {
                    match value.trim().parse::<f64>() {
                        Ok(number) => json!(number),
                        Err(_) => {
                            form.problem = Some(crate::i18n::tf("{field} must be a number", &[("field", tl(field.label))]));
                            self.form = Some(form);
                            return;
                        }
                    }
                } else {
                    json!(value.trim())
                };
                params.insert(field.name.to_owned(), value);
            }
            if self.dispatch(form.id, &Value::Object(params), None).is_some() {
                return;
            }
            form.problem = Some(self.status.clone());
        }
        self.form = Some(form);
    }

    /// Stops the window from closing while there are unsaved changes, and asks what to do.
    fn guard_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.close_confirmed && self.has_unsaved_changes() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_asked = true;
        }
        if !self.close_asked {
            return;
        }
        let t = theme::tokens_for(ctx);
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("unsaved changes")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            let restarting = self.restarting.is_some();
            ui.heading(if restarting { tl("Save changes before restarting?") } else { tl("Save changes before closing?") });
            ui.add_space(theme::GAP);
            if self.session.is_dirty() {
                let name =
                    self.session.scene_path().and_then(|p| p.file_name()).map_or_else(|| "Untitled scene".to_owned(), |n| n.to_string_lossy().into_owned());
                ui.label(egui::RichText::new(crate::i18n::tf("Scene: {name}", &[("name", &name.to_string())])).color(t.text));
            }
            for graph in self.session.graphs().into_iter().filter(|g| g.dirty) {
                let name = graph.path.as_ref().and_then(|p| p.file_name()).map_or_else(|| "Untitled graph".to_owned(), |n| n.to_string_lossy().into_owned());
                ui.label(egui::RichText::new(crate::i18n::tf("Graph: {name}", &[("name", &name.to_string())])).color(t.text));
            }
            ui.add_space(theme::GAP * 2.0);
            ui.horizontal(|ui| {
                let (save_label, discard_label) =
                    if restarting { (tl("Save and Restart"), tl("Restart Without Saving")) } else { (tl("Save and Close"), tl("Close Without Saving")) };
                let save = ui.add(egui::Button::new(egui::RichText::new(save_label).color(t.on_accent)).fill(t.accent));
                if save.clicked() {
                    choice = Some(true);
                }
                if ui.button(discard_label).clicked() {
                    choice = Some(false);
                }
                if ui.button(tl("Cancel")).clicked() {
                    self.close_asked = false;
                }
            });
        });
        if modal.should_close() {
            self.close_asked = false;
        }
        match choice {
            Some(true) if self.save_everything() => self.close_now(ctx),
            Some(true) => self.close_asked = false,
            Some(false) => self.close_now(ctx),
            None => {}
        }
        if !self.close_asked && !self.close_confirmed && self.restarting.take().is_some() {
            self.status = tl("Restart cancelled").to_owned();
        }
    }

    fn close_now(&mut self, ctx: &egui::Context) {
        self.close_asked = false;
        self.close_confirmed = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Saves the scene and the open graph, asking for a file where one has none. False when a
    /// save failed or was cancelled; the status bar says which.
    fn save_everything(&mut self) -> bool {
        if self.session.is_playing() {
            self.dispatch("play.stop", &Value::Null, None);
        }
        if self.session.is_dirty() {
            let saved = if self.session.scene_path().is_some() {
                self.dispatch("scene.save", &Value::Null, None)
            } else {
                match crate::dialog::FileDialog::new().add_filter("Bayleaf scene", &[EXTENSION]).set_file_name(format!("scene.{EXTENSION}")).save_file() {
                    Some(path) => self.dispatch("scene.saveAs", &json!({ "path": path }), None),
                    None => None,
                }
            };
            if saved.is_none() {
                return false;
            }
        }
        // Every open graph with changes, each made the one in use to save it.
        let dirty: Vec<u64> = self.session.graphs().iter().filter(|g| g.dirty).map(|g| g.id).collect();
        for id in dirty {
            graph_view::use_graph(self, id);
            let Some(graph) = self.session.graph().cloned() else { continue };
            let saved = match (&graph.path, graph.catalog()) {
                (Some(_), _) => self.dispatch("graph.save", &Value::Null, None),
                (None, Some(catalog)) => match crate::dialog::FileDialog::new().add_filter(catalog.label, &[catalog.extension]).save_file() {
                    Some(path) => self.dispatch("graph.save", &json!({ "path": path.with_extension(catalog.extension) }), None),
                    None => None,
                },
                (None, None) => None,
            };
            if saved.is_none() {
                return false;
            }
        }
        true
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Ctrl+S saves the graph while it is in use, also while typing in its panel; otherwise the scene.
        let graph_in_use = self.session.graph().is_some() && (self.graph_view.focused || self.graph_view.active);
        // With a prefab open on its own, Ctrl+S saves the prefab (unless the graph is in use).
        // While the Keyframes panel has the keyboard, Ctrl+S saves its keyframe animation.
        let keyframe_keys = self.keyframes_view.focused && self.session.timeline().is_some();
        if !graph_in_use
            && !keyframe_keys
            && !self.session.open_prefabs().is_empty()
            && ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S)))
        {
            self.dispatch("prefab.save", &Value::Null, None);
        }
        if graph_in_use && ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S))) {
            graph_view::save_open(self);
        }
        if keyframe_keys && ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S))) {
            timeline_view::save(self);
        }
        // Only typing blocks shortcuts; a focused button or the scene view does not.
        if ctx.text_edit_focused() {
            return;
        }
        // While a graph node or pin has focus, plain keys such as Delete and the arrows belong to the graph.
        let graph_keys = self.graph_view.focused || (self.graph_view.active && self.session.graph().is_some());
        // Likewise a file in the Project panel: Delete moves the file, not the selected object.
        let panel_keys = graph_keys || self.project.focused || keyframe_keys;
        // F1 opens the Editor Guide.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            self.show_panel(Panel::Guide);
        }
        // F2 renames the selected object in place, in the hierarchy.
        if let Some(id) = self.selected
            && !panel_keys
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F2))
        {
            self.renaming = Some(hierarchy::Rename { id, text: String::new(), focused: false });
        }
        // Ctrl+C, Ctrl+X and Ctrl+V arrive as clipboard events, not as keys.
        let (copy, cut, paste) = ctx.input(|i| {
            let mut found = (false, false, None);
            for event in &i.events {
                match event {
                    egui::Event::Copy => found.0 = true,
                    egui::Event::Cut => found.1 = true,
                    egui::Event::Paste(text) => found.2 = Some(text.clone()),
                    _ => {}
                }
            }
            found
        });
        // While a graph node has focus, the clipboard keys and Ctrl+D act on the graph's nodes.
        if graph_keys {
            let duplicate = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D));
            graph_view::clipboard_keys(self, copy, cut, paste, duplicate);
        } else if keyframe_keys {
            // While a key or track has focus, the clipboard keys copy and paste keys.
            timeline_view::clipboard_keys(self, copy, paste);
        } else {
            if copy || cut {
                self.copy_selection(cut);
            }
            if let Some(text) = paste {
                self.paste(Some(text));
            }
        }
        // Only enabled commands: Play and Stop share Ctrl+P, and only one of them is enabled at a time.
        let shortcuts: Vec<(&'static str, egui::KeyboardShortcut)> = self
            .registry
            .list(&self.session)
            .into_iter()
            .filter(|c| c.enabled)
            .filter_map(|c| parse_shortcut(c.shortcut).map(|s| (c.id, s)))
            // Function keys stay the editor's (Continue on F5 while a graph node has the keyboard).
            .filter(|(_, s)| !(panel_keys && s.modifiers.is_none() && !function_key(s.logical_key)))
            // A file in the Project panel takes Alt+Left and Alt+Right to go back and forth
            // through its folders, not to move the selected object; a key in the Keyframes panel
            // takes them to move in time.
            .filter(|(_, s)| {
                !((self.project.focused || keyframe_keys)
                    && s.modifiers == egui::Modifiers::ALT
                    && matches!(s.logical_key, egui::Key::ArrowLeft | egui::Key::ArrowRight))
            })
            // A file in the Project panel takes Ctrl+A to select every file shown and Ctrl+D to
            // copy the selected files, not to select or copy objects.
            .filter(|(_, s)| !(self.project.focused && s.modifiers == egui::Modifiers::COMMAND && matches!(s.logical_key, egui::Key::A | egui::Key::D)))
            .collect();
        for (id, shortcut) in shortcuts {
            if ctx.input_mut(|i| i.consume_shortcut(&shortcut)) {
                self.run_with_prompt(id);
            }
        }
    }

    /// Runs a command, first asking the user for what its [`Prompt`] needs.
    fn run_with_prompt(&mut self, id: &str) {
        let Some(info) = self.registry.list(&self.session).into_iter().find(|c| c.id == id) else {
            return;
        };
        if matches!(id, "scene.new" | "scene.open" | "project.new" | "project.open") && self.session.is_dirty() && !confirm_discard() {
            return;
        }
        let params = match info.prompt {
            Prompt::None => Value::Null,
            Prompt::OpenScene => match crate::dialog::FileDialog::new().add_filter("Bayleaf scene", &[EXTENSION]).pick_file() {
                Some(path) => json!({ "path": path }),
                None => return,
            },
            Prompt::SaveScene => {
                match crate::dialog::FileDialog::new().add_filter("Bayleaf scene", &[EXTENSION]).set_file_name(format!("scene.{EXTENSION}")).save_file() {
                    Some(path) => json!({ "path": path }),
                    None => return,
                }
            }
            // New Project has a window of its own: name, place, starting point and modules.
            Prompt::NewProject => {
                self.new_project_window = Some(new_project_window::NewProjectWindow::new(self));
                return;
            }
            // Export Game has a window of its own for its choices.
            Prompt::Dialog => {
                if id == "project.export" {
                    self.export_window = Some(export_window::ExportWindow::new(self));
                }
                // Mend Merge Conflicts asks for the file, then shows its conflicts.
                if id == "merge.resolve"
                    && let Some(path) = crate::dialog::FileDialog::new()
                        .add_filter(tl("Scene or prefab"), &[EXTENSION, bayleaf_engine::prefab_cmds::PREFAB_EXTENSION])
                        .pick_file()
                {
                    merge_window::open(self, &path);
                }
                return;
            }
            Prompt::Folder => match crate::dialog::FileDialog::new().set_title(tl("Choose the folder to export the game into")).pick_folder() {
                Some(path) => json!({ "folder": path }),
                None => return,
            },
            Prompt::OpenProject => {
                match crate::dialog::FileDialog::new().add_filter("Bayleaf project", &[bayleaf_engine::project_cmds::PROJECT_EXTENSION]).pick_file() {
                    Some(path) => json!({ "path": path }),
                    None => return,
                }
            }
            // Deleting and duplicating act on every selected object, as one undo step.
            Prompt::SelectedObject if !self.also_selected.is_empty() && matches!(id, "scene.object.delete" | "scene.object.duplicate") => {
                let results = self.for_each_selected(id);
                if id == "scene.object.duplicate" {
                    let copies: Vec<StableId> = results.iter().filter_map(|r| r["id"].as_str().and_then(|s| StableId::parse_hex(s).ok())).collect();
                    self.select_only(copies.first().copied());
                    self.also_selected = copies.into_iter().skip(1).collect();
                }
                return;
            }
            Prompt::Fields(fields) => {
                self.form = Some(Form {
                    id: info.id,
                    label: info.label,
                    fields,
                    values: fields.iter().map(|f| f.default.to_owned()).collect(),
                    problem: None,
                    focus: true,
                });
                return;
            }
            Prompt::SelectedObject => match self.selected {
                Some(selected) => json!({ "id": selected }),
                None => {
                    self.status = crate::i18n::tf("{command}: select an object first.", &[("command", crate::i18n::tid(info.id, info.label))]);
                    return;
                }
            },
        };
        self.dispatch(id, &params, None);
    }

    /// Runs a command and reports the outcome in the status bar. Returns the result on success.
    pub(crate) fn dispatch(&mut self, id: &str, params: &Value, merge_key: Option<&str>) -> Option<Value> {
        // Light bakes on a thread of its own while the editor stays in use; it answers when done.
        if id == "light.bake" && self.registry.get(id).is_some_and(|c| (c.enabled)(&self.session).is_ok()) {
            bake_progress::start(self, params);
            return None;
        }
        // A file picked from outside the project: the editor asks first whether to copy it in.
        if outside_offer::hold(self, id, params, merge_key) {
            return None;
        }
        let label = self.registry.get(id).map_or(id, |c| crate::i18n::tid(c.id, c.label)).trim_end_matches(['…', '.']);
        match self.registry.execute_merging(&mut self.session, id, params, merge_key) {
            Ok(result) => {
                self.status = crate::i18n::tf("{command}: done", &[("command", label)]);
                if id.starts_with("tileset.") || id == "asset.sequence.import" {
                    self.tiles.forget();
                }
                // Files moved, made or saved may name others differently: the usages are looked at again.
                if (id.starts_with("asset.") && !matches!(id, "asset.usages" | "asset.unused" | "asset.uses" | "asset.list" | "asset.info"))
                    || matches!(id, "scene.save" | "scene.saveAs" | "graph.save" | "graph.saveAs" | "prefab.save" | "project.settings.set")
                {
                    self.usages.forget_mended(&result);
                }
                // Set Up Scene Merging says when the repository's settings could not be written.
                if id == "merge.setup"
                    && result["configured"] == false
                    && let Some(note) = result["note"].as_str()
                {
                    self.status = crate::i18n::tf(
                        "{command}: .gitattributes is set up, but not the repository's settings: {note}",
                        &[("command", label), ("note", note)],
                    );
                }
                if matches!(id, "scene.object.duplicate")
                    && let Some(copy) = result.get("id").and_then(Value::as_str).and_then(|s| StableId::parse_hex(s).ok())
                {
                    self.selected = Some(copy);
                    self.inspected_nodes = None;
                }
                if id == "scene.object.create"
                    && let Some(created) = result.get("id").and_then(Value::as_str).and_then(|s| StableId::parse_hex(s).ok())
                {
                    self.selected = Some(created);
                    self.inspected_nodes = None;
                }
                if matches!(id, "timeline.new" | "timeline.open") {
                    self.show_panel(Panel::Keyframes);
                }
                // What a graph lost to open (values that no longer fit their input) is said.
                if let Some(warnings) = result.get("warnings").and_then(Value::as_array).filter(|w| id == "graph.open" && !w.is_empty()) {
                    let said: Vec<&str> = warnings.iter().filter_map(Value::as_str).collect();
                    self.status = crate::i18n::tf("{command}: {warnings}", &[("command", label), ("warnings", &said.join("; "))]);
                }
                if matches!(id, "graph.new" | "graph.open")
                    && let Some(open) = self.session.graph().map(|g| g.id)
                {
                    self.graph_focus = Some(open);
                    self.sync_graph_tabs();
                    self.show_panel(Panel::Graph(open));
                }
                Some(result)
            }
            Err(error) => {
                self.status = crate::i18n::tf("{command}: {error}", &[("command", label), ("error", &crate::i18n::failure(&error))]);
                // A save over a file another program changed: the editor asks what to do.
                disk_prompt::hold_save(self, id, params, &error);
                None
            }
        }
    }

    /// When a prefab opens (by a click or a command), the selection waits for its level and the
    /// view frames the prefab; going back restores the selection of the level underneath.
    pub(crate) fn follow_prefab_levels(&mut self) {
        let depth = self.session.open_prefabs().len();
        while self.prefab_selections.len() < depth {
            self.prefab_selections.push((self.selected, std::mem::take(&mut self.also_selected)));
            self.selected = None;
            self.scene_view.reframe();
        }
        while self.prefab_selections.len() > depth {
            if let Some((selected, also)) = self.prefab_selections.pop() {
                self.selected = selected.filter(|id| self.session.scene().contains(*id));
                self.also_selected = also.into_iter().filter(|id| self.session.scene().contains(*id)).collect();
            }
            self.scene_view.reframe();
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let scene = self.session.scene_path().and_then(|p| p.file_name()).map_or_else(|| "Untitled scene".to_owned(), |n| n.to_string_lossy().into_owned());
        // An open prefab is what is being edited.
        let file = self.session.open_prefabs().last().map_or(scene, |p| p.rsplit('/').next().unwrap_or(p).to_owned());
        let dirty = if self.session.is_dirty() { " (modified)" } else { "" };
        let title = format!("{file}{dirty} - Bayleaf Engine");
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

/// Asks before closing a graph with unsaved changes.
pub(crate) fn confirm_discard_graph() -> bool {
    let answer = crate::dialog::MessageDialog::new()
        .set_title("Unsaved changes")
        .set_description("The graph has unsaved changes. Discard them?")
        .set_buttons(crate::dialog::MessageButtons::YesNo)
        .show();
    answer == crate::dialog::MessageDialogResult::Yes
}

fn confirm_discard() -> bool {
    let answer = crate::dialog::MessageDialog::new()
        .set_title("Unsaved changes")
        .set_description("The scene has unsaved changes. Discard them?")
        .set_buttons(crate::dialog::MessageButtons::YesNo)
        .show();
    answer == crate::dialog::MessageDialogResult::Yes
}

/// Parses shortcuts such as `Ctrl+Shift+S` or `Delete`. `Ctrl` means Cmd on macOS.
impl Editor {
    /// Brings forward the graph of the visual script where play just stopped, opening it if need be.
    fn show_script_stop(&mut self) {
        let stop = self.session.script_debug_stop();
        if stop == self.script_stop {
            return;
        }
        self.script_stop.clone_from(&stop);
        let Some((file, _)) = stop else { return };
        let open = self
            .session
            .graphs()
            .iter()
            .find(|g| g.path.as_deref().and_then(|p| self.session.script_debug_key(p)).as_deref() == Some(file.as_str()))
            .map(|g| g.id);
        let id = match open {
            Some(id) => Some(id),
            None => {
                let path = file.split('/').fold(self.session.script_dir(), |path, part| path.join(part));
                self.dispatch("graph.open", &serde_json::json!({ "path": path }), None);
                self.session.graph().filter(|g| g.path.as_deref() == Some(path.as_path())).map(|g| g.id)
            }
        };
        if let Some(id) = id {
            self.show_panel(Panel::Graph(id));
        }
    }
}

/// F1 to F12, which no panel takes for editing.
fn function_key(key: egui::Key) -> bool {
    use egui::Key::{F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12};
    matches!(key, F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12)
}

fn parse_shortcut(text: &str) -> Option<egui::KeyboardShortcut> {
    let mut parts: Vec<&str> = text.split('+').collect();
    let key = egui::Key::from_name(parts.pop()?)?;
    let mut modifiers = egui::Modifiers::NONE;
    for part in parts {
        modifiers |= match part {
            "Ctrl" => egui::Modifiers::COMMAND,
            "Shift" => egui::Modifiers::SHIFT,
            "Alt" => egui::Modifiers::ALT,
            _ => return None,
        };
    }
    Some(egui::KeyboardShortcut::new(modifiers, key))
}

/// A command's form ([`Prompt::Fields`]) while it is open.
struct Form {
    id: &'static str,
    label: &'static str,
    fields: &'static [bayleaf_engine::PromptField],
    values: Vec<String>,
    /// Why the last try did not run.
    problem: Option<String>,
    /// The first field still has to take the keyboard focus.
    focus: bool,
}

/// The keys a game sees held, by name (`docs/script-abi.md`): egui's held keys, and `Shift`, `Ctrl`,
/// `Alt` and (on macOS, Command) `Meta`, which egui keeps apart as modifiers.
pub fn held_keys(input: &egui::InputState) -> std::collections::HashSet<String> {
    let mut keys: std::collections::HashSet<String> = input.keys_down.iter().map(|k| k.name().to_owned()).collect();
    let m = input.modifiers;
    for (held, name) in [(m.shift, "Shift"), (m.ctrl, "Ctrl"), (m.alt, "Alt"), (m.mac_cmd, "Meta")] {
        if held {
            keys.insert(name.to_owned());
        }
    }
    keys
}

/// Points of scrolling that make one wheel notch, for wheels and touchpads that report points.
const POINTS_PER_NOTCH: f32 = 50.0;

/// Mouse wheel notches turned this frame, +up (away from the player), from egui's raw wheel events.
pub fn wheel_notches(input: &egui::InputState) -> f32 {
    input
        .events
        .iter()
        .map(|event| match event {
            egui::Event::MouseWheel { unit, delta, .. } => match unit {
                egui::MouseWheelUnit::Line => delta.y,
                egui::MouseWheelUnit::Point => delta.y / POINTS_PER_NOTCH,
                egui::MouseWheelUnit::Page => delta.y * 3.0,
            },
            _ => 0.0,
        })
        .sum()
}

#[cfg(test)]
mod ui_tests;

#[cfg(test)]
mod tests {
    use super::parse_shortcut;

    #[test]
    fn every_registered_shortcut_parses() {
        let registry = bayleaf_engine::CommandRegistry::with_builtins();
        for command in registry.list(&bayleaf_engine::Session::default()) {
            if !command.shortcut.is_empty() {
                assert!(parse_shortcut(command.shortcut).is_some(), "{} has shortcut {:?}", command.id, command.shortcut);
            }
        }
    }
}

/// The model files objects were placed from, and when each last changed (with its import
/// settings), so a file exported again updates its objects.
#[derive(Default)]
struct ModelCopies {
    seen: std::collections::HashMap<String, (Option<std::time::SystemTime>, Option<std::time::SystemTime>)>,
    /// When to look again (seconds of the editor's clock).
    next: f64,
}
