//! Project Settings: what applies to the whole project, such as the modules it uses, physics, the
//! project's Input Map, how shadows are drawn, what files brought in start with and the editor's
//! preferences for it. Reads the settings
//! once per project and changes them only through `project.settings.set` (the modules through
//! `project.modules.set`).

use crate::i18n::tl;
use bayleaf_engine::project_cmds::{MAX_SHADOW_DISTANCE, PhysicsPrecision, PhysicsSettings, ProjectSettings, SHADOW_RESOLUTIONS, settings_of};
use serde_json::json;

use crate::Editor;
use crate::drag_wrap::WrapDrag;
use crate::theme::{self, ROW_HEIGHT};

/// The settings shown, and the project folder they belong to.
#[derive(Default)]
pub(crate) struct Shown {
    project: Option<std::path::PathBuf>,
    settings: Option<ProjectSettings>,
    /// The category picked in the list on the left.
    category: Category,
}

/// The kinds of settings, listed on the left of the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Category {
    Modules,
    #[default]
    Physics,
    Layers,
    Input,
    Graphics,
    Import,
    Game,
    Preferences,
}

impl Category {
    const ALL: [Category; 8] =
        [Category::Modules, Category::Physics, Category::Layers, Category::Input, Category::Graphics, Category::Import, Category::Game, Category::Preferences];

    fn label(self) -> &'static str {
        match self {
            Category::Modules => "Modules",
            Category::Physics => "Physics",
            Category::Layers => "Layers",
            Category::Input => "Input",
            Category::Graphics => "Graphics",
            Category::Import => "Import",
            Category::Game => "Game",
            Category::Preferences => "Preferences",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Category::Modules => "Parts of the engine this project uses, such as physics and sound",
            Category::Physics => "Physics in play mode, gravity and precision",
            Category::Layers => "Names for the layers objects are on, and which layers meet",
            Category::Input => "The project's Input Map",
            Category::Graphics => "How sharp shadows are, how far they reach and how many lights cast them",
            Category::Import => "What images, models and sounds brought into the project start with",
            Category::Game => "How the exported game shows itself",
            Category::Preferences => "How the editor looks to you, and how it shows this project",
        }
    }
}

/// The open project's settings: read once per project, then kept as this panel changes them.
pub(crate) fn current(editor: &mut Editor) -> ProjectSettings {
    let project = editor.session.project_dir().map(std::path::Path::to_path_buf);
    if editor.project_settings.settings.is_none() || editor.project_settings.project != project {
        let category = editor.project_settings.category;
        editor.project_settings = Shown { settings: Some(settings_of(&editor.session)), project, category };
    }
    editor.project_settings.settings.clone().unwrap_or_default()
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    let mut settings = current(editor);
    let project = editor.project_settings.project.clone();
    let before = settings.clone();
    let input_files = editor.project.input_map_files();
    let images = editor.project.image_files();
    let gpu_samples = editor.gpu_samples.clone();
    let mut edit = None;
    let mut modules = None;
    let mut category = editor.project_settings.category;
    let mut personalization = editor.personalization;
    // The categories on the left; the chosen one's settings on the right.
    egui::Panel::left("project settings categories").resizable(true).default_size(150.0).min_size(100.0).frame(egui::Frame::new()).show(ui, |ui| {
        ui.add_space(4.0);
        for choice in Category::ALL {
            let button = egui::Button::selectable(category == choice, tl(choice.label())).min_size(egui::vec2(ui.available_width(), ROW_HEIGHT));
            if ui.add(button).on_hover_text(tl(choice.hint())).clicked() {
                category = choice;
            }
        }
    });
    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO })).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(4.0);
            if project.is_none() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(tl("Open a project to change its settings. Scenes outside a project use these defaults.")).color(t.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(theme::GAP);
            }
            if category == Category::Preferences {
                crate::personalization::section(ui, t, &mut personalization);
                ui.add_space(theme::GAP);
            }
            ui.add_enabled_ui(project.is_some(), |ui| {
                match category {
                    Category::Modules => modules = modules_section(ui, t, &editor.session),
                    Category::Physics => physics_section(ui, t, &mut settings),
                    Category::Layers => layers_section(ui, t, &mut settings),
                    Category::Input => edit = input_section(ui, t, &input_files, &mut settings),
                    Category::Graphics => graphics_section(ui, t, &mut settings, gpu_samples.as_deref()),
                    Category::Import => import_section(ui, t, &mut settings),
                    Category::Game => game_section(ui, t, &images, &mut settings),
                    Category::Preferences => preferences_section(ui, t, &mut settings),
                }
                if !matches!(category, Category::Preferences | Category::Game | Category::Graphics | Category::Modules | Category::Import) {
                    ui.add_space(theme::GAP);
                    ui.label(egui::RichText::new(tl("Play mode uses these settings from its next start.")).small().color(t.text_muted));
                }
            });
        });
    });
    editor.project_settings.category = category;
    if personalization != editor.personalization {
        editor.personalization = personalization;
        crate::personalization::apply(ui.ctx(), personalization);
        ui.ctx().request_repaint();
    }
    if settings != before {
        let params = json!({ "settings": settings });
        if editor.dispatch("project.settings.set", &params, None).is_some() {
            editor.project_settings.settings = Some(settings);
        }
    }
    if let Some(on) = modules {
        editor.dispatch("project.modules.set", &json!({ "modules": on }), None);
    }
    if let Some(relative) = edit {
        let path = editor.session.script_dir().join(relative);
        editor.inspect_file(path);
    }
}

