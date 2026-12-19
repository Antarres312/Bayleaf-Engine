//! Project Settings: what applies to the whole project, such as the modules it uses, physics, the
//! project's Input Map, how shadows are drawn, what files brought in start with and the editor's
//! preferences for it. Reads the settings
//! once per project and changes them only through `project.settings.set`. Its Modules page says
//! which modules are on and opens the Modules window (`modules_window`), which changes them.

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
    Sound,
    Packs,
    Preferences,
}

impl Category {
    const ALL: [Category; 10] = [
        Category::Modules,
        Category::Physics,
        Category::Layers,
        Category::Input,
        Category::Graphics,
        Category::Import,
        Category::Game,
        Category::Sound,
        Category::Packs,
        Category::Preferences,
    ];

    fn label(self) -> &'static str {
        match self {
            Category::Modules => "Modules",
            Category::Physics => "Physics",
            Category::Layers => "Layers",
            Category::Input => "Input",
            Category::Graphics => "Graphics",
            Category::Import => "Import",
            Category::Game => "Game",
            Category::Sound => "Sound",
            Category::Packs => "Packs",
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
            Category::Sound => "The groups sounds play into: their volumes, effects and ducking",
            Category::Packs => "Which files the game loads together, by what a scene needs",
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
    let mut open_modules = false;
    let mut category = editor.project_settings.category;
    let mut personalization = editor.personalization;
    let mut pack_changes = Vec::new();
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
            // The Modules window opens outside a project too, to read what each module adds.
            if category == Category::Modules {
                open_modules = modules_section(ui, t, &editor.session);
                ui.add_space(theme::GAP);
                crate::plugins_view::section(editor, ui, t);
            }
            ui.add_enabled_ui(project.is_some(), |ui| match category {
                Category::Modules => {}
                Category::Physics => physics_section(ui, t, &mut settings),
                Category::Layers => layers_section(ui, t, &mut settings),
                Category::Input => edit = input_section(ui, t, &input_files, &mut settings),
                Category::Graphics => graphics_section(ui, t, &mut settings, gpu_samples.as_deref()),
                Category::Import => import_section(ui, t, &mut settings),
                Category::Game => game_section(ui, t, &images, &mut settings),
                Category::Sound => sound_section(ui, t, &mut settings),
                Category::Packs => pack_changes = crate::packs_view::settings_section(editor, ui, t),
                Category::Preferences => preferences_section(ui, t, &mut settings),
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
    crate::packs_view::apply(editor, pack_changes);
    if open_modules {
        editor.open_modules_window();
    }
    if let Some(relative) = edit {
        let path = editor.session.script_dir().join(relative);
        editor.inspect_file(path);
    }
}

/// Which modules the project uses, in a line, and the button that opens the Modules window, where
/// they are turned on and off. Returns whether it was pressed.
fn modules_section(ui: &mut egui::Ui, t: &theme::Tokens, session: &bayleaf_engine::Session) -> bool {
    use bayleaf_engine::modules::{MODULES, is_on};
    let on: Vec<&str> = MODULES.iter().filter(|m| is_on(session, m.id)).map(|m| tl(m.name)).collect();
    theme::headed(t, "Modules")
        .about(tl("A module that is off leaves Add Component, the node menu and play mode. What scenes keep of it stays as written and comes back when it is on again."))
        .show(ui, |ui| {
            ui.add_space(theme::GAP);
            let count = crate::i18n::tf("{on} of {total} on", &[("on", &on.len().to_string()), ("total", &MODULES.len().to_string())]);
            ui.label(egui::RichText::new(count).strong());
            let names = if on.is_empty() { tl("No modules").to_owned() } else { on.join(", ") };
            ui.add(egui::Label::new(egui::RichText::new(names).color(t.text_muted)).wrap());
            ui.add_space(theme::GAP * 2.0);
            ui.button(tl("Open Modules…")).on_hover_text(tl("Turn modules on and off, and see what each one adds and needs")).clicked()
        })
        .inner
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
    theme::headed(t, "Layers")
        .about(tl("Each object is on one layer, chosen in the Inspector under its name. Name a layer to offer it there; clear a name to stop offering it."))
        .show(ui, |ui| {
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
    theme::headed(t, "Which Layers Meet")
        .about(tl("Objects on two layers that do not meet pass through each other and never touch. Rays and areas look on the layers they are given."))
        .show(ui, |ui| {
            ui.add_space(theme::GAP);
            for (a, _) in &named {
                let name_a = crate::inspector::layer_name(*a, &named);
                ui.label(egui::RichText::new(crate::i18n::tf("{layer} meets", &[("layer", &name_a)])).strong());
                ui.horizontal_wrapped(|ui| {
                    for (b, _) in &named {
                        let name_b = crate::inspector::layer_name(*b, &named);
                        let mut meet = settings.layers.meet(*a, *b);
                        let response = ui.checkbox(&mut meet, &name_b);
                        ui.ctx()
                            .accesskit_node_builder(response.id, |node| node.set_label(crate::i18n::tf("{a} meets {b}", &[("a", &name_a), ("b", &name_b)])));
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
    theme::headed(t, "Shadows")
        .about(tl("Each light that casts shadows draws the scene again from where it stands (six times for a Point Light), so more lights cost more."))
        .show(ui, |ui| {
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
                ui.add_sized([width, ROW_HEIGHT], crate::number::whole(&mut graphics.shadow_lights, |d| d.range(1..=4).speed(0.05)))
                    .wrap_drag()
                    .labelled_by(label)
                    .on_hover_text(tl("How many lights cast shadows at once, 1 to 4; sun-like lights come first, then the nearest"));
            });
        });
    ui.add_space(theme::SECTION_GAP);
    let reach = if graphics.shadow_distance > 0.0 {
        "Past this distance from the camera, shapes cast no sun shadow; a shorter distance gives sharper shadows nearby."
    } else {
        "0: the shadow covers the whole scene."
    };
    let about = format!(
        "{}\n\n{}",
        tl(reach),
        tl("Cascades apply to scenes wider than about 80 units, and to any scene when the distance is shorter than it; otherwise a sun shadow is one map.")
    );
    theme::headed(t, "Sun Shadows").about(about).show(ui, |ui| {
        crate::value_editor::row(ui, t, "Cascades", |ui, label, width| {
            ui.add_sized([width, ROW_HEIGHT], crate::number::whole(&mut graphics.shadow_cascades, |d| d.range(1..=4).speed(0.05)))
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
    });
    ui.add_space(theme::GAP);
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Antialiasing").about(tl("Each shape's edges are smoothed as it is drawn. A post-processing asset's Antialiasing smooths what is left, or does the work alone with multisampling off.")).show(ui, |ui| {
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
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Post-processing Effects")
        .about(tl("The effects scenes may use at all: an effect turned off here stays off whatever a post-processing asset says."))
        .show(ui, |ui| {
            let effects = &mut graphics.effects;
            for (on, label) in [
                (&mut effects.tone_mapping, "Tone Mapping"),
                (&mut effects.bloom, "Bloom"),
                (&mut effects.color, "Color Adjustment"),
                (&mut effects.vignette, "Vignette"),
                (&mut effects.depth_fog, "Depth Fog"),
                (&mut effects.occlusion, "Ambient Occlusion"),
                (&mut effects.antialiasing, "Antialiasing"),
                (&mut effects.reflections, "Screen Reflections"),
            ] {
                ui.checkbox(on, tl(label));
            }
        });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Large Scenes")
        .about(tl("Shapes hidden behind large solid ones (closed, convex shapes such as boxes and walls) are left out of the picture, which looks the same; they still cast shadows. The profiler shows how many as Hidden Shapes."))
        .show(ui, |ui| {
            ui.checkbox(&mut graphics.hide_covered, tl("Hide Covered Shapes"))
                .on_hover_text(tl("Leave out shapes wholly hidden behind others, so fewer are drawn"));
        });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Reflections")
        .about(tl("Where no Reflection Volume covers a shiny surface, it reflects one picture of the whole scene, drawn again only when the scene changes. Turned off, it reflects only the sky. With Object Reflections, the shiny objects seen best reflect pictures of their own instead, which show what stands beside them in its place."))
        .show(ui, |ui| {
            ui.checkbox(&mut graphics.scene_reflections, tl("Scene Reflections"))
                .on_hover_text(tl("Shiny surfaces reflect the shapes around them, not only the sky"));
            ui.add_enabled_ui(graphics.scene_reflections, |ui| {
                crate::value_editor::row(ui, t, "Picture Size", |ui, label, width| {
                    craft_ui::ComboBox::from_id_salt("scene reflection size")
                        .width((width - 1.0).max(16.0))
                        .selected_text(crate::i18n::tf("{size} × {size}", &[("size", &graphics.scene_reflection_size.to_string())]))
                        .show_ui(ui, |ui| {
                            for size in bayleaf_render::SCENE_REFLECTION_SIZES {
                                let text = crate::i18n::tf("{size} × {size}", &[("size", &size.to_string())]);
                                if ui.selectable_label(graphics.scene_reflection_size == size, text).clicked() {
                                    graphics.scene_reflection_size = size;
                                }
                            }
                        })
                        .response
                        .labelled_by(label)
                        .on_hover_text(tl("Pixels per side of each of the six pictures of the scene: larger is sharper in mirrors and uses more graphics memory and time each time the scene changes"));
                });
            });
            ui.checkbox(&mut graphics.object_reflections, tl("Object Reflections"))
                .on_hover_text(tl("The shiny objects seen best (up to 8) reflect pictures drawn from their own middle, so what stands beside them shows at its true place and size; the rest, and objects too large, reflect Scene Reflections"));
            ui.add_enabled_ui(graphics.object_reflections, |ui| {
                crate::value_editor::row(ui, t, "Object Picture Size", |ui, label, width| {
                    craft_ui::ComboBox::from_id_salt("object reflection size")
                        .width((width - 1.0).max(16.0))
                        .selected_text(crate::i18n::tf("{size} × {size}", &[("size", &graphics.object_reflection_size.to_string())]))
                        .show_ui(ui, |ui| {
                            for size in bayleaf_render::OBJECT_REFLECTION_SIZES {
                                let text = crate::i18n::tf("{size} × {size}", &[("size", &size.to_string())]);
                                if ui.selectable_label(graphics.object_reflection_size == size, text).clicked() {
                                    graphics.object_reflection_size = size;
                                }
                            }
                        })
                        .response
                        .labelled_by(label)
                        .on_hover_text(tl("Pixels per side of each of the six pictures of each shiny object: larger is sharper and uses more graphics memory and time each time the scene changes"));
                });
            });
        });
}

/// What files brought into the project start with: each kind's import settings, as a file's own are
/// shown in the Inspector.
fn import_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings) {
    let import = &mut settings.import;
    theme::headed(t, "Images").about(tl("Each image, model and sound brought into the project starts with these; files already in it keep their own settings. To give a folder's files these settings, choose Apply Import Defaults on it in the Project panel.")).show(ui, |ui| {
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
}

/// How the editor shows this project.
fn preferences_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings) {
    theme::headed(t, "Project Panel")
        .about(tl("Show names without .bmaterial, .png and the like; the kind of each file still shows, and renaming keeps the extension."))
        .show(ui, |ui| {
            ui.checkbox(&mut settings.editor.hide_extensions, tl("Hide file extensions"));
        });
}

/// The project's Input Map: which `.binput` asset every script and Player Control read (an
/// object's own Input Map component comes first for it). Returns the asset to open for editing.
fn input_section(ui: &mut egui::Ui, t: &theme::Tokens, files: &[String], settings: &mut ProjectSettings) -> Option<String> {
    let mut edit = None;
    theme::headed(t, "Input")
        .about(format!(
            "{}\n\n{}",
            tl("An Input Map holds maps, each with its actions; one map is active at a time. Objects can carry their own with an Input Map component."),
            crate::hint::see_guide()
        ))
        .show(ui, |ui| {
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
                    // The project's Input Maps, searched in a popup; one dragged from the Project
                    // panel chooses it too.
                    let choice = crate::asset_picker::Choice {
                        current: &current,
                        files,
                        none: Some("None"),
                        no_files: "No .binput files yet: create one in the Project panel",
                    };
                    let width = (ui.available_width() - 1.0).max(16.0);
                    let (list, picked) = crate::asset_picker::pick(ui, "project input map", &choice, |path| files.iter().any(|f| f == path), width);
                    list.labelled_by(label);
                    if let Some(path) = picked {
                        settings.input.map = path;
                    }
                });
            });
            if settings.input.actions.is_some() {
                let old =
                    tl("This project's actions are still in its project file from an older version; open the project again to move them into an Input Map.");
                ui.add(egui::Label::new(egui::RichText::new(old).small().color(t.text)).wrap());
            }
        });
    edit
}

/// How the exported game shows itself: its window's icon.
fn game_section(ui: &mut egui::Ui, t: &theme::Tokens, images: &[String], settings: &mut ProjectSettings) {
    theme::headed(t, "Game")
        .about(tl("The exported game's window shows this image (a square PNG). File > Export Game writes the game into a folder of its own."))
        .show(ui, |ui| {
            crate::value_editor::row(ui, t, "Icon", |ui, label, width| {
                let current = settings.game.icon.clone();
                let pngs: Vec<String> = images.iter().filter(|f| f.to_ascii_lowercase().ends_with(".png")).cloned().collect();
                // The project's PNG images, searched in a popup; one dragged from the Project panel
                // chooses it too.
                let choice = crate::asset_picker::Choice {
                    current: &current,
                    files: &pngs,
                    none: Some("The engine's"),
                    no_files: "No PNG images in the project folder",
                };
                let png = |path: &str| path.to_ascii_lowercase().ends_with(".png");
                let (list, picked) = crate::asset_picker::pick(ui, "game icon", &choice, png, (width - 1.0).max(16.0));
                list.labelled_by(label);
                if let Some(path) = picked {
                    settings.game.icon = path;
                }
            });
        });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Scripts").about(format!("{}\n\n{}", tl("Each script then reads other objects and the game's values as the step began, apart from what scripts of its own object set; a script that must see them change in the same step can ask to run alone. Takes effect when play starts."), tl("A script whose call runs longer stops, with a message in the Console, so a loop that never ends cannot freeze the game. Raise it for heavy work done at once, such as making a level when the game starts. Native scripts have no limit. Takes effect when play starts."))).show(ui, |ui| {
        ui.checkbox(&mut settings.game.script_threads, tl("Scripts on several threads"))
            .on_hover_text(tl("Scripts of different objects run at once, in play mode and in the game"));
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
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Memory")
        .about(tl("How much of the images, models and sounds it has read the playing game keeps once nothing draws or plays them; above it, those used longest ago are let go and read again when next needed. 0 keeps everything. A file whose pack is unloaded is let go in any case. Takes effect when play starts."))
        .show(ui, |ui| {
            let budgets = &mut settings.game.memory;
            for (name, budget) in [("Images", &mut budgets.images), ("Models", &mut budgets.models), ("Sounds", &mut budgets.sounds)] {
                crate::value_editor::row(ui, t, name, |ui, label, _| {
                    ui.add(egui::DragValue::new(budget).range(0..=bayleaf_engine::project_cmds::MAX_BUDGET_MB).speed(4.0).suffix(tl(" MB")))
                        .labelled_by(label)
                        .on_hover_text(tl("Megabytes kept at most; 0 for no limit"));
                });
            }
        });
}

/// The project's sound groups, each in a card of its own: its name, the group it plays into, its
/// volume and mute, its effects and the group it ducks; and a button that adds one. Each control
/// is named after its group too ("Volume of Music"), as every card has the same rows.
fn sound_section(ui: &mut egui::Ui, t: &theme::Tokens, settings: &mut ProjectSettings) {
    use bayleaf_engine::sound_groups::MAX_GROUPS;
    let sound = &mut settings.sound;
    let names = sound.names();
    let mut removed = None;
    let mut renamed = None;
    theme::headed(t, "Sound Groups")
        .about(tl("Every sound plays into a group, and every group into Master. A game's settings change the groups' volumes while it plays, and the game keeps them for its next plays."))
        .show(ui, |ui| {
            for index in 0..sound.groups.len() {
                let snapshot = sound.clone();
                let group = &mut sound.groups[index];
                let master = index == 0;
                let name = group.name.clone();
                let named = |ui: &egui::Ui, response: &egui::Response, label: &str| {
                    let text = crate::i18n::tf("{label} of {group}", &[("label", tl(label)), ("group", &name)]);
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(text));
                };
                ui.push_id(("sound group", index), |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new(&name).strong()).id_salt("card").default_open(index < 4).show(ui, |ui| {
                        if !master {
                            crate::value_editor::row(ui, t, "Name", |ui, _, width| {
                                let key = ui.make_persistent_id("name draft");
                                let mut draft = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| name.clone());
                                let field = ui.add_sized([width, ROW_HEIGHT - 4.0], egui::TextEdit::singleline(&mut draft));
                                named(ui, &field, "Name");
                                if field.lost_focus() {
                                    let draft = draft.trim().to_owned();
                                    if !draft.is_empty() && draft != name {
                                        renamed = Some((name.clone(), draft));
                                    }
                                    ui.data_mut(|d| d.remove::<String>(key));
                                } else if field.has_focus() {
                                    ui.data_mut(|d| d.insert_temp(key, draft));
                                }
                            });
                            crate::value_editor::row(ui, t, "Plays Into", |ui, _, width| {
                                let combo = craft_ui::ComboBox::from_id_salt("parent")
                                    .width((width - 1.0).max(16.0))
                                    .selected_text(group.parent.clone())
                                    .show_ui(ui, |ui| {
                                        // Not itself, nor a group inside it: that would play into itself.
                                        for other in names.iter().filter(|n| !snapshot.is_within(n, &name)) {
                                            if ui.selectable_label(group.parent == *other, other).clicked() {
                                                group.parent.clone_from(other);
                                            }
                                        }
                                    })
                                    .response;
                                named(ui, &combo, "Plays Into");
                            });
                        }
                        crate::value_editor::row(ui, t, "Volume", |ui, _, _| {
                            let slider = ui.add(egui::Slider::new(&mut group.volume, 0.0..=1.0).max_decimals(2));
                            named(ui, &slider, "Volume");
                        });
                        let muted = ui.checkbox(&mut group.muted, tl("Muted")).on_hover_text(tl("Silences the group and every group in it"));
                        named(ui, &muted, "Muted");
                        let filters = [
                            (&mut group.low_pass, ["Low-Pass", "Low-Pass Cutoff"], "Lets only sounds below the cutoff through, as heard through a wall"),
                            (&mut group.high_pass, ["High-Pass", "High-Pass Cutoff"], "Lets only sounds above the cutoff through, as heard through a small speaker"),
                        ];
                        for (filter, [label, cutoff], hint) in filters {
                            let on = ui.checkbox(&mut filter.on, tl(label)).on_hover_text(tl(hint));
                            named(ui, &on, label);
                            ui.add_enabled_ui(filter.on, |ui| {
                                crate::value_editor::row(ui, t, cutoff, |ui, _, _| {
                                    let slider = ui.add(egui::Slider::new(&mut filter.cutoff, 20.0..=20_000.0).logarithmic(true).suffix(tl(" Hz")).max_decimals(0));
                                    named(ui, &slider, cutoff);
                                });
                            });
                        }
                        let echo = ui.checkbox(&mut group.echo.on, tl("Echo")).on_hover_text(tl("Repeats the group's sound after a delay, quieter each time"));
                        named(ui, &echo, "Echo");
                        ui.add_enabled_ui(group.echo.on, |ui| {
                            let rows = [
                                (&mut group.echo.delay, "Echo Delay", 0.01..=2.0, " s", "How long until each repeat"),
                                (&mut group.echo.feedback, "Echo Feedback", 0.0..=0.9, "", "How much of each repeat comes back again"),
                                (&mut group.echo.mix, "Echo Mix", 0.0..=1.0, "", "How loud the repeats are"),
                            ];
                            for (value, label, range, suffix, hint) in rows {
                                crate::value_editor::row(ui, t, label, |ui, _, _| {
                                    let slider = ui.add(egui::Slider::new(value, range).suffix(tl(suffix)).max_decimals(2)).on_hover_text(tl(hint));
                                    named(ui, &slider, label);
                                });
                            }
                        });
                        if !master {
                            crate::value_editor::row(ui, t, "Ducks", |ui, _, width| {
                                let shown = group.duck.as_ref().map_or_else(|| tl("None").to_owned(), |d| d.group.clone());
                                let combo = craft_ui::ComboBox::from_id_salt("ducks")
                                    .width((width - 1.0).max(16.0))
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(group.duck.is_none(), tl("None")).clicked() {
                                            group.duck = None;
                                        }
                                        for other in names.iter().filter(|n| **n != name) {
                                            let on = group.duck.as_ref().is_some_and(|d| d.group == *other);
                                            if ui.selectable_label(on, other).clicked() {
                                                let mut duck = group.duck.clone().unwrap_or_default();
                                                duck.group.clone_from(other);
                                                group.duck = Some(duck);
                                            }
                                        }
                                    })
                                    .response
                                    .on_hover_text(tl("Lowers that group while this one has sounds playing, as voices lower the music"));
                                named(ui, &combo, "Ducks");
                            });
                            if let Some(duck) = &mut group.duck {
                                let most = bayleaf_engine::sound_groups::MAX_DUCK_SECONDS;
                                let rows = [
                                    (&mut duck.amount, "Duck Amount", 0.0..=1.0, "", "How much lower: 1 silences it"),
                                    (&mut duck.attack, "Duck Attack", 0.0..=most, " s", "How fast it goes down"),
                                    (&mut duck.release, "Duck Release", 0.0..=most, " s", "How fast it comes back"),
                                ];
                                for (value, label, range, suffix, hint) in rows {
                                    crate::value_editor::row(ui, t, label, |ui, _, _| {
                                        let slider = ui.add(egui::Slider::new(value, range).suffix(tl(suffix)).max_decimals(2)).on_hover_text(tl(hint));
                                        named(ui, &slider, label);
                                    });
                                }
                            }
                            let remove = ui.button(tl("Remove Group")).on_hover_text(tl("Groups in it play into the group it plays into"));
                            named(ui, &remove, "Remove Group");
                            if remove.clicked() {
                                removed = Some(name.clone());
                            }
                        }
                    });
                });
            }
            if sound.groups.len() < MAX_GROUPS && ui.button(tl("Add Group")).clicked() {
                // A name no group has; renamed in its card.
                if let Some(name) = (1..=MAX_GROUPS + 1).map(|n| format!("Group {n}")).find(|n| sound.group(n).is_none()) {
                    sound.add(&name, bayleaf_engine::sound_groups::MASTER).ok();
                }
            }
        });
    if let Some(name) = removed {
        sound.remove(&name).ok();
    }
    if let Some((from, to)) = renamed {
        sound.rename(&from, &to).ok();
    }
}

/// Reads the settings again the next time the panel shows, after something else changed them.
pub(crate) fn forget(editor: &mut Editor) {
    editor.project_settings.settings = None;
}
