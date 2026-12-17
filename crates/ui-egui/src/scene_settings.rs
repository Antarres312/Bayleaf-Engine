//! The scene's own settings in the Inspector (its lighting asset, through `scene.settings.set`),
//! and the editor for a lighting asset (`lighting.set`), shown when its file is selected.

use bayleaf_engine::scene::lighting::Lighting;
use serde_json::json;

use crate::Editor;
use crate::drag_wrap::WrapDrag;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};
use crate::value_editor::row;

/// The scene's settings: which lighting asset lights it, with buttons to edit it or make a new one.
pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    let current = editor.session.scene().settings().lighting.clone();
    let files = editor.project.lighting_files();
    let base = editor.session.script_dir();
    let mut chosen: Option<String> = None;
    let mut edit = false;
    let mut make = false;
    let post_current = editor.session.scene().settings().post_processing.clone();
    let post_files = editor.project.post_files();
    let (mut post_chosen, mut post_edit, mut post_make) = (None, false, false);
    crate::packs_view::refresh(editor);
    let project_packs: Vec<String> = editor.packs.packs.list.iter().map(|p| p.name.clone()).collect();
    let scene_packs = editor.session.scene().settings().packs.clone();
    let mut packs_chosen: Option<Vec<String>> = None;
    theme::headed(t, "Scene Settings")
        .about(tl("Lighting: the sky, the light around everything, fog and a sun for scenes without one. Scenes that name the same lighting file share it."))
        .show(ui, |ui| {
            row(ui, t, "Lighting", |ui, label, width| {
                ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if current.is_empty() {
                        let button = ui.button(tl("New")).on_hover_text(tl("Make a lighting asset beside the scene and use it"));
                        ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tl("New lighting")));
                        make = button.clicked();
                    } else {
                        let button = ui.button(tl("Edit")).on_hover_text(tl("Show it in the Inspector to change it"));
                        ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tl("Edit lighting")));
                        edit = button.clicked();
                    }
                    // The project's lighting assets, searched in a popup; one dragged from the
                    // Project panel chooses it too.
                    let choice = crate::asset_picker::Choice {
                        current: &current,
                        files: &files,
                        none: Some("The engine's"),
                        no_files: "No lighting assets yet: New makes one",
                    };
                    let width = (ui.available_width() - 1.0).max(16.0);
                    let (list, picked) = crate::asset_picker::pick(ui, "scene lighting", &choice, |path| path.ends_with(".blight"), width);
                    list.labelled_by(label);
                    if picked.is_some() {
                        chosen = picked;
                    }
                });
            });
            post_row(ui, t, &post_current, &post_files, &mut post_chosen, &mut post_edit, &mut post_make);
            packs_chosen = packs_row(ui, t, &project_packs, &scene_packs);
            if !current.is_empty() && !base.join(&current).is_file() {
                ui.label(
                    egui::RichText::new(tf("Warning: {file} is not there, so the scene shows the engine's light.", &[("file", &current)])).color(t.warning),
                );
            }
        });
    if let Some(lighting) = chosen {
        editor.dispatch("scene.settings.set", &json!({ "lighting": lighting }), None);
    }
    if let Some(packs) = packs_chosen {
        editor.dispatch("scene.settings.set", &json!({ "packs": packs }), None);
    }
    if let Some(post) = post_chosen {
        editor.dispatch("scene.settings.set", &json!({ "postProcessing": post }), None);
    }
    if post_edit {
        editor.inspect_file(base.join(&post_current));
    }
    if post_make {
        new_post(editor);
    }
    if edit {
        editor.inspect_file(base.join(&current));
    }
    if make {
        new_lighting(editor);
    }
}