/// The modules the project uses, each with what it adds; returns the new list when one is turned on
/// or off. A module others need stays on while they are; one turned on brings what it needs.
fn modules_section(ui: &mut egui::Ui, t: &theme::Tokens, session: &bayleaf_engine::Session) -> Option<Vec<&'static str>> {
    use bayleaf_engine::modules::{MODULES, is_on, objects_using_module};
    let on: Vec<&'static str> = MODULES.iter().filter(|m| is_on(session, m.id)).map(|m| m.id).collect();
    let mut changed = None;
    theme::headed(t, "Modules").show(ui, |ui| {
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl(
                    "A module that is off leaves Add Component, the node menu and play mode. What scenes keep of it stays as written and comes back when it is on again.",
                ))
                .small()
                .color(t.text_muted),
            )
            .wrap(),
        );
        ui.add_space(theme::GAP);
        for module in MODULES {
            let mut checked = on.contains(&module.id);
            let needed_by: Vec<&str> = MODULES.iter().filter(|m| on.contains(&m.id) && m.needs.contains(&module.id)).map(|m| tl(m.name)).collect();
            let missing: Vec<&str> = module.needs.iter().filter(|n| !on.contains(n)).filter_map(|n| bayleaf_engine::modules::module(n)).map(|m| tl(m.name)).collect();
            let locked = checked && !needed_by.is_empty();
            let response = ui.add_enabled(!locked, egui::Checkbox::new(&mut checked, tl(module.name)));
            let response = if !needed_by.is_empty() {
                response.on_disabled_hover_text(crate::i18n::tf("Needed by {modules}", &[("modules", &needed_by.join(", "))]))
            } else if !missing.is_empty() {
                // Turning it on brings what it needs (project.modules.set adds them).
                response.on_hover_text(crate::i18n::tf("Also turns on {modules}, which it needs", &[("modules", &missing.join(", "))]))
            } else {
                response
            };
            if response.changed() {
                let list: Vec<&'static str> = MODULES.iter().filter(|m| if m.id == module.id { checked } else { on.contains(&m.id) }).map(|m| m.id).collect();
                changed = Some(list);
            }
            let note = |ui: &mut egui::Ui, text: &str, color: egui::Color32| {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add(egui::Label::new(egui::RichText::new(text).small().color(color)).wrap());
                });
            };
            note(ui, tl(module.description), t.text_muted);
            if !module.built {
                note(ui, tl("This build of the editor does not have it, so it does nothing here."), t.warning);
            }
            if !checked {
                let objects = objects_using_module(session, module.id);
                if objects > 0 {
                    note(ui, &crate::i18n::tn(objects as u64, "1 object in this scene uses it; kept as written.", "{n} objects in this scene use it; kept as written."), t.warning);
                }
            }
            ui.add_space(4.0);
        }
    });
    changed
}