/// The packs the scene needs, one switch for each pack the project names (and one for a pack the
/// scene lists that the project no longer names, to take it off); returns the new list when one is
/// switched.
fn packs_row(ui: &mut egui::Ui, t: &theme::Tokens, project: &[String], listed: &[String]) -> Option<Vec<String>> {
    let unknown = listed.iter().filter(|p| !project.contains(p));
    let shown: Vec<String> = project.iter().cloned().chain(unknown.cloned()).collect();
    if shown.is_empty() {
        return None;
    }
    let mut chosen = None;
    row(ui, t, "Packs", |ui, label, _| {
        ui.horizontal_wrapped(|ui| {
            for pack in &shown {
                let mut on = listed.contains(pack);
                let response = ui.checkbox(&mut on, pack.as_str()).labelled_by(label).on_hover_text(tl("Loading the scene loads the packs it needs first"));
                ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(tf("{pack}, a pack the scene needs", &[("pack", pack)])));
                if response.changed() {
                    let mut list: Vec<String> = listed.iter().filter(|p| *p != pack).cloned().collect();
                    if on {
                        list.push(pack.clone());
                    }
                    chosen = Some(list);
                }
                if !project.contains(pack) {
                    ui.label(egui::RichText::new(tl("(not named by the project)")).small().color(t.warning));
                }
            }
        });
    });
    chosen
}

/// Makes a lighting asset beside the scene (or in the project folder) and lets the scene use it.
fn new_lighting(editor: &mut Editor) {
    let base = editor.session.script_dir();
    let scene = editor.session.scene_path().map(std::path::Path::to_path_buf);
    let folder = scene.as_ref().and_then(|p| p.parent()).map_or_else(|| base.clone(), std::path::Path::to_path_buf);
    let stem = scene.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "Scene".to_owned(), |s| s.to_string_lossy().into_owned());
    let name = (1..)
        .map(|n| if n == 1 { format!("{stem} lighting") } else { format!("{stem} lighting {n}") })
        .find(|name| !folder.join(format!("{name}.blight")).exists())
        .unwrap_or_else(|| format!("{stem} lighting"));
    let Some(made) = editor.dispatch("asset.create", &json!({ "kind": "lighting", "folder": folder, "name": name }), None) else { return };
    let path = std::path::PathBuf::from(made["path"].as_str().unwrap_or_default());
    let relative = path.strip_prefix(&base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
    editor.dispatch("scene.settings.set", &json!({ "lighting": relative }), None);
    editor.project.rescan_soon();
}

/// Fields for every value of a lighting asset; `images` are the project's, for its sky image.
/// Returns true when one changed.
pub(crate) fn lighting_editor(ui: &mut egui::Ui, lighting: &mut Lighting, images: &[String]) -> bool {
    let t = theme::tokens(ui);
    let mut changed = false;
    let color = |ui: &mut egui::Ui, label: egui::Id, value: &mut [f32; 3]| ui.color_edit_button_rgb(value).labelled_by(label).changed();
    let number = |ui: &mut egui::Ui, label: egui::Id, width: f32, value: &mut f32, range: std::ops::RangeInclusive<f32>, speed: f64| {
        ui.add_sized([width, ROW_HEIGHT], egui::DragValue::new(value).range(range).speed(speed).max_decimals(2)).wrap_drag().labelled_by(label).changed()
    };
    theme::headed(t, "Sky").show(ui, |ui| {
        changed |= row(ui, t, "Sky Color", |ui, label, _| color(ui, label, &mut lighting.sky_color));
        changed |= row(ui, t, "Horizon Color", |ui, label, _| color(ui, label, &mut lighting.horizon_color));
        changed |= row(ui, t, "Ground Color", |ui, label, _| color(ui, label, &mut lighting.ground_color));
        changed |= row(ui, t, "Ambient", |ui, label, width| number(ui, label, width, &mut lighting.ambient, 0.0..=4.0, 0.01));
        changed |= row(ui, t, "Show Sky", |ui, label, _| ui.checkbox(&mut lighting.show_sky, "").labelled_by(label).changed());
        changed |= row(ui, t, "Fog Distance", |ui, label, width| number(ui, label, width, &mut lighting.fog_distance, 0.0..=100_000.0, 0.5));
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Sky Image").about(tl("A panorama of everything around (2 by 1): drawn as the sky, it lights shapes from all around and is what they reflect, in place of the colours above. An OpenEXR image keeps light brighter than 1.")).show(ui, |ui| {
        changed |= row(ui, t, "Image", |ui, label, width| {
            let fits = |path: &str| {
                let path = path.to_ascii_lowercase();
                bayleaf_engine::scene::lighting::SKY_IMAGE_EXTENSIONS.iter().any(|e| path.ends_with(&format!(".{e}")))
            };
            let (response, picked) = crate::value_editor::file_combo(ui, "sky image", &lighting.sky_image, images, fits, width);
            response.labelled_by(label);
            let picked_any = picked.is_some();
            if let Some(path) = picked {
                lighting.sky_image = path;
            }
            picked_any
        });
        changed |= row(ui, t, "Turn", |ui, label, width| {
            ui.add_sized([width, ROW_HEIGHT], egui::DragValue::new(&mut lighting.sky_turn).range(-360.0..=360.0).speed(0.5).suffix("°").max_decimals(1))
                .wrap_drag()
                .labelled_by(label)
                .changed()
        });
        changed |= row(ui, t, "Strength", |ui, label, width| number(ui, label, width, &mut lighting.sky_strength, 0.0..=100.0, 0.01));
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Sun").about(tl("Lights scenes that have no Directional Light of their own.")).show(ui, |ui| {
        changed |= row(ui, t, "Sun", |ui, label, _| ui.checkbox(&mut lighting.sun.enabled, "").labelled_by(label).changed());
        changed |= row(ui, t, "Rotation", |ui, label, width| {
            let mut any = false;
            ui.horizontal(|ui| {
                for value in &mut lighting.sun.rotation {
                    any |= ui
                        .add_sized([(width / 3.0 - 4.0).max(30.0), ROW_HEIGHT], egui::DragValue::new(value).speed(0.5).suffix("°").max_decimals(1))
                        .wrap_drag()
                        .labelled_by(label)
                        .changed();
                }
            });
            any
        });
        changed |= row(ui, t, "Color", |ui, label, _| color(ui, label, &mut lighting.sun.color));
        changed |= row(ui, t, "Intensity", |ui, label, width| number(ui, label, width, &mut lighting.sun.intensity, 0.0..=100.0, 0.05));
        changed |= row(ui, t, "Shadows", |ui, label, _| ui.checkbox(&mut lighting.sun.shadows, "").labelled_by(label).changed());
    });
    changed
}

/// The scene's post-processing: which asset, with Edit or New beside it.
fn post_row(ui: &mut egui::Ui, t: &theme::Tokens, current: &str, files: &[String], chosen: &mut Option<String>, edit: &mut bool, make: &mut bool) {
    row(ui, t, "Post-processing", |ui, label, width| {
        ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if current.is_empty() {
                let button = ui.button(tl("New")).on_hover_text(tl("Make a post-processing asset beside the scene and use it"));
                ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tl("New post-processing")));
                *make = button.clicked();
            } else {
                let button = ui.button(tl("Edit")).on_hover_text(tl("Show it in the Inspector to change it"));
                ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tl("Edit post-processing")));
                *edit = button.clicked();
            }
            // The project's post-processing assets, searched in a popup; one dragged from the
            // Project panel chooses it too.
            let choice = crate::asset_picker::Choice { current, files, none: Some("None"), no_files: "No post-processing assets yet: New makes one" };
            let width = (ui.available_width() - 1.0).max(16.0);
            let (list, picked) = crate::asset_picker::pick(ui, "scene post-processing", &choice, |path| path.ends_with(".bpost"), width);
            list.labelled_by(label);
            if picked.is_some() {
                *chosen = picked;
            }
        });
    });
}

/// Makes a post-processing asset beside the scene (or in the project folder) and lets the scene use it.
fn new_post(editor: &mut Editor) {
    let base = editor.session.script_dir();
    let scene = editor.session.scene_path().map(std::path::Path::to_path_buf);
    let folder = scene.as_ref().and_then(|p| p.parent()).map_or_else(|| base.clone(), std::path::Path::to_path_buf);
    let stem = scene.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "Scene".to_owned(), |s| s.to_string_lossy().into_owned());
    let name = (1..)
        .map(|n| if n == 1 { format!("{stem} post") } else { format!("{stem} post {n}") })
        .find(|name| !folder.join(format!("{name}.bpost")).exists())
        .unwrap_or_else(|| format!("{stem} post"));
    let Some(made) = editor.dispatch("asset.create", &json!({ "kind": "postProcessing", "folder": folder, "name": name }), None) else { return };
    let path = std::path::PathBuf::from(made["path"].as_str().unwrap_or_default());
    let relative = path.strip_prefix(&base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
    editor.dispatch("scene.settings.set", &json!({ "postProcessing": relative }), None);
    editor.project.rescan_soon();
}