/// Physics in play mode: on or off, gravity, and how precisely positions count.
fn physics_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings) {
    theme::headed(t, "Physics").show(ui, |ui| {
        ui.checkbox(&mut settings.physics.enabled, tl("Physics in play mode"))
            .on_hover_text(tl("Off: Rigid Bodies and Colliders do nothing when the game runs"));
        ui.add_enabled_ui(settings.physics.enabled, |ui| {
            ui.horizontal(|ui| {
                ui.label(tl("Gravity"));
                for (axis, value) in ["X", "Y", "Z"].iter().zip(settings.physics.gravity.iter_mut()) {
                    let field = ui
                        .add_sized(
                            [64.0, ROW_HEIGHT - 4.0],
                            egui::DragValue::new(value).speed(0.05).range(-1000.0..=1000.0).max_decimals(2).prefix(format!("{axis} ")),
                        )
                        .wrap_drag();
                    ui.ctx().accesskit_node_builder(field.id, |node| {
                        node.set_label(crate::i18n::tf("Gravity {axis}, metres per second squared", &[("axis", axis)]))
                    });
                }
                ui.label(egui::RichText::new(tl("m/s²")).color(t.text_muted));
            });
            if ui.button(tl("Earth Gravity")).on_hover_text(tl("9.81 m/s² downwards")).clicked() {
                settings.physics.gravity = PhysicsSettings::default().gravity;
            }
            ui.horizontal(|ui| {
                ui.label(tl("Precision"));
                let choices = [
                    (PhysicsPrecision::Single, "Single", "Faster; exact to the millimetre within about 10 km of the world's centre"),
                    (PhysicsPrecision::Double, "Double", "About a third slower physics; exact far from the centre, for large worlds"),
                ];
                for (value, label, hint) in choices {
                    let button = ui.add(egui::Button::selectable(settings.physics.precision == value, tl(label))).on_hover_text(tl(hint));
                    ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(crate::i18n::tf("{label} physics precision", &[("label", tl(label))])));
                    if button.clicked() {
                        settings.physics.precision = value;
                    }
                }
            });
        });
    });
}

/// The project's layers: names for layers 3 to 31 (the first three are built in), and which
/// layers' objects meet.
fn layers_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings) {
    use bayleaf_engine::layers::BUILT_IN;
    use bayleaf_engine::scene::components::LAYERS;
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(tl(text)).small().color(t.text_muted)).wrap());
    };
    theme::headed(t, "Layers").show(ui, |ui| {
        muted(ui, "Each object is on one layer, chosen in the Inspector under its name. Name a layer to offer it there; clear a name to stop offering it.");
        ui.add_space(theme::GAP);
        // The named layers, then one field to name the first free one.
        let free = (0..LAYERS).find(|n| settings.layers.name(*n).is_none());
        let shown: Vec<u8> = (0..LAYERS).filter(|n| settings.layers.name(*n).is_some() || Some(*n) == free).collect();
        for n in shown {
            ui.horizontal(|ui| {
                ui.set_min_height(ROW_HEIGHT);
                let label = ui.add_sized(
                    [theme::LABEL_WIDTH, ROW_HEIGHT],
                    egui::Label::new(egui::RichText::new(crate::i18n::tf("Layer {n}", &[("n", &n.to_string())])).color(t.text_muted)),
                );
                let width = (ui.available_width() - 1.0).max(16.0);
                if let Some(built_in) = BUILT_IN.get(usize::from(n)) {
                    ui.add_sized([width, ROW_HEIGHT], egui::Label::new(tl(built_in)).truncate())
                        .labelled_by(label.id)
                        .on_hover_text(tl("Built in: every project has it"));
                    return;
                }
                // What is typed shows as it is and counts once the field is left.
                let id = ui.make_persistent_id(("layer name", n));
                let saved = settings.layers.names.get(&n).cloned().unwrap_or_default();
                let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| saved.clone());
                let response = ui
                    .add_sized(
                        [width, ROW_HEIGHT],
                        egui::TextEdit::singleline(&mut text).char_limit(bayleaf_engine::layers::MAX_NAME).hint_text(tl("Name a new layer")),
                    )
                    .labelled_by(label.id);
                if response.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, text.clone()));
                } else {
                    ui.data_mut(|d| d.remove::<String>(id));
                }
                if response.lost_focus() {
                    let name = text.trim();
                    if name.is_empty() {
                        settings.layers.names.remove(&n);
                    } else {
                        settings.layers.names.insert(n, name.to_owned());
                    }
                }
            });
        }
    });
    ui.add_space(theme::SECTION_GAP);
    let named = settings.layers.named();
    theme::headed(t, "Which Layers Meet").show(ui, |ui| {
        muted(ui, "Objects on two layers that do not meet pass through each other and never touch. Rays and areas look on the layers they are given.");
        ui.add_space(theme::GAP);
        for (a, _) in &named {
            let name_a = crate::inspector::layer_name(*a, &named);
            ui.label(egui::RichText::new(crate::i18n::tf("{layer} meets", &[("layer", &name_a)])).strong());
            ui.horizontal_wrapped(|ui| {
                for (b, _) in &named {
                    let name_b = crate::inspector::layer_name(*b, &named);
                    let mut meet = settings.layers.meet(*a, *b);
                    let response = ui.checkbox(&mut meet, &name_b);
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(crate::i18n::tf("{a} meets {b}", &[("a", &name_a), ("b", &name_b)])));
                    if response.changed() {
                        settings.layers = settings.layers.with_meeting(*a, *b, meet);
                    }
                }
            });
            ui.add_space(4.0);
        }
    });
}