/// Fields for every effect of a post-processing asset, each in its own section with its switch.
/// Returns true when one changed.
/// Edits a post-processing asset; `make_lookup` is set when the neutral lookup image is asked for.
pub(crate) fn post_editor(ui: &mut egui::Ui, post: &mut bayleaf_engine::scene::post::PostProcessing, images: &[String], make_lookup: &mut bool) -> bool {
    let t = theme::tokens(ui);
    let mut changed = false;
    let number = |ui: &mut egui::Ui, label: egui::Id, width: f32, value: &mut f32, range: std::ops::RangeInclusive<f32>, speed: f64| {
        ui.add_sized([width, ROW_HEIGHT], egui::DragValue::new(value).range(range).speed(speed).max_decimals(2)).wrap_drag().labelled_by(label).changed()
    };
    let switch = |ui: &mut egui::Ui, on: &mut bool| row(ui, t, "On", |ui, label, _| ui.checkbox(on, "").labelled_by(label).changed());
    theme::headed(t, "Tone Mapping").about(tl("Brightness, then a filmic curve onto the screen, so bright light keeps its colour instead of clipping.")).show(
        ui,
        |ui| {
            changed |= switch(ui, &mut post.tone_mapping.enabled);
            changed |= row(ui, t, "Exposure", |ui, label, width| number(ui, label, width, &mut post.tone_mapping.exposure, 0.0..=16.0, 0.02));
        },
    );
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Bloom").show(ui, |ui| {
        changed |= switch(ui, &mut post.bloom.enabled);
        changed |= row(ui, t, "Strength", |ui, label, width| number(ui, label, width, &mut post.bloom.strength, 0.0..=4.0, 0.01));
        changed |= row(ui, t, "Threshold", |ui, label, width| number(ui, label, width, &mut post.bloom.threshold, 0.0..=16.0, 0.02));
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Color Adjustment")
        .about(tl("A lookup image maps each colour to another: recolour the neutral one in an image editor and the picture follows."))
        .show(ui, |ui| {
            changed |= switch(ui, &mut post.color.enabled);
            changed |= row(ui, t, "Contrast", |ui, label, width| number(ui, label, width, &mut post.color.contrast, 0.0..=2.0, 0.01));
            changed |= row(ui, t, "Saturation", |ui, label, width| number(ui, label, width, &mut post.color.saturation, 0.0..=2.0, 0.01));
            changed |= row(ui, t, "Lookup Image", |ui, label, width| {
                // The project's images, searched in a popup; one dragged from the Project panel
                // chooses it too.
                let is_image = |path: &str| {
                    std::path::Path::new(path)
                        .extension()
                        .is_some_and(|e| bayleaf_engine::render::assets::IMAGE_EXTENSIONS.contains(&e.to_string_lossy().to_ascii_lowercase().as_str()))
                };
                let choice = crate::asset_picker::Choice {
                    current: &post.color.lookup,
                    files: images,
                    none: Some("None"),
                    no_files: "No images in the project: Make Neutral Lookup writes one.",
                };
                let (response, picked) = crate::asset_picker::pick(ui, "post lookup image", &choice, is_image, width);
                response.labelled_by(label);
                let changed = picked.is_some();
                if let Some(path) = picked {
                    post.color.lookup = path;
                }
                changed
            });
            changed |= row(ui, t, "Lookup Strength", |ui, label, width| number(ui, label, width, &mut post.color.lookup_strength, 0.0..=1.0, 0.01));
            if ui.button(tl("Make Neutral Lookup")).on_hover_text(tl("Writes a lookup image that changes no colour, beside this file, and uses it")).clicked() {
                *make_lookup = true;
            }
        });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Vignette").show(ui, |ui| {
        changed |= switch(ui, &mut post.vignette.enabled);
        changed |= row(ui, t, "Strength", |ui, label, width| number(ui, label, width, &mut post.vignette.strength, 0.0..=1.0, 0.01));
        changed |= row(ui, t, "Smoothness", |ui, label, width| number(ui, label, width, &mut post.vignette.smoothness, 0.0..=1.0, 0.01));
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Depth Fog").show(ui, |ui| {
        changed |= switch(ui, &mut post.depth_fog.enabled);
        changed |= row(ui, t, "Color", |ui, label, _| ui.color_edit_button_rgb(&mut post.depth_fog.color).labelled_by(label).changed());
        changed |= row(ui, t, "Start", |ui, label, width| number(ui, label, width, &mut post.depth_fog.start, 0.0..=1_000_000.0, 0.5));
        changed |= row(ui, t, "End", |ui, label, width| number(ui, label, width, &mut post.depth_fog.end, 0.0..=1_000_000.0, 0.5));
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Screen Reflections")
        .about(tl("Smooth surfaces reflect what the picture shows. Where a reflection leaves the picture, they keep a Reflection Volume's or the sky's. Each picture draws the scene's solid shapes once more."))
        .show(ui, |ui| {
            changed |= switch(ui, &mut post.reflections.enabled);
            changed |= row(ui, t, "Intensity", |ui, label, width| number(ui, label, width, &mut post.reflections.intensity, 0.0..=1.0, 0.01));
            changed |= row(ui, t, "Max Distance", |ui, label, width| number(ui, label, width, &mut post.reflections.max_distance, 0.1..=1000.0, 0.1));
            changed |= row(ui, t, "Quality", |ui, label, width| {
                let steps = bayleaf_engine::scene::post::REFLECTION_STEPS;
                ui.add_sized([width, ROW_HEIGHT], egui::DragValue::new(&mut post.reflections.steps).range(steps).speed(0.5).suffix(tl(" steps")))
                    .wrap_drag()
                    .labelled_by(label)
                    .on_hover_text(tl("Steps along each reflected ray: more find thinner shapes and cost more"))
                    .changed()
            });
        });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Ambient Occlusion").about(tl("Creases and corners go darker, worked out from depth.")).show(ui, |ui| {
        changed |= switch(ui, &mut post.occlusion.enabled);
        changed |= row(ui, t, "Strength", |ui, label, width| number(ui, label, width, &mut post.occlusion.strength, 0.0..=1.0, 0.01));
        changed |= row(ui, t, "Radius", |ui, label, width| number(ui, label, width, &mut post.occlusion.radius, 0.01..=10.0, 0.01));
    });
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Antialiasing")
        .about(tl("Smooths the jagged edges the scene's own multisampling leaves (Project Settings > Graphics > Antialiasing)."))
        .show(ui, |ui| {
            changed |= row(ui, t, "Smooth Edges", |ui, label, width| {
                use bayleaf_engine::scene::post::Antialiasing;
                let choices = [
                    (Antialiasing::Off, "Off", "Only the scene's own multisampling, if it is on"),
                    (Antialiasing::Fast, "Neighbor Blend", "Blends a pixel with its neighbors where they differ sharply: the quickest, a little soft"),
                    (Antialiasing::Fine, "Edge Following", "Follows each edge's direction, sub-pixel steps and thin lines too: smoother, a little slower"),
                ];
                let (shown, shown_hint) =
                    choices.iter().find(|(choice, ..)| *choice == post.antialiasing).map_or(("Off", ""), |(_, label, hint)| (*label, *hint));
                let mut picked = false;
                craft_ui::ComboBox::from_id_salt("post antialiasing")
                    .width((width - 1.0).max(16.0))
                    .selected_text(tl(shown))
                    .show_ui(ui, |ui| {
                        for (choice, label, hint) in choices {
                            picked |= ui.selectable_value(&mut post.antialiasing, choice, tl(label)).on_hover_text(tl(hint)).changed();
                        }
                    })
                    .response
                    .labelled_by(label)
                    .on_hover_text(tl(shown_hint));
                picked
            });
        });
    changed
}