/// The name of multisampling with `count` samples a pixel.
fn samples_label(count: u32) -> &'static str {
    match count {
        1 => "Off",
        2 => "2 Samples a Pixel",
        4 => "4 Samples a Pixel",
        _ => "8 Samples a Pixel",
    }
}

/// What multisampling with `count` samples a pixel gives and costs.
fn samples_hint(count: u32) -> &'static str {
    match count {
        1 => "Edges are drawn once a pixel: hardest edges, least GPU memory and time",
        2 => "Lightly smoothed edges for little GPU memory and time",
        4 => "Smooth edges at a moderate cost: the usual choice",
        _ => "The smoothest edges, for the most GPU memory and time",
    }
}

/// How shadows and edges are drawn in the Scene and Game views, scene renders and the exported game.
/// `gpu_samples` are the sample counts this window's GPU has, once known.
fn graphics_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings, gpu_samples: Option<&[u32]>) {
    let graphics = &mut settings.graphics;
    let note = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(tl(text)).small().color(t.text_muted)).wrap());
    };
    theme::headed(t, "Shadows").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Resolution", |ui, label, width| {
            craft_ui::ComboBox::from_id_salt("shadow resolution")
                .width((width - 1.0).max(16.0))
                .selected_text(crate::i18n::tf("{size} × {size}", &[("size", &graphics.shadow_resolution.to_string())]))
                .show_ui(ui, |ui| {
                    for size in SHADOW_RESOLUTIONS {
                        let text = crate::i18n::tf("{size} × {size}", &[("size", &size.to_string())]);
                        if ui.selectable_label(graphics.shadow_resolution == size, text).clicked() {
                            graphics.shadow_resolution = size;
                        }
                    }
                })
                .response
                .labelled_by(label)
                .on_hover_text(tl("Texels per side of each shadow map: larger is sharper and uses more graphics memory"));
        });
        crate::value_editor::row(ui, t, "Shadow Lights", |ui, label, width| {
            ui.add_sized([width, ROW_HEIGHT], egui::DragValue::new(&mut graphics.shadow_lights).range(1..=4).speed(0.05))
                .wrap_drag()
                .labelled_by(label)
                .on_hover_text(tl("How many lights cast shadows at once, 1 to 4; sun-like lights come first, then the nearest"));
        });
        note(ui, "Each light that casts shadows draws the scene again from where it stands (six times for a Point Light), so more lights cost more.");
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Sun Shadows").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Cascades", |ui, label, width| {
            ui.add_sized([width, ROW_HEIGHT], egui::DragValue::new(&mut graphics.shadow_cascades).range(1..=4).speed(0.05))
                .wrap_drag()
                .labelled_by(label)
                .on_hover_text(tl("How many maps a sun's shadow is split into by distance, 1 to 4: near shadows stay sharp in a large scene"));
        });
        crate::value_editor::row(ui, t, "Distance", |ui, label, width| {
            let speed = (f64::from(graphics.shadow_distance) * 0.01).max(0.5);
            ui.add_sized(
                [width, ROW_HEIGHT],
                egui::DragValue::new(&mut graphics.shadow_distance).range(0.0..=MAX_SHADOW_DISTANCE).speed(speed).max_decimals(1),
            )
            .wrap_drag()
            .labelled_by(label)
            .on_hover_text(tl("How far from the camera a sun's shadow reaches, in world units; 0 for the whole scene"));
        });
        let reach = if graphics.shadow_distance > 0.0 {
            "Past this distance from the camera, shapes cast no sun shadow; a shorter distance gives sharper shadows nearby."
        } else {
            "0: the shadow covers the whole scene."
        };
        note(ui, reach);
        note(
            ui,
            "Cascades apply to scenes wider than about 80 units, and to any scene when the distance is shorter than it; otherwise a sun shadow is one map.",
        );
    });
    ui.add_space(theme::GAP);
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Antialiasing").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Multisampling", |ui, label, width| {
            craft_ui::ComboBox::from_id_salt("multisampling")
                .width((width - 1.0).max(16.0))
                .selected_text(tl(samples_label(graphics.multisampling)))
                .show_ui(ui, |ui| {
                    for count in bayleaf_render::SAMPLE_COUNTS {
                        let has = gpu_samples.is_none_or(|counts| counts.contains(&count));
                        let choice = ui
                            .add_enabled(has, egui::Button::selectable(graphics.multisampling == count, tl(samples_label(count))))
                            .on_hover_text(tl(samples_hint(count)))
                            .on_disabled_hover_text(tl("This computer's GPU cannot draw so many; a game may still use it on another"));
                        if choice.clicked() {
                            graphics.multisampling = count;
                        }
                    }
                })
                .response
                .labelled_by(label)
                .on_hover_text(tl(samples_hint(graphics.multisampling)));
        });
        if let Some(drawn) = gpu_samples.map(|counts| bayleaf_render::usable_samples(graphics.multisampling, counts))
            && drawn != graphics.multisampling
        {
            let text = crate::i18n::tf("This computer's GPU draws {samples} instead.", &[("samples", tl(samples_label(drawn)))]);
            ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.warning)).wrap());
        }
        note(ui, "Each shape's edges are smoothed as it is drawn. A post-processing asset's Antialiasing smooths what is left, or does the work alone with multisampling off.");
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Post-processing Effects").show(ui, |ui| {
        let effects = &mut graphics.effects;
        for (on, label) in [
            (&mut effects.tone_mapping, "Tone Mapping"),
            (&mut effects.bloom, "Bloom"),
            (&mut effects.color, "Color Adjustment"),
            (&mut effects.vignette, "Vignette"),
            (&mut effects.depth_fog, "Depth Fog"),
            (&mut effects.occlusion, "Ambient Occlusion"),
            (&mut effects.antialiasing, "Antialiasing"),
        ] {
            ui.checkbox(on, tl(label));
        }
        note(ui, "The effects scenes may use at all: an effect turned off here stays off whatever a post-processing asset says.");
    });
    ui.add_space(theme::GAP);
    note(ui, "The Scene and Game views show changes at once; the exported game and scene renders use them too.");
}

/// What files brought into the project start with: each kind's import settings, as a file's own are
/// shown in the Inspector.
fn import_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings) {
    let import = &mut settings.import;
    theme::headed(t, "Images").show(ui, |ui| {
        crate::file_inspector::image_import(ui, &mut import.image);
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Models").show(ui, |ui| {
        crate::file_inspector::model_import(ui, &mut import.model);
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Sounds").show(ui, |ui| {
        crate::file_inspector::sound_import(ui, &mut import.sound);
    });
    ui.add_space(theme::GAP);
    ui.add(
        egui::Label::new(
            egui::RichText::new(tl(
                "Each image, model and sound brought into the project starts with these; files already in it keep their own settings. To give a folder's files these settings, choose Apply Import Defaults on it in the Project panel.",
            ))
            .small()
            .color(t.text_muted),
        )
        .wrap(),
    );
}

/// How the editor shows this project.
fn preferences_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings) {
    theme::headed(t, "Project Panel").show(ui, |ui| {
        ui.checkbox(&mut settings.editor.hide_extensions, tl("Hide file extensions"));
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl(
                    "Show names without .bmaterial, .png and the like; the kind of each file still shows, and renaming keeps the extension.",
                ))
                .small()
                .color(t.text_muted),
            )
            .wrap(),
        );
    });
}

/// The project's Input Map: which `.binput` asset every script and Player Control read (an
/// object's own Input Map component comes first for it). Returns the asset to open for editing.
fn input_section(ui: &mut egui::Ui, t: &theme::Tokens, files: &[String], settings: &mut ProjectSettings) -> Option<String> {
    let mut edit = None;
    theme::headed(t, "Input").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Input Map", |ui, label, width| {
            ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let current = settings.input.map.clone();
                if !current.is_empty() {
                    let button = ui.button(tl("Edit")).on_hover_text(tl("Open it in the Inspector to change its actions"));
                    ui.ctx().accesskit_node_builder(button.id, |node| node.set_label("Edit the Input Map"));
                    if button.clicked() {
                        edit = Some(current.clone());
                    }
                }
                let shown = if current.is_empty() { "None".to_owned() } else { current.clone() };
                let list = craft_ui::ComboBox::from_id_salt("project input map")
                    .width((ui.available_width() - 1.0).max(16.0))
                    .truncate()
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(current.is_empty(), tl("None")).clicked() {
                            settings.input.map.clear();
                        }
                        for file in files {
                            if ui.selectable_label(current == *file, file).clicked() {
                                settings.input.map = file.clone();
                            }
                        }
                        if files.is_empty() {
                            ui.label(egui::RichText::new(tl("No .binput files yet: create one in the Project panel")).color(t.text_muted));
                        }
                    })
                    .response
                    .labelled_by(label);
                // An Input Map can also be dragged here from the Project panel.
                if let Some(dropped) = crate::value_editor::file_drop(ui, &list, |path| files.iter().any(|f| f == path)) {
                    settings.input.map = dropped;
                }
            });
        });
        let note = if settings.input.actions.is_some() {
            "This project's actions are still in its project file from an older version; open the project again to move them into an Input Map."
        } else {
            "An Input Map holds maps, each with its actions; one map is active at a time. Code and visual scripts name an action map/action (Player/Jump). Objects can carry their own with an Input Map component."
        };
        ui.add(egui::Label::new(egui::RichText::new(note).small().color(t.text_muted)).wrap());
    });
    edit
}

/// How the exported game shows itself: its window's icon.
fn game_section(ui: &mut egui::Ui, t: &theme::Tokens, images: &[String], settings: &mut ProjectSettings) {
    theme::headed(t, "Game").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Icon", |ui, label, width| {
            let current = settings.game.icon.clone();
            let pngs: Vec<&String> = images.iter().filter(|f| f.to_ascii_lowercase().ends_with(".png")).collect();
            let shown = if current.is_empty() { tl("The engine's").to_owned() } else { current.clone() };
            let list = craft_ui::ComboBox::from_id_salt("game icon")
                .width((width - 1.0).max(16.0))
                .truncate()
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(current.is_empty(), tl("The engine's")).clicked() {
                        settings.game.icon.clear();
                    }
                    for file in &pngs {
                        if ui.selectable_label(current == **file, file.as_str()).clicked() {
                            settings.game.icon = (*file).clone();
                        }
                    }
                    if pngs.is_empty() {
                        ui.label(egui::RichText::new(tl("No PNG images in the project folder")).color(t.text_muted));
                    }
                })
                .response
                .labelled_by(label);
            // A PNG can also be dragged here from the Project panel.
            if let Some(dropped) = crate::value_editor::file_drop(ui, &list, |path| path.to_ascii_lowercase().ends_with(".png")) {
                settings.game.icon = dropped;
            }
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl(
                    "The exported game's window shows this image (a square PNG). File > Export Game writes the game into a folder of its own.",
                ))
                .small()
                .color(t.text_muted),
            )
            .wrap(),
        );
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Scripts").show(ui, |ui| {
        ui.checkbox(&mut settings.game.script_threads, tl("Scripts on several threads"))
            .on_hover_text(tl("Scripts of different objects run at once, in play mode and in the game"));
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl(
                    "Each script then reads other objects and the game's values as the step began, apart from what scripts of its own object set; a script that must see them change in the same step can ask to run alone. Takes effect when play starts.",
                ))
                .small()
                .color(t.text_muted),
            )
            .wrap(),
        );
        // The limit in millions of instructions, as people think of it; kept whole in the file.
        crate::value_editor::row(ui, t, "Longest call", |ui, label, _| {
            let (least, most) = (bayleaf_engine::script::MIN_FUEL_PER_CALL as f64 / 1e6, bayleaf_engine::script::MAX_FUEL_PER_CALL as f64 / 1e6);
            let mut millions = settings.game.script_fuel as f64 / 1e6;
            let response = ui
                .add(egui::DragValue::new(&mut millions).range(least..=most).speed(0.5).max_decimals(1).suffix(tl(" million instructions")))
                .labelled_by(label)
                .on_hover_text(tl("How long one call of a script may run before the script is stopped"));
            if response.changed() {
                settings.game.script_fuel = (millions * 1e6).round() as u64;
            }
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl(
                    "A script whose call runs longer stops, with a message in the Console, so a loop that never ends cannot freeze the game. Raise it for heavy work done at once, such as making a level when the game starts. Native scripts have no limit. Takes effect when play starts.",
                ))
                .small()
                .color(t.text_muted),
            )
            .wrap(),
        );
    });
}

/// Reads the settings again the next time the panel shows, after something else changed them.
pub(crate) fn forget(editor: &mut Editor) {
    editor.project_settings.settings = None;
}
