//! Inspector panel: the selected object's name and its components as cards, edited in place.
//! Each script on the object is its own card, named after its module, with the properties the
//! script declares. Its width comes from the dock; nothing inside sets it.

use crate::i18n::tl;
use bayleaf_engine::scene::components::{DeclaredProperty, PropertyValue, SceneComponent, ScriptRef, Scripts};
use bayleaf_engine::scene::inspector::{InspectorItem, PropertyLayout};
use serde_json::{Value, json};

use crate::theme::{self, ROW_HEIGHT};
use crate::{Editor, project, value_editor};

enum Pending {
    Set {
        component: &'static str,
        value: Value,
    },
    Add(&'static str),
    Remove(&'static str),
    /// Back to the defaults (or a prefab copy's file): a component, or one script of the list.
    Reset {
        component: &'static str,
        script: Option<usize>,
    },
    AddScript(String),
    RemoveScript(usize),
    ScriptProperty {
        index: usize,
        name: String,
        value: Option<PropertyValue>,
    },
    /// A prefab command (`scene.prefab.apply` or `scene.prefab.revert`) for this object.
    Prefab(&'static str),
    /// Edit the prefab this object is a copy of, on its own.
    OpenPrefab(String),
    /// A script's button: send this object the message while the game plays.
    Message(String),
    /// A plugin card's button: run the plugin's command with these params.
    PluginCommand(String, Value),
    /// A plugin card's list names an object: select it.
    Select(bayleaf_core::StableId),
    /// Open a script to change it: a visual script in its graph tab, a Rust script's source in the
    /// code editor.
    EditScript(std::path::PathBuf),
    /// An animation preview command (`animation.preview` or `animation.preview.stop`) for this object,
    /// with its params but the id.
    Preview(&'static str, Value),
    /// Switch the object on or off (its Active switch), read out in the status bar.
    SetActive(bool),
    /// A command run as given.
    Command(&'static str, Value),
    /// A command run as given, a step of a drag: the steps of one drag undo together.
    Drag(&'static str, Value),
    /// A command of the Spline card, read out on the card once it has run.
    Spline(crate::spline_tool::CardAsk),
    /// A Terrain or Scatter card's button: its command, and what to read out when it has run.
    Brush(crate::terrain_brush::Ask),
}

/// One script card's data, gathered before drawing.
struct ScriptCard {
    script: ScriptRef,
    /// Declared properties with their defaults, or why they could not be read.
    declared: Result<Vec<DeclaredProperty>, String>,
    /// How the script lays its properties out (empty: one row each).
    layout: Vec<InspectorItem>,
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    // Nodes selected in the Graph panel since an object or a file was.
    if crate::node_inspector::show(editor, ui) {
        return;
    }
    if editor.selected.is_some() {
        editor.inspected_file = None;
    } else if editor.inspected_file.is_some() {
        crate::file_inspector::show(editor, ui);
        return;
    } else if !editor.scene_selected && editor.project.selection_count() > 1 {
        // Several files selected in the Project panel: how many, not one file's card.
        crate::project::selection_summary(editor, ui);
        return;
    }
    let t = theme::tokens(ui);
    let Some(id) = editor.selected else {
        if editor.scene_selected {
            // An unsaved scene: its settings, and a word on its file.
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tl("Untitled scene")).heading());
                    crate::hint::info(ui, tl("Untitled scene"), tl("Save the scene to see what its file holds here."));
                });
                ui.add_space(theme::SECTION_GAP);
                crate::scene_settings::show(editor, ui);
            });
        } else {
            empty_state(ui, "Nothing selected", "Select an object in the hierarchy or click it in the scene view.");
        }
        return;
    };
    let Ok(components) = editor.session.scene().components(id) else {
        empty_state(ui, "Object not found", "The selected object no longer exists.");
        return;
    };
    let selected_count = editor.selection().len();
    let kinds = editor.session.scene().registry().kinds().to_vec();
    let script_dir = editor.session.script_dir();
    let scripts: Vec<ScriptRef> = editor.session.scene().get::<Scripts>(id).map(|s| s.0.clone()).unwrap_or_default();
    // The scene's objects by name, for object properties.
    let objects: Vec<(bayleaf_core::StableId, String)> = {
        let scene = editor.session.scene();
        scene.world_matrices().into_iter().map(|(o, _)| (o, scene.name(o).unwrap_or_default().to_owned())).filter(|(_, n)| !n.is_empty()).collect()
    };
    // The project's files a file property may name: prefabs, sounds, materials and data files.
    let files: Vec<String> =
        [editor.project.prefab_files(), editor.project.sound_files(), editor.project.material_files(), editor.project.data_files()].concat();
    let cards: Vec<ScriptCard> = scripts
        .into_iter()
        .map(|script| {
            let path = script_dir.join(&script.module);
            // A property that takes its choices from an enum offers the enum's names.
            let mut layout = editor.script_info.layout(&path);
            editor.enums.fill(&script_dir, &mut layout);
            ScriptCard { declared: editor.script_info.properties(&path), layout, script }
        })
        .collect();
    let playing = editor.session.is_playing();
    // Every script of the project, with the menu path it gives itself (read once per file change).
    let script_menus: Vec<(String, Option<String>)> =
        editor.project.script_files().into_iter().map(|module| (module.clone(), editor.script_info.menu(&script_dir.join(&module)))).collect();
    let file_fields = file_fields(editor, id, &script_dir);
    let player_problems = player_problems(ui, editor, id);
    // The project's sound groups, which Audio Sources and Sound Areas pick from.
    let sound_groups = crate::project_settings::current(editor).sound.names();
    // A Bend Along Spline cut short at its vertex limit says so on its card.
    let bend_note = bayleaf_engine::spline_cmds::bend_note(&editor.session, id);
    // A shiny mesh the Scene view drew without pictures of its own says why on its card.
    let reflection_left_out = editor.scene_view.reflections_left_out.iter().find(|(object, _)| *object == id).map(|(_, why)| *why);
    // A mesh drawing a model by its own material may turn that material into a graph to edit.
    let model_material = editor.session.scene().get::<bayleaf_engine::scene::components::Mesh>(id).cloned().is_some_and(|mesh| {
        mesh.material.is_empty()
            && !mesh.model.is_empty()
            && editor
                .scene_view
                .assets
                .model_node(&script_dir.join(&mesh.model), &mesh.node)
                .is_ok_and(|model| model.parts.iter().any(|p| p.material.is_some()))
    });
    // The morph targets of the mesh's model, each with the file's weight.
    let model_morphs: Vec<(String, f32)> = editor
        .session
        .scene()
        .get::<bayleaf_engine::scene::components::Mesh>(id)
        .filter(|mesh| !mesh.model.is_empty())
        .and_then(|mesh| editor.scene_view.assets.model_node(&script_dir.join(&mesh.model), &mesh.node).ok())
        .map(|model| model.morphs.iter().zip(&model.morph_weights).map(|(m, w)| (m.name.clone(), *w)).collect())
        .unwrap_or_default();
    // The properties of a mesh's material, which the mesh may set for itself, and the project's
    // images an image property may take.
    let material_properties: Vec<bayleaf_render::material::MaterialProperty> = editor
        .session
        .scene()
        .get::<bayleaf_engine::scene::components::Mesh>(id)
        .filter(|mesh| !mesh.material.is_empty())
        .and_then(|mesh| bayleaf_engine::material_props::material_at(&editor.session, &mesh.material).ok())
        .map(|material| material.properties.clone())
        .unwrap_or_default();
    let property_images =
        if material_properties.iter().any(|p| p.ty == bayleaf_engine::graph::VariableType::Image) { editor.project.image_files() } else { Vec::new() };
    // Whether Transform's Scale keeps its proportions; the editor remembers it.
    let mut link_scale = editor.personalization.link_scale;
    let preview = preview_of(editor, id, &script_dir);
    let tree_values = tree_values(editor, id);
    let bone_limits = bone_limits(editor, id);
    // A Sprite Animation's clips, and its sheet's tiles.
    let sprite_animation = editor.session.scene().get::<bayleaf_engine::scene::components::SpriteAnimation>(id).cloned().map(|animation| {
        let sheet = (!animation.sheet.is_empty()).then(|| editor.tiles.get(ui.ctx(), &script_dir, &animation.sheet));
        (animation, sheet)
    });
    let mut clip_editing = editor.sprite_clips.clone();
    // A tile map's palette and brush.
    let mut tile_card = editor.session.scene().get::<bayleaf_engine::scene::components::TileMap>(id).cloned().map(|map| {
        let shown = (!map.tile_set.is_empty()).then(|| editor.tiles.get(ui.ctx(), &script_dir, &map.tile_set));
        crate::tile_palette::MapCard { id, map, shown, brush: editor.tiles.brush.clone(), said: editor.tiles.said.clone(), ended: false }
    });
    // A Terrain's and a Scatter's brush, whose keyboard dabs go to the object's middle.
    let scene = editor.session.scene();
    let middle = scene.world_matrix(id).map_or([0.0; 3], |world| world.w_axis.truncate().to_array());
    let mut terrain_card = scene.get::<bayleaf_engine::scene::terrain::Terrain>(id).cloned().map(|terrain| crate::terrain_brush::TerrainCard {
        id,
        terrain,
        brush: editor.terrain_brush.clone(),
        middle,
        // The pictures heights can be imported from.
        pictures: editor.project.image_files().into_iter().filter(|f| f.to_ascii_lowercase().ends_with(".png")).collect(),
    });
    let mut scatter_card = scene.get::<bayleaf_engine::scene::terrain::Scatter>(id).cloned().map(|scatter| crate::terrain_brush::ScatterCard {
        id,
        scatter,
        brush: editor.terrain_brush.clone(),
        middle,
    });
    // A Spline's chosen point, shared with the Scene view's Edit Spline tool.
    let mut spline_card = scene.get::<bayleaf_engine::scene::spline::Spline>(id).filter(|_| crate::spline_tool::module_on(editor)).map(|spline| {
        let count = spline.points.len();
        let chosen = editor.spline.chosen(id, count);
        let point = chosen.or(count.checked_sub(1)).and_then(|i| spline.points.get(i)).copied();
        crate::spline_tool::SplineCard { id, count, chosen, said: editor.spline.said.clone(), point, ended: false }
    });
    // While a keyframe animation records and this object is one of its prefab's parts, each field
    // it can key offers to add its track.
    let recorded_part = editor
        .session
        .timeline()
        .filter(|doc| doc.recording && !editor.session.is_playing())
        .and_then(|_| editor.session.timeline_prefab_objects().into_iter().find(|(_, object, _)| *object == Some(id)).map(|(part, _, _)| part));
    // The layer the object is on, and the project's named layers to choose from.
    let layer = bayleaf_engine::scene::components::Layer::of(editor.session.scene(), id);
    let layers = crate::project_settings::current(editor).layers.named();
    // Its own Active switch, and whether it is on in the world (an object above it may be off).
    let (active, active_in_world) = (editor.session.scene().is_active_self(id), editor.session.scene().is_active(id));
    let mut open_material: Option<std::path::PathBuf> = None;
    let mut pending = None;
    let mut gesture_ended = false;
    // The project's plugins' components: on this object, and those Add Component offers; and what
    // the cards their plugins describe show (`crate::plugin_parts`).
    let described = crate::plugin_parts::cards_shown(editor, id, &components, ui.input(|i| i.time));
    let (part_objects, part_files) =
        if described.is_empty() { Default::default() } else { (crate::plugin_parts::scene_objects(editor), editor.project.all_files()) };
    let part_choices = crate::plugin_parts::Choices { objects: &part_objects, files: &part_files, selected: Some(id) };
    let plugin_cards = plugin_cards(&editor.session, &components);
    // The project's files, for the plugin components' file fields, and the graph one's Edit opened.
    let plugin_files = if plugin_cards.is_empty() { Vec::new() } else { editor.project.all_files() };
    let mut plugin_opened: Option<String> = None;
    let plugin_menu = plugin_menu(&editor.session, &components, &kinds);
    // Where a card's Reset takes its values from, read only while its menu is open.
    let session = &editor.session;
    let reset_source = |component: &'static str, script: Option<usize>| move || bayleaf_engine::prefab_cmds::reset_source(session, id, component, script);
    // In a variant open on its own: how this object differs from the variant's base.
    let variant_base = bayleaf_engine::prefab_cmds::open_variant_base(session).map(str::to_owned);
    let variant = variant_base.as_ref().and_then(|_| bayleaf_engine::prefab_cmds::variant_changes(session, id)).unwrap_or_default();

    let panel = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        // Name: a large field at the top instead of a card.
        if let Some((_, Value::String(name))) = components.iter().find(|(n, _)| *n == "name") {
            let mut edited = name.clone();
            let label = ui.label(egui::RichText::new(tl("Name")).small().color(t.text_muted));
            // The Active switch comes before the name: off, the object and everything under it
            // are not drawn, have no physics and their scripts wait.
            let response = ui
                .horizontal(|ui| {
                    let mut on = active;
                    let switch = ui.add(egui::Checkbox::without_text(&mut on));
                    ui.ctx().accesskit_node_builder(switch.id, |node| node.set_label(tl("Active")));
                    if switch
                        .on_hover_text(tl("Active: switched off, this object and everything under it are not drawn, have no physics and their scripts wait"))
                        .changed()
                    {
                        pending = Some(Pending::SetActive(on));
                    }
                    ui.add_sized(
                        [ui.available_width(), ROW_HEIGHT + 4.0],
                        egui::TextEdit::singleline(&mut edited).font(egui::TextStyle::Heading).align(egui::Align2::LEFT_CENTER),
                    )
                    .labelled_by(label.id)
                })
                .inner;
            gesture_ended |= response.lost_focus();
            if response.changed() {
                pending = Some(Pending::Set { component: "name", value: Value::String(edited) });
            }
            ui.label(egui::RichText::new(crate::i18n::tf("ID {id}", &[("id", &id.to_hex()[..8])])).small().color(t.text_muted)).on_hover_text(id.to_hex());
            if !active {
                ui.label(egui::RichText::new(tl("Switched off: not drawn, no physics, its scripts wait")).small().color(t.text));
            } else if !active_in_world {
                ui.label(egui::RichText::new(tl("Off, as an object above it is switched off")).small().color(t.text));
            }
            if selected_count > 1 {
                // How many, and (behind an "i") what applies to all and what only to the object shown.
                ui.horizontal(|ui| {
                    let count = crate::i18n::tf("{selected_count} objects selected, this one shown", &[("selected_count", &selected_count.to_string())]);
                    ui.label(egui::RichText::new(count).small().color(t.text));
                    crate::hint::info(
                        ui,
                        tl("several objects"),
                        tl("Delete, Duplicate, Copy and the handles in the scene view act on all of them; the fields below change only this one."),
                    );
                });
            }
            ui.add_space(4.0);
            if let Some(chosen) = layer_row(ui, t, layer, &layers) {
                pending = Some(Pending::Command("scene.object.setLayer", json!({ "ids": [id], "layer": chosen })));
            }
            ui.add_space(8.0);
        }

        // A placed prefab says where it came from, and offers Apply, Revert and Unlink.
        if let Some((_, link)) = components.iter().find(|(n, _)| *n == "prefab") {
            let source = link["source"].as_str().unwrap_or_default().to_owned();
            card(ui, t, "prefab card", "Prefab", Some(&source), CardMenu { removable: false, script: None, reset: None }, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&source).color(t.text_muted)).truncate());
                // What this copy changed, which stays when the prefab file changes.
                let overrides: Vec<String> = link["overrides"]
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(|o| o.as_str()?.split_once('/').map(|(_, c)| c.to_owned()))
                            .map(|c| kinds.iter().find(|k| k.name == c).map_or(c.clone(), |k| k.label.to_owned()))
                            .collect()
                    })
                    .unwrap_or_default();
                let summary = if overrides.is_empty() {
                    "Same as the prefab file".to_owned()
                } else {
                    let mut labels = overrides.clone();
                    labels.sort();
                    labels.dedup();
                    crate::i18n::tf("Own changes, kept when the file changes: {changes}", &[("changes", &(labels.join(", ")).to_string())])
                };
                ui.add(egui::Label::new(egui::RichText::new(summary).small().color(t.text_muted)).wrap());
                // A model file's objects come from the file: it is changed where it was made, so it
                // offers reading it again instead of Open and Apply.
                let model = std::path::Path::new(&source)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("glb") || e.eq_ignore_ascii_case("gltf"));
                ui.horizontal(|ui| {
                    if model {
                        if ui.button(tl("Update from File")).on_hover_text(tl("Read the model file again, keeping this copy's own changes")).clicked() {
                            pending = Some(Pending::Command("scene.prefab.update", json!({ "sources": [source.clone()] })));
                        }
                    } else {
                        if ui.button(tl("Open")).on_hover_text(tl("Edit the prefab on its own; every copy follows when you go back")).clicked() {
                            pending = Some(Pending::OpenPrefab(source.clone()));
                        }
                        if ui
                            .button(tl("Apply"))
                            .on_hover_text(tl("Write this object and its children to the prefab file, and update its other copies in the scene"))
                            .clicked()
                        {
                            pending = Some(Pending::Prefab("scene.prefab.apply"));
                        }
                    }
                    if ui.button(tl("Revert")).on_hover_text(tl("Throw away this copy's changes and read the prefab file again")).clicked() {
                        pending = Some(Pending::Prefab("scene.prefab.revert"));
                    }
                    if ui.button(tl("Unlink")).on_hover_text(tl("Keep the objects but stop treating them as a copy of the prefab")).clicked() {
                        pending = Some(Pending::Remove("prefab"));
                    }
                });
            });
        }

        if let Some(base) = &variant_base {
            let label_of = |name: &str| kinds.iter().find(|k| k.name == name).map_or_else(|| name.to_owned(), |k| tl(k.label).to_owned());
            if let Some(asked) = variant_section(ui, t, id, base, &variant, &label_of) {
                pending = Some(asked);
            }
        }

        let saved_choices = saved_choices(&components, &kinds, &cards);
        for (name, value) in components.iter().filter(|(n, _)| !matches!(*n, "name" | "layer" | "prefab" | "active") && *n != Scripts::NAME) {
            let Some(kind) = kinds.iter().find(|k| k.name == *name) else { continue };
            let source = reset_source(kind.name, None);
            let menu = CardMenu { removable: kind.removable, script: None, reset: Some(&source) };
            let off = bayleaf_engine::modules::component_off(&editor.session, kind.name);
            let plugin = plugin_cards.iter().find(|p| p.key == kind.name);
            let variant_change = variant.components.get(*name);
            let chosen = card(ui, t, ("component card", *name), kind.label, None, menu, |ui| {
                if let Some(asked) = variant_change.and_then(|change| variant_rows(ui, t, id, (kind.name, tl(kind.label)), change)) {
                    pending = Some(asked);
                }
                card_warnings(ui, t, name, off, &player_problems, bend_note.as_deref());
                plugin_warning(ui, t, plugin);
                // A plugin that describes its card shows that in place of the field list.
                if described_card(ui, described.get(name), &part_choices, (kind.name, value), (&mut pending, &mut gesture_ended)) {
                    return;
                }
                let mut edited = value.clone();
                // File fields are picked from the project's files below, not typed.
                let fields: Vec<&FileField> = file_fields.iter().filter(|f| f.component == *name).collect();
                // Each file field's value as stored, put back as it was when another field changes.
                let taken: Vec<Option<Value>> = fields.iter().map(|f| edited.as_object_mut().and_then(|o| o.remove(f.field))).collect();
                let current: Vec<String> = taken.iter().map(|v| v.as_ref().and_then(Value::as_str).map(str::to_owned).unwrap_or_default()).collect();
                // A mesh's morph weights have rows of their own, one for each of its model's morphs.
                let morphs = if *name == "mesh" { edited.as_object_mut().and_then(|o| o.remove("morphs")) } else { None };
                let kept = kept_from_editing(name, &mut edited);
                // A Sprite Animation's clips, and the one it plays, have rows of their own below.
                let clips = if *name == "spriteAnimation" { edited.as_object_mut().map(|o| (o.remove("clips"), o.remove("clip"))) } else { None };
                let mut keyed = None;
                let link = (kind.name == "transform").then_some(&mut link_scale);
                let groups: &[String] = &sound_groups;
                let kind_name = kind.name;
                let plugin_choices: &[(String, Vec<String>)] = plugin.map_or(&[], |p| p.choices.as_slice());
                let named = move |field: &str| {
                    (field == "group" && matches!(kind_name, "audioSource" | "soundArea"))
                        .then_some(groups)
                        .or_else(|| plugin_choices.iter().find(|(f, _)| f == field).map(|(_, c)| c.as_slice()))
                };
                let changed_fields = changed_fields(variant_change);
                let title = tl(kind.label);
                let mut marks = value_editor::FieldMarks::new(changed_fields, title);
                let extras = value_editor::RowExtras {
                    keyed: recorded_part.map(|_| &mut keyed),
                    link_scale: link,
                    marks: (!changed_fields.is_empty()).then_some(&mut marks),
                    described: plugin.map_or(&[], |p| p.fields.as_slice()),
                    files: &plugin_files,
                    opened: Some(&mut plugin_opened),
                };
                let outcome = value_editor::edit_fields(ui, &mut edited, kind.name, &|field| kind.options(field), &named, extras);
                if let Some(asked) = field_asks(ui, marks, (id, kind.name)) {
                    pending = Some(asked);
                }
                if let (Some(part), Some(field)) = (recorded_part, keyed) {
                    pending = Some(Pending::Command("timeline.key.set", json!({ "part": part, "track": { "component": kind.name, "field": field } })));
                }
                gesture_ended |= outcome.ended;
                if outcome.changed {
                    if let Some(object) = edited.as_object_mut() {
                        for (key, kept) in &kept {
                            object.insert((*key).to_owned(), kept.clone());
                        }
                        if let Some(morphs) = &morphs {
                            object.insert("morphs".to_owned(), morphs.clone());
                        }
                        if let Some((clips, clip)) = &clips {
                            for (key, kept) in [("clips", clips), ("clip", clip)] {
                                if let Some(kept) = kept {
                                    object.insert(key.to_owned(), kept.clone());
                                }
                            }
                        }
                        object.extend(fields.iter().zip(&taken).filter_map(|(field, value)| Some((field.field.to_owned(), value.clone()?))));
                    }
                    pending = Some(Pending::Set { component: kind.name, value: edited.clone() });
                }
                for (field, path) in fields.iter().zip(&current) {
                    if let Some(chosen) = file_row(ui, t, field, path, &script_dir, &mut open_material) {
                        let mut value = value.clone();
                        if let Some(object) = value.as_object_mut() {
                            // An empty path is "none" (and fields such as Player Prefab must be present).
                            object.insert(field.field.to_owned(), Value::String(chosen));
                        }
                        pending = Some(Pending::Set { component: kind.name, value });
                    }
                }
                if *name == "mesh" && model_material {
                    let make = ui
                        .add(egui::Button::new(tl("Material Graph from Model")))
                        .on_hover_text(tl("Writes the model's own material as a material graph beside the model, with its images, and uses it here"));
                    if make.clicked() {
                        pending = Some(Pending::Command("scene.mesh.materialGraph", json!({ "id": id })));
                    }
                }
                reflection_note(ui, t, name, value, reflection_left_out);
                if let Some(bake) = bake_button(ui, name, json!({ "id": id })) {
                    pending = Some(bake);
                }
                if *name == "mesh" {
                    let (asked, ended) = mesh_rows(ui, t, value, (&model_morphs, morphs.as_ref()), (&material_properties, &property_images));
                    gesture_ended |= ended;
                    if asked.is_some() {
                        pending = asked;
                    }
                }
                if *name == "spriteAnimation"
                    && let Some((animation, sheet)) = &sprite_animation
                {
                    let (made, done) = crate::sprite_card::clip_card(ui, animation, sheet.as_ref(), &mut clip_editing);
                    gesture_ended |= done;
                    if let Some(made) = made.and_then(|m| serde_json::to_value(m).ok()) {
                        pending = Some(Pending::Set { component: "spriteAnimation", value: made });
                    }
                }
                if let Some(asked) = brush_card(ui, name, (&mut tile_card, &mut terrain_card, &mut scatter_card)) {
                    pending = Some(asked);
                }
                if *name == "spline"
                    && let Some(card) = spline_card.as_mut()
                    && let Some(ask) = crate::spline_tool::card(ui, card)
                {
                    pending = Some(Pending::Spline(ask));
                }
                if *name == "modelAnimation"
                    && let Some(preview) = &preview
                    && let Some(command) = preview_rows(ui, t, preview)
                {
                    pending = Some(command);
                }
                if let Some(asked) = rows_below(ui, t, (name, value), tree_values.as_deref(), &saved_choices) {
                    pending = Some(asked);
                }
                if *name == "skeletonBodies" {
                    let (asked, ended) = bone_limit_rows(ui, t, id, &bone_limits);
                    gesture_ended |= ended;
                    if let Some(asked) = asked {
                        pending = Some(asked);
                    }
                }
            });
            if chosen.removed {
                pending = Some(Pending::Remove(kind.name));
            }
            if chosen.reset {
                pending = Some(Pending::Reset { component: kind.name, script: None });
            }
        }

        // Components of plugins this program does not have built in: edited by their descriptions.
        for plugin in plugin_cards.iter().filter(|p| !kinds.iter().any(|k| k.name == p.key)) {
            let source = reset_source(plugin.key, None);
            let menu = CardMenu { removable: true, script: None, reset: Some(&source) };
            let chosen = card(ui, t, ("plugin card", plugin.key), &plugin.label, Some(plugin.key), menu, |ui| {
                plugin_warning(ui, t, Some(plugin));
                if described_card(ui, described.get(plugin.key), &part_choices, (plugin.key, &plugin.value), (&mut pending, &mut gesture_ended)) {
                    return;
                }
                let mut edited = plugin.value.clone();
                let named = |field: &str| plugin.choices.iter().find(|(f, _)| f == field).map(|(_, c)| c.as_slice());
                let extras = value_editor::RowExtras {
                    described: &plugin.fields,
                    files: &plugin_files,
                    opened: Some(&mut plugin_opened),
                    ..value_editor::RowExtras::default()
                };
                let outcome = value_editor::edit_fields(ui, &mut edited, plugin.key, &|_| &[], &named, extras);
                gesture_ended |= outcome.ended;
                if outcome.changed {
                    pending = Some(Pending::Set { component: plugin.key, value: edited });
                }
            });
            if chosen.removed {
                pending = Some(Pending::Remove(plugin.key));
            }
            if chosen.reset {
                pending = Some(Pending::Reset { component: plugin.key, script: None });
            }
        }

        for (index, card_data) in cards.iter().enumerate() {
            let title = card_data.script.display_name();
            let path = script_dir.join(&card_data.script.module);
            let source = reset_source("scripts", Some(index));
            let menu = CardMenu { removable: true, script: Some(editable_script(&path)), reset: Some(&source) };
            let chosen = card(ui, t, ("script card", index), &title, Some(&card_data.script.module), menu, |ui| match &card_data.declared {
                Err(message) => {
                    ui.add(
                        egui::Label::new(egui::RichText::new(crate::i18n::tf("Warning: {message}", &[("message", &message.to_string())])).color(t.warning))
                            .wrap(),
                    );
                }
                Ok(declared) => {
                    let card = Card { index, script: &card_data.script, declared, layout: &card_data.layout, objects: &objects, files: &files, playing };
                    let outcome = script_properties(ui, &card, &mut pending);
                    gesture_ended |= outcome.ended;
                }
            });
            if chosen.removed {
                pending = Some(Pending::RemoveScript(index));
            }
            if chosen.edit {
                pending = Some(Pending::EditScript(path));
            }
            if chosen.reset {
                pending = Some(Pending::Reset { component: "scripts", script: Some(index) });
            }
        }

        // Components of modules the project turned off are not offered.
        let missing: Vec<_> = kinds
            .iter()
            .filter(|k| k.listed && !components.iter().any(|(n, _)| n == &k.name))
            .filter(|k| bayleaf_engine::modules::component_off(&editor.session, k.name).is_none())
            .collect();
        ui.add_space(4.0);
        let width = ui.available_width();
        // Built-in components and scripts, in folders by their menu paths (`Light/Point Light`).
        let mut entries: Vec<MenuEntry> = missing
            .iter()
            .map(|kind| MenuEntry {
                path: if kind.menu.is_empty() { vec![tl(kind.label).to_owned()] } else { kind.menu.split('/').map(|part| tl(part).to_owned()).collect() },
                hint: None,
                add: Pending::Add(kind.name),
            })
            .collect();
        for (key, menu) in &plugin_menu {
            entries.push(MenuEntry { path: menu.clone(), hint: Some((*key).to_owned()), add: Pending::Add(key) });
        }
        for (module, menu) in &script_menus {
            let name = ScriptRef { module: module.clone(), properties: Default::default() }.display_name();
            let path = match menu {
                Some(menu) => menu.split('/').map(str::to_owned).collect(),
                None => vec!["Scripts".to_owned(), name],
            };
            entries.push(MenuEntry { path, hint: Some(module.clone()), add: Pending::AddScript(module.clone()) });
        }
        let mut chosen = None;
        let mut search = std::mem::take(&mut editor.add_component);
        // Clicks inside (in the search field) keep it open; a choice closes it.
        let config = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let shown = egui::containers::menu::MenuButton::from_button(egui::Button::new(tl("Add Component")).min_size(egui::vec2(width, ROW_HEIGHT + 2.0)))
            .config(config)
            .ui(ui, |ui| {
                ui.set_min_width(width.min(260.0));
                add_component_menu(ui, t, &entries, &mut search, &mut chosen);
                if script_menus.is_empty() && search.query.is_empty() {
                    ui.separator();
                    ui.label(egui::RichText::new(tl("No scripts in the project folder")).color(t.text_muted));
                }
            });
        if shown.1.is_none() {
            // Closed: it opens again empty, with the field focused.
            search.query.clear();
            search.open = false;
        }
        if let Some(index) = chosen {
            let entry = entries.swap_remove(index);
            search.remember(entry.key());
            pending = Some(entry.add);
        }
        editor.add_component = search;
    });

    // A script dragged from the Project panel and dropped anywhere on the inspector is added.
    let area = panel.inner_rect;
    if let Some(asset) = egui::DragAndDrop::payload::<project::DraggedAsset>(ui.ctx())
        && asset.is_script()
        && ui.ctx().pointer_interact_pos().is_some_and(|p| area.contains(p))
        && !project::refuse_many(ui.ctx(), &asset)
    {
        ui.painter().rect_stroke(area, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
        // The object is given the script: a link to the file, not a copy.
        project::drop_feedback(ui.ctx(), egui::CursorIcon::Alias, None);
        if ui.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ui.ctx());
            pending = Some(Pending::AddScript(asset.relative.clone()));
        }
    }

    if let Some(relative) = plugin_opened {
        open_material = Some(script_dir.join(relative));
    }
    if let Some(path) = open_material {
        // A graph opens in the graph editor; an Input Map in the Inspector's editor.
        if path.extension().is_some_and(|e| e == bayleaf_engine::input_cmds::INPUT_EXTENSION) {
            editor.inspect_file(path);
        } else {
            editor.open_graph(&path);
        }
    }
    editor.sprite_clips = clip_editing;
    editor.personalization.link_scale = link_scale;
    if let Some(card) = tile_card {
        editor.tiles.brush = card.brush;
        editor.tiles.said = card.said;
        gesture_ended |= card.ended;
    }
    if let Some(card) = spline_card {
        editor.spline.point = card.chosen.map(|i| (id, i));
        editor.spline.said = card.said;
        gesture_ended |= card.ended;
    }
    // Both cards share one brush: the one changed this frame is kept.
    let before = editor.terrain_brush.clone();
    for brush in [terrain_card.map(|c| c.brush), scatter_card.map(|c| c.brush)].into_iter().flatten() {
        if brush != before {
            editor.terrain_brush = brush;
        }
    }
    apply(editor, id, pending);
    if gesture_ended {
        editor.gesture += 1;
    }
}

/// The fields of component `name` its card shows instead of the rows that edit values, taken out
/// of `edited`: a tile map's layers of cells (painted, not typed: the card lists them), a
/// Scatter's painted ones (placed by its brush) and a Saved Object's lists (check boxes, shown
/// when it keeps only some), and a Camera Picture's Every, which only Every Few Frames uses. A
/// Terrain's height map is a file field.
fn kept_from_editing(name: &str, edited: &mut Value) -> Vec<(&'static str, Value)> {
    let fields: &[&'static str] = match name {
        "tileMap" => &["tileLayers"],
        "scatter" => &["painted"],
        "savedObject" => &["components", "properties"],
        // A mesh's own values of its material's properties have rows of their own.
        "mesh" => &["materialValues"],
        "cameraPicture" if edited["refresh"] != "everyFewFrames" => &["every"],
        _ => &[],
    };
    let Some(object) = edited.as_object_mut() else { return Vec::new() };
    fields.iter().filter_map(|field| object.remove(*field).map(|value| (*field, value))).collect()
}

/// The rows a card shows below its values: a Behaviour Tree's values now, a Saved Object's
/// lists; returns a change to make.
fn rows_below(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    (name, value): (&str, &Value),
    tree_values: Option<&[(String, String)]>,
    saved_choices: &SavedChoices,
) -> Option<Pending> {
    match name {
        "behaviourTree" => {
            tree_value_rows(ui, t, tree_values?);
            None
        }
        "savedObject" => saved_object_rows(ui, t, value, saved_choices).map(|value| Pending::Set { component: "savedObject", value }),
        _ => None,
    }
}

/// The brush rows of a Tile Map's, a Terrain's or a Scatter's card (`name`); returns a command
/// to send.
fn brush_card(
    ui: &mut egui::Ui,
    name: &str,
    (tiles, terrain, scatter): (
        &mut Option<crate::tile_palette::MapCard>,
        &mut Option<crate::terrain_brush::TerrainCard>,
        &mut Option<crate::terrain_brush::ScatterCard>,
    ),
) -> Option<Pending> {
    match name {
        "tileMap" => crate::tile_palette::map_card(ui, tiles.as_mut()?)
            .map(|(command, params, drag)| if drag { Pending::Drag(command, params) } else { Pending::Command(command, params) }),
        "terrain" => crate::terrain_brush::terrain_card(ui, terrain.as_mut()?).map(Pending::Brush),
        "scatter" => crate::terrain_brush::scatter_card(ui, scatter.as_mut()?).map(Pending::Brush),
        _ => None,
    }
}

/// One choice of Add Component: where it is listed (folders, then its name) and what it adds.
struct MenuEntry {
    path: Vec<String>,
    /// Shown on hover: a script's module.
    hint: Option<String>,
    add: Pending,
}

impl MenuEntry {
    /// What the recent list knows it by: the component's name or the script's module.
    fn key(&self) -> String {
        match &self.add {
            Pending::Add(name) => (*name).to_owned(),
            Pending::AddScript(module) => format!("script:{module}"),
            _ => String::new(),
        }
    }

    fn name(&self) -> &str {
        self.path.last().map_or("", String::as_str)
    }

    fn folder(&self) -> String {
        self.path[..self.path.len().saturating_sub(1)].join(" / ")
    }
}

/// How many recently added components Add Component lists first.
const RECENT: usize = 5;

/// Add Component's search: what is typed, and what was added lately (newest first).
#[derive(Default)]
pub(crate) struct AddComponentSearch {
    query: String,
    /// Whether the menu was open last frame, so the field takes focus as it opens.
    open: bool,
    recent: Vec<String>,
}

impl AddComponentSearch {
    fn remember(&mut self, key: String) {
        self.recent.retain(|k| *k != key);
        self.recent.insert(0, key);
        self.recent.truncate(RECENT);
    }
}

/// The entries whose name or folder holds every word of `query`, best first: a name that starts
/// with it, then a name that holds it whole, then a name that holds every word, then the rest.
fn matches(entries: &[MenuEntry], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, String, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            let (name, folder) = (entry.name().to_lowercase(), entry.folder().to_lowercase());
            if !words.iter().all(|w| name.contains(w) || folder.contains(w)) {
                return None;
            }
            let rank = if name.starts_with(&query) {
                0
            } else if name.contains(&query) {
                1
            } else if words.iter().all(|w| name.contains(w)) {
                2
            } else {
                3
            };
            Some((rank, name, i))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, _, i)| i).collect()
}

/// The menu: a search field on top, focused as it opens. Empty, it lists the recently added
/// components and then the folders; with words, the components and scripts they find, each with
/// its folder. Arrows move from the field into the results, Enter adds the first (or the focused
/// one), Escape clears the field and then closes the menu.
fn add_component_menu(ui: &mut egui::Ui, t: &theme::Tokens, entries: &[MenuEntry], search: &mut AddComponentSearch, chosen: &mut Option<usize>) {
    let opening = !search.open;
    search.open = true;
    let field_id = ui.make_persistent_id("add component search");
    // Typing anywhere in the menu goes into the field.
    if !ui.ctx().memory(|m| m.has_focus(field_id)) {
        let typed: String = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(text) = e { Some(text.as_str()) } else { None }).collect());
        if !typed.is_empty() {
            search.query.push_str(&typed);
            ui.ctx().memory_mut(|m| m.request_focus(field_id));
        }
    }
    // Escape with words clears them and keeps the menu; with none, it closes.
    if !search.query.is_empty() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        search.query.clear();
        ui.ctx().memory_mut(|m| m.request_focus(field_id));
    }
    let field = ui.add_sized(
        [ui.available_width(), ROW_HEIGHT],
        egui::TextEdit::singleline(&mut search.query).id(field_id).hint_text(tl("Search components")).align(egui::Align2::LEFT_CENTER),
    );
    ui.ctx().accesskit_node_builder(field.id, |n| n.set_label(tl("Search components")));
    if opening {
        field.request_focus();
    }
    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let down = field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
    ui.separator();
    if search.query.trim().is_empty() {
        let recent: Vec<usize> = search.recent.iter().filter_map(|key| entries.iter().position(|e| e.key() == *key)).collect();
        let mut first = None;
        if !recent.is_empty() {
            ui.label(egui::RichText::new(tl("Recently added")).small().color(t.text_muted));
            for &i in &recent {
                let button = result_button(ui, &entries[i], chosen, i);
                first.get_or_insert(button);
            }
            ui.separator();
        }
        if down && let Some(first) = first {
            first.request_focus();
        }
        let all: Vec<usize> = (0..entries.len()).collect();
        menu_tree(ui, entries, &all, 0, chosen);
        return;
    }
    let found = matches(entries, &search.query);
    // Screen readers hear how many there are as the list changes.
    let count = if found.is_empty() { tl("No components match").to_owned() } else { crate::i18n::tn(found.len() as u64, "1 result", "{n} results") };
    let said = ui.label(egui::RichText::new(count).small().color(t.text_muted));
    ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
    let mut first = None;
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        for &i in &found {
            let button = result_button(ui, &entries[i], chosen, i);
            first.get_or_insert(button);
        }
    });
    if entered && let Some(&best) = found.first() {
        *chosen = Some(best);
        ui.close();
    }
    if down && let Some(first) = first {
        first.request_focus();
    }
}

/// A found or recent entry: its name, with its folder beside it. Sets `chosen` when clicked.
fn result_button(ui: &mut egui::Ui, entry: &MenuEntry, chosen: &mut Option<usize>, index: usize) -> egui::Response {
    let folder = entry.folder();
    let mut button = ui.add(egui::Button::new(entry.name()).shortcut_text(&folder));
    // Read as its name, then where it sits.
    let said = if folder.is_empty() { entry.name().to_owned() } else { crate::i18n::tf("{name}, in {folder}", &[("name", entry.name()), ("folder", &folder)]) };
    ui.ctx().accesskit_node_builder(button.id, |n| n.set_label(said));
    if let Some(hint) = &entry.hint {
        button = button.on_hover_text(hint);
    }
    if button.clicked() {
        *chosen = Some(index);
        ui.close();
    }
    button
}

/// The entries `indices` at folder depth `depth`: their folders first, each a submenu, then the
/// entries that end here. Sets `chosen` to the clicked entry.
fn menu_tree(ui: &mut egui::Ui, entries: &[MenuEntry], indices: &[usize], depth: usize, chosen: &mut Option<usize>) {
    let mut folders: Vec<&str> = Vec::new();
    for &i in indices {
        if let Some(folder) = entries[i].path.get(depth).filter(|_| entries[i].path.len() > depth + 1)
            && !folders.contains(&folder.as_str())
        {
            folders.push(folder);
        }
    }
    folders.sort_unstable();
    for folder in &folders {
        let inside: Vec<usize> = indices.iter().copied().filter(|&i| entries[i].path.len() > depth + 1 && entries[i].path[depth] == *folder).collect();
        ui.menu_button(*folder, |ui| menu_tree(ui, entries, &inside, depth + 1, chosen));
    }
    let leaves: Vec<usize> = indices.iter().copied().filter(|&i| entries[i].path.len() == depth + 1).collect();
    if !folders.is_empty() && !leaves.is_empty() {
        ui.separator();
    }
    for i in leaves {
        let mut button = ui.button(&entries[i].path[depth]);
        if let Some(hint) = &entries[i].hint {
            button = button.on_hover_text(hint);
        }
        if button.clicked() {
            *chosen = Some(i);
            ui.close();
        }
    }
}

/// What a card's menu offers.
#[derive(Clone, Copy)]
struct CardMenu<'a> {
    removable: bool,
    /// A script card: whether there is something to edit (a visual script, or a Rust script with
    /// its source in the project).
    script: Option<bool>,
    /// Reset, with where it takes the values from: a prefab file, or `None` for the defaults.
    /// Asked only while the menu is open, as a prefab copy's file is read for it.
    reset: Option<&'a dyn Fn() -> Option<String>>,
}

/// What was chosen on a card.
#[derive(Default)]
struct CardChoice {
    removed: bool,
    edit: bool,
    reset: bool,
}

/// The card's menu: Edit Script on a script's card, Reset (to Prefab on a prefab copy), and Remove.
/// At the top of a component card: why it does nothing as it is (its module is off, the player's
/// setup lacks something, a bend has a problem).
/// A plugin's component on the object (`bayleaf_engine::plugins`): its label, why it does not run
/// if it does not, its value and its fields' choices.
struct PluginCard {
    key: &'static str,
    label: String,
    off: Option<String>,
    value: Value,
    choices: Vec<(String, Vec<String>)>,
    /// Its fields as its manifest describes them.
    fields: Vec<bayleaf_engine::plugin_api::manifest::FieldDesc>,
}

fn plugin_cards(session: &bayleaf_engine::Session, components: &[(&'static str, Value)]) -> Vec<PluginCard> {
    components
        .iter()
        .filter(|(key, _)| bayleaf_engine::plugins::is_plugin_component(session, key))
        .map(|(key, value)| {
            let desc = session.plugins().of_component(key).and_then(|p| p.component(key));
            PluginCard {
                key,
                label: desc.map_or_else(|| (*key).to_owned(), |d| d.label.clone()),
                off: bayleaf_engine::plugins::component_off(session, key),
                // Filled in as its description says: a field saved before it was added shows its default.
                value: desc.and_then(|d| d.check(value).ok()).unwrap_or_else(|| value.clone()),
                choices: desc
                    .map(|d| d.fields.iter().filter(|f| !f.choices.is_empty()).map(|f| (f.name.clone(), f.choices.clone())).collect())
                    .unwrap_or_default(),
                fields: desc.map(|d| d.fields.clone()).unwrap_or_default(),
            }
        })
        .collect()
}

/// The plugins' components Add Component offers: those of the plugins that are on, not on the
/// object yet, by their menu paths.
fn plugin_menu(
    session: &bayleaf_engine::Session,
    components: &[(&'static str, Value)],
    kinds: &[bayleaf_engine::scene::registry::ComponentKind],
) -> Vec<(&'static str, Vec<String>)> {
    let mut out = Vec::new();
    for plugin in session.plugins().list().iter().filter(|p| p.entry.on) {
        let Ok(manifest) = &plugin.manifest else { continue };
        for desc in &manifest.components {
            let key = manifest.key(&desc.name);
            if components.iter().any(|(k, _)| *k == key) || kinds.iter().any(|k| k.name == key) {
                continue;
            }
            let path = if desc.menu.is_empty() { vec![desc.label.clone()] } else { desc.menu.split('/').map(str::to_owned).collect() };
            out.push((bayleaf_engine::scene::registry::intern(&key), path));
        }
    }
    out
}

/// A plugin component's card as its plugin describes it (`shown`, from `plugin.card.show`), for the
/// component `key` holding `value`, when the plugin describes one: what the person asked goes to
/// `pending`, and whether an edit ended with it to `ended`. Gives whether it was drawn.
fn described_card(
    ui: &mut egui::Ui,
    shown: Option<&Value>,
    choices: &crate::plugin_parts::Choices,
    (key, value): (&'static str, &Value),
    (pending, ended): (&mut Option<Pending>, &mut bool),
) -> bool {
    let Some(shown) = shown else { return false };
    let asked = match crate::plugin_parts::card(ui, shown, choices) {
        Some(crate::plugin_parts::Ask::Field { field, value: new, ended: done }) => {
            let mut value = value.clone();
            *ended |= done;
            value.as_object_mut().map(|object| object.insert(field, new)).and(Some(Pending::Set { component: key, value }))
        }
        Some(crate::plugin_parts::Ask::Run { command, params }) => Some(Pending::PluginCommand(command, params)),
        Some(crate::plugin_parts::Ask::Select(object)) => Some(Pending::Select(object)),
        None => None,
    };
    if asked.is_some() {
        *pending = asked;
    }
    true
}

/// Why a plugin's component does nothing now, on its card.
fn plugin_warning(ui: &mut egui::Ui, t: &theme::Tokens, plugin: Option<&PluginCard>) {
    if let Some(why) = plugin.and_then(|p| p.off.as_deref()) {
        ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tf("Warning: {message}", &[("message", why)])).small().color(t.warning)).wrap());
    }
}

fn card_warnings(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    name: &str,
    off: Option<&bayleaf_engine::modules::Module>,
    player_problems: &[String],
    bend_note: Option<&str>,
) {
    let warn = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.warning)).wrap());
    };
    if let Some(module) = off {
        let text = crate::i18n::tf(
            "Needs the {module} module, which this project has turned off: kept as it is, it does nothing until the module is on again (Window > Modules).",
            &[("module", crate::i18n::tl(module.name))],
        );
        warn(ui, &text);
    }
    if name == "playerControl" {
        for problem in player_problems {
            warn(ui, problem);
        }
    }
    if name == "bendAlongSpline"
        && let Some(note) = bend_note
    {
        warn(ui, &crate::i18n::tf("Warning: {message}", &[("message", note)]));
    }
}

/// In a variant open on its own: what the object is made from, whether it is the variant's own,
/// and the base's components it does not have, each with a way to put it back.
fn variant_section(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    id: bayleaf_core::StableId,
    base: &str,
    changes: &bayleaf_engine::prefab_variants::ObjectChanges,
    label_of: &dyn Fn(&str) -> String,
) -> Option<Pending> {
    use bayleaf_engine::prefab_variants::ComponentChange;
    let mut asked = None;
    let removed: Vec<&String> = changes.components.iter().filter(|(_, c)| **c == ComponentChange::Removed).map(|(n, _)| n).collect();
    card(ui, t, "variant card", "Variant", Some(base), CardMenu { removable: false, script: None, reset: None }, |ui| {
        let made_from = crate::i18n::tf("Made from {base}", &[("base", base)]);
        ui.add(egui::Label::new(egui::RichText::new(made_from).color(t.text_muted)).truncate());
        let state = if changes.added {
            tl("This object is the variant's own: its base has no such object.").to_owned()
        } else if changes.components.is_empty() && !changes.moved && !changes.reordered {
            tl("Same as the base").to_owned()
        } else if changes.moved {
            tl("Moved under another parent than in the base").to_owned()
        } else if changes.reordered && changes.components.is_empty() {
            tl("In another place among its siblings than in the base").to_owned()
        } else {
            tl("Changed from the base: see the marked cards below").to_owned()
        };
        ui.add(egui::Label::new(egui::RichText::new(state).small().color(t.text)).wrap());
        for name in removed {
            let label = label_of(name);
            ui.add(
                egui::Label::new(egui::RichText::new(crate::i18n::tf("Removed in this variant: {component}", &[("component", &label)])).small().color(t.text))
                    .wrap(),
            );
            ui.horizontal_wrapped(|ui| {
                let back = crate::i18n::tf("Put Back {component}", &[("component", &label)]);
                if ui.button(back).on_hover_text(tl("Give this object the base's component again")).clicked() {
                    asked = Some(Pending::Command("prefab.variant.revert", json!({ "id": id, "component": name })));
                }
                let remove = crate::i18n::tf("Remove {component} from Base", &[("component", &label)]);
                if ui.button(remove).on_hover_text(tl("Remove it from the base's file too, so its other variants and copies lose it")).clicked() {
                    asked = Some(Pending::Command("prefab.variant.apply", json!({ "id": id, "component": name })));
                }
            });
        }
    });
    asked
}

/// The fields of a component that a variant changes.
fn changed_fields(change: Option<&bayleaf_engine::prefab_variants::ComponentChange>) -> &[String] {
    match change {
        Some(bayleaf_engine::prefab_variants::ComponentChange::Changed(fields)) => fields.as_slice(),
        _ => &[],
    }
}

/// After a variant's component card's rows: Revert and Apply to Base for its changed fields without
/// a row of their own (a file's, a mesh's morphs), and the command a field's button asks for.
fn field_asks(ui: &mut egui::Ui, mut marks: value_editor::FieldMarks<'_>, (id, component): (bayleaf_core::StableId, &str)) -> Option<Pending> {
    for field in marks.fields.iter().filter(|f| !marks.shown.contains(f)) {
        if let Some(apply) = value_editor::variant_field_buttons(ui, field, marks.component) {
            marks.asked = Some((field.clone(), apply));
        }
    }
    let (field, apply) = marks.asked?;
    let command = if apply { "prefab.variant.apply" } else { "prefab.variant.revert" };
    Some(Pending::Command(command, json!({ "id": id, "component": component, "field": field })))
}

/// At the top of a component card in a variant: that it differs from the base and which fields do,
/// with Revert (to the base's value) and Apply to Base for the whole component. Each changed
/// field's row is marked, with its own (`value_editor::FieldMarks`).
fn variant_rows(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    id: bayleaf_core::StableId,
    (component, title): (&'static str, &str),
    change: &bayleaf_engine::prefab_variants::ComponentChange,
) -> Option<Pending> {
    use bayleaf_engine::prefab_variants::ComponentChange;
    let mut asked = None;
    let command = |command: &'static str| Pending::Command(command, json!({ "id": id, "component": component }));
    let marker = |ui: &mut egui::Ui, text: String| {
        ui.add(egui::Label::new(egui::RichText::new(text).small().strong().color(t.text)).wrap());
    };
    match change {
        ComponentChange::Removed => return None,
        ComponentChange::Added => marker(ui, tl("Added in this variant: its base has none").to_owned()),
        ComponentChange::Changed(fields) => {
            let names: Vec<String> = fields.iter().map(|f| tl(&crate::value_editor::title_case(f)).to_owned()).collect();
            let text = if names.is_empty() {
                tl("Changed from the base").to_owned()
            } else {
                crate::i18n::tf("Changed from the base: {fields}", &[("fields", &names.join(", "))])
            };
            marker(ui, text);
        }
    }
    ui.horizontal_wrapped(|ui| {
        let response = ui.button(tl("Revert to Base")).on_hover_text(tl("Make the whole component as the base has it"));
        named(&response, crate::i18n::tf("{action} of {component}", &[("action", tl("Revert to Base")), ("component", title)]));
        if response.clicked() {
            asked = Some(command("prefab.variant.revert"));
        }
        let response =
            ui.button(tl("Apply to Base")).on_hover_text(tl("Write the whole component to the base's file, so its other variants and copies get it"));
        named(&response, crate::i18n::tf("{action} of {component}", &[("action", tl("Apply to Base")), ("component", title)]));
        if response.clicked() {
            asked = Some(command("prefab.variant.apply"));
        }
    });
    ui.separator();
    asked
}

/// Gives a control the name a screen reader reads.
fn named(response: &egui::Response, name: String) {
    response.ctx.accesskit_node_builder(response.id, |node| node.set_label(name));
}

fn card_menu(ui: &mut egui::Ui, menu: CardMenu<'_>, chosen: &mut CardChoice) {
    if let Some(editable) = menu.script {
        let edit = ui.add_enabled(editable, egui::Button::new(tl("Edit Script")));
        let edit = edit.on_disabled_hover_text(tl("This script has no Rust source or graph in the project to edit."));
        if edit.clicked() {
            chosen.edit = true;
            ui.close();
        }
    }
    if let Some(source) = menu.reset {
        // The label says which values come back.
        let (label, hint) = match source() {
            Some(file) => (tl("Reset to Prefab").to_owned(), crate::i18n::tf("Put every value back to the one in {file}", &[("file", &file)])),
            None if menu.script.is_some() => (tl("Reset").to_owned(), tl("Put every property back to the script's default").to_owned()),
            None => (tl("Reset").to_owned(), tl("Put every field back to its default").to_owned()),
        };
        if ui.button(label).on_hover_text(hint).clicked() {
            chosen.reset = true;
            ui.close();
        }
    }
    if menu.removable && ui.button(tl("Remove")).clicked() {
        chosen.removed = true;
        ui.close();
    }
}

/// Whether a script's module can be opened to edit: a visual script, or a Rust script's built
/// module with its crate's source beside it.
fn editable_script(module: &std::path::Path) -> bool {
    module.extension().is_some_and(|e| e == bayleaf_engine::script::VISUAL_EXTENSION) || project::rust_source(module).is_some()
}

/// Opens a script to change it: a visual script in its graph tab, a Rust script's source in the
/// code editor the system uses for it.
fn edit_script(editor: &mut Editor, module: &std::path::Path) {
    if module.extension().is_some_and(|e| e == bayleaf_engine::script::VISUAL_EXTENSION) {
        editor.open_graph(module);
        return;
    }
    match project::rust_source(module) {
        Some(source) => {
            if let Err(error) = project::system_open(&source, false) {
                editor.status = crate::i18n::tf("Could not open {path}: {error}", &[("path", &source.display().to_string()), ("error", &error.to_string())]);
            }
        }
        None => editor.status = crate::i18n::tf("{path} has no Rust source in the project to edit.", &[("path", &module.display().to_string())]),
    }
}

/// A collapsible card with a title, an optional muted subtitle, and a menu (its title right-clicked,
/// or the … button) with Edit Script on a script's card, Reset and Remove. Its arrow, a double
/// click on its title or Enter on the focused title folds and unfolds it. Returns what was chosen.
/// What keeps Player Control on `id` from steering it (none when it has no Player Control), in the
/// editor's language. Its Input Map is read from the project's files at most once a second, and
/// again at once when the object's components change.
fn player_problems(ui: &egui::Ui, editor: &Editor, id: bayleaf_core::StableId) -> Vec<String> {
    let scene = editor.session.scene();
    if scene.get::<bayleaf_engine::scene::components::PlayerControl>(id).is_none() {
        return Vec::new();
    }
    let key = egui::Id::unique(("player control problems", id, scene.components(id).map(|c| format!("{c:?}")).unwrap_or_default()));
    let now = ui.input(|i| i.time);
    if let Some((when, said)) = ui.ctx().data(|d| d.get_temp::<(f64, Vec<String>)>(key))
        && now - when < 1.0
    {
        return said;
    }
    let said: Vec<String> = bayleaf_engine::player::problems(&editor.session, id).iter().map(crate::i18n::said).collect();
    ui.ctx().data_mut(|d| d.insert_temp(key, (now, said.clone())));
    said
}

fn card(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    salt: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    subtitle: Option<&str>,
    menu: CardMenu<'_>,
    body: impl FnOnce(&mut egui::Ui),
) -> CardChoice {
    let mut chosen = CardChoice::default();
    theme::section(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // A compact title row, and rows packed a little closer than elsewhere.
        ui.spacing_mut().interact_size.y = theme::SECTION_TITLE;
        ui.spacing_mut().item_spacing.y = 4.0;
        let state_id = ui.make_persistent_id(salt);
        // A card with nothing to choose (the prefab link's) has no menu.
        let has_menu = menu.removable || menu.script.is_some() || menu.reset.is_some();
        let state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state_id, true);
        let open = state.is_open();
        // Double-clicking the title (or the space beside it), or Enter on it, folds or unfolds the card.
        let mut fold = false;
        state
            .show_header(ui, |ui| {
                // Right-clicking the title, or the free space beside it, opens the card's menu.
                let label = ui.add(egui::Label::new(egui::RichText::new(tl(title)).strong()).sense(egui::Sense::click()));
                ui.ctx().accesskit_node_builder(label.id, |node| node.set_expanded(open));
                fold |= label.double_clicked() || (label.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if has_menu {
                    label.context_menu(|ui| card_menu(ui, menu, &mut chosen));
                }
                if let Some(subtitle) = subtitle {
                    label.on_hover_text(subtitle);
                }
                if !has_menu {
                    return;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The menu from the keyboard too: a button named after the card.
                    let more = egui::containers::menu::MenuButton::new("…").ui(ui, |ui| card_menu(ui, menu, &mut chosen)).0;
                    let named = crate::i18n::tf("More for {title}", &[("title", title)]);
                    more.ctx.accesskit_node_builder(more.id, |node| node.set_label(named.clone()));
                    more.on_hover_text(named);
                    // The free space between the title and the buttons opens the menu as well.
                    let rest = ui.available_rect_before_wrap();
                    let space = ui.interact(rest, state_id.with("header space"), egui::Sense::click());
                    fold |= space.double_clicked();
                    space.context_menu(|ui| card_menu(ui, menu, &mut chosen));
                });
            })
            .body(|ui| {
                ui.spacing_mut().interact_size.y = ROW_HEIGHT;
                body(ui);
                ui.add_space(2.0);
            });
        if fold {
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state_id, true);
            state.toggle(ui);
            state.store(ui.ctx());
            ui.ctx().request_repaint();
        }
    });
    ui.add_space(theme::SECTION_GAP);
    chosen
}

/// What one script card draws from.
struct Card<'a> {
    index: usize,
    script: &'a ScriptRef,
    declared: &'a [DeclaredProperty],
    layout: &'a [InspectorItem],
    objects: &'a [(bayleaf_core::StableId, String)],
    /// The project's files file properties may name.
    files: &'a [String],
    /// Buttons send their messages only while the game plays.
    playing: bool,
}

/// A property's value as the card shows it: the one set on the object when it fits, else the default.
fn current_value(card: &Card<'_>, name: &str) -> Option<PropertyValue> {
    let declared = card.declared.iter().find(|p| p.name == name);
    match declared {
        Some(p) => Some(card.script.properties.get(name).filter(|v| p.accepts(v)).unwrap_or(&p.default).clone()),
        None => card.script.properties.get(name).cloned(),
    }
}

/// One property's row, as its layout (if any) says.
fn property_row(ui: &mut egui::Ui, card: &Card<'_>, name: &str, layout: Option<&PropertyLayout>, pending: &mut Option<Pending>) -> value_editor::Outcome {
    let declared = card.declared.iter().find(|p| p.name == name);
    let set = card.script.properties.get(name);
    let (ty, mut value, changed) = match declared {
        Some(p) => {
            let set = set.filter(|v| p.accepts(v));
            (p.ty, set.unwrap_or(&p.default).clone(), set.is_some_and(|v| *v != p.default))
        }
        // A value the script no longer declares: shown by its shape.
        None => match set {
            Some(v) => (v.shape_type(), v.clone(), true),
            None => return value_editor::Outcome::default(),
        },
    };
    let shape = declared.map_or(bayleaf_engine::scene::components::PropertyShape::Single, |p| p.shape);
    let row = value_editor::PropertyRow {
        name,
        ty,
        shape,
        changed,
        objects: card.objects,
        files: card.files,
        layout,
        text_limit: bayleaf_engine::scene::components::MAX_PROPERTY_TEXT,
    };
    let salt = ("script property", card.index, name);
    // A list or map edits item by item; one value in one row.
    let (outcome, reset) = if declared.is_some_and(|p| p.shape != bayleaf_engine::scene::components::PropertyShape::Single) {
        value_editor::shaped_property(ui, &row, &mut value, salt)
    } else {
        value_editor::named_property(ui, &row, &mut value, salt)
    };
    if outcome.changed {
        *pending = Some(Pending::ScriptProperty { index: card.index, name: name.to_owned(), value: Some(value) });
    }
    if reset {
        *pending = Some(Pending::ScriptProperty { index: card.index, name: name.to_owned(), value: None });
    }
    outcome
}

/// Draws a script's layout items: properties with their options, groups, buttons and notes, each
/// only while its condition holds.
fn layout_items(ui: &mut egui::Ui, card: &Card<'_>, items: &[InspectorItem], pending: &mut Option<Pending>, outcome: &mut value_editor::Outcome) {
    let t = theme::tokens(ui);
    for (i, item) in items.iter().enumerate() {
        if let Some(condition) = item.show_if()
            && !current_value(card, &condition.property).is_some_and(|v| condition.holds(&v))
        {
            continue;
        }
        match item {
            InspectorItem::Property(layout) => {
                let row = property_row(ui, card, &layout.name, Some(layout), pending);
                outcome.ended |= row.ended;
            }
            InspectorItem::Group { title, closed, items, .. } => {
                let id = ui.make_persistent_id(("script group", card.index, i, title.as_str()));
                egui::CollapsingHeader::new(egui::RichText::new(title).strong()).id_salt(id).default_open(!closed).show(ui, |ui| {
                    layout_items(ui, card, items, pending, outcome);
                });
            }
            InspectorItem::Button { label, message, hint, .. } => {
                let button = ui.add_enabled(card.playing, egui::Button::new(label.as_str()).min_size(egui::vec2(0.0, ROW_HEIGHT)));
                let button = if hint.is_empty() { button } else { button.on_hover_text(hint.as_str()) };
                if button.on_disabled_hover_text(tl("Sends its message while the game plays")).clicked() {
                    *pending = Some(Pending::Message(message.clone()));
                }
            }
            InspectorItem::Note { text, warning, .. } => {
                // A warning says so in words, not only in colour.
                let (shown, color) =
                    if *warning { (crate::i18n::tf("Warning: {message}", &[("message", text)]), t.warning) } else { (text.clone(), t.text_muted) };
                ui.add(egui::Label::new(egui::RichText::new(shown).color(color)).wrap());
            }
        }
    }
}

/// The names of the properties a layout places, groups' included.
fn placed(items: &[InspectorItem], out: &mut Vec<String>) {
    for item in items {
        match item {
            InspectorItem::Property(layout) => out.push(layout.name.clone()),
            InspectorItem::Group { items, .. } => placed(items, out),
            _ => {}
        }
    }
}

/// One script's properties: as its layout places them, then the rest one row each, then any saved
/// values it no longer declares.
fn script_properties(ui: &mut egui::Ui, card: &Card<'_>, pending: &mut Option<Pending>) -> value_editor::Outcome {
    let t = theme::tokens(ui);
    let mut outcome = value_editor::Outcome::default();
    let (declared, script) = (card.declared, card.script);
    if declared.is_empty() && script.properties.is_empty() && card.layout.is_empty() {
        ui.label(egui::RichText::new(tl("This script declares no properties.")).color(t.text_muted));
        return outcome;
    }
    layout_items(ui, card, card.layout, pending, &mut outcome);
    let mut shown = Vec::new();
    placed(card.layout, &mut shown);
    let rest: Vec<String> = declared
        .iter()
        .map(|p| p.name.clone())
        .chain(script.properties.keys().filter(|n| !declared.iter().any(|p| p.name == **n)).cloned())
        .filter(|n| !shown.contains(n))
        .collect();
    for name in rest {
        let row = property_row(ui, card, &name, None, pending);
        outcome.ended |= row.ended;
    }
    outcome
}

fn apply(editor: &mut Editor, id: bayleaf_core::StableId, pending: Option<Pending>) {
    match pending {
        Some(Pending::Prefab(command)) => {
            editor.dispatch(command, &json!({ "id": id }), None);
        }
        Some(Pending::Set { component, value }) => {
            let key = format!("set:{id}:{component}:{}", editor.gesture);
            editor.dispatch("scene.component.set", &json!({ "id": id, "component": component, "value": value }), Some(&key));
        }
        Some(Pending::Add(component)) => {
            editor.dispatch("scene.component.add", &json!({ "id": id, "component": component }), None);
        }
        Some(Pending::Remove(component)) => {
            editor.dispatch("scene.component.remove", &json!({ "id": id, "component": component }), None);
        }
        Some(Pending::Reset { component, script }) => {
            let result = editor.dispatch("scene.component.reset", &json!({ "id": id, "component": component, "script": script }), None);
            // Say which values came back.
            if let Some(source) = result.as_ref().and_then(|r| r["source"].as_str()) {
                editor.status = crate::i18n::tf("Reset to the values in {file}", &[("file", source)]);
            } else if result.is_some() {
                editor.status = tl("Reset to the defaults").to_owned();
            }
        }
        Some(Pending::AddScript(module)) => {
            editor.dispatch("scene.script.add", &json!({ "id": id, "module": module }), None);
        }
        Some(Pending::RemoveScript(index)) => {
            editor.dispatch("scene.script.remove", &json!({ "id": id, "index": index }), None);
        }
        Some(Pending::OpenPrefab(source)) => {
            editor.dispatch("prefab.open", &json!({ "path": source }), None);
        }
        Some(Pending::Message(name)) => {
            editor.dispatch("play.message", &json!({ "id": id, "name": name }), None);
        }
        Some(Pending::EditScript(path)) => edit_script(editor, &path),
        Some(Pending::Command(command, params)) => {
            editor.dispatch(command, &params, None);
        }
        Some(Pending::SetActive(on)) => crate::hierarchy::set_active(editor, &[id], on),
        Some(Pending::PluginCommand(command, params)) => crate::plugin_parts::run(editor, &command, &params),
        Some(Pending::Select(object)) => editor.select_only(Some(object)),
        Some(Pending::Drag(command, params)) => {
            let key = format!("drag:{id}:{command}:{}", editor.gesture);
            editor.dispatch(command, &params, Some(&key));
        }
        Some(Pending::Spline(ask)) => {
            let key = ask.drag.then(|| format!("drag:{id}:{}:{}", ask.command, editor.gesture));
            // Read out once the command has run: what it did, or why it could not.
            match editor.dispatch(ask.command, &ask.params, key.as_deref()) {
                Some(result) => {
                    if let Some(said) = ask.said {
                        editor.spline.said = said(&result);
                    }
                }
                None => editor.spline.said = editor.status.clone(),
            }
        }
        Some(Pending::Brush(ask)) => {
            // Read out once the command has run: what it did, or why it could not.
            let done = editor.dispatch(ask.command, &ask.params, None).is_some();
            editor.terrain_brush.said = if done { ask.done } else { editor.status.clone() };
        }
        Some(Pending::Preview(command, mut params)) => {
            if let Some(object) = params.as_object_mut() {
                object.insert("id".to_owned(), json!(id));
            }
            editor.dispatch(command, &params, None);
        }
        Some(Pending::ScriptProperty { index, name, value }) => {
            let key = format!("script property:{id}:{index}:{name}:{}", editor.gesture);
            editor.dispatch("scene.script.setProperty", &json!({ "id": id, "index": index, "name": name, "value": value }), Some(&key));
        }
        None => {}
    }
}

/// A layer's name as the editor shows it: the built-in ones translated, the project's as written,
/// and a layer without one by its number.
pub(crate) fn layer_name(layer: u8, layers: &[(u8, String)]) -> String {
    match layers.iter().find(|(n, _)| *n == layer) {
        Some((n, name)) if usize::from(*n) < bayleaf_engine::layers::BUILT_IN.len() => tl(name).to_owned(),
        Some((_, name)) => name.clone(),
        None => crate::i18n::tf("Layer {n}", &[("n", &layer.to_string())]),
    }
}

/// The layer an object is on, chosen from the project's named layers (Project Settings > Layers);
/// gives the one chosen.
fn layer_row(ui: &mut egui::Ui, t: &theme::Tokens, layer: u8, layers: &[(u8, String)]) -> Option<u8> {
    let name_of = |n: u8| layer_name(n, layers);
    let mut chosen = None;
    value_editor::row(ui, t, "Layer", |ui, label, width| {
        let combo = craft_ui::ComboBox::from_id_salt("object layer").width(width).truncate().selected_text(name_of(layer)).show_ui(ui, |ui| {
            for (n, _) in layers {
                if ui.selectable_label(*n == layer, name_of(*n)).clicked() && *n != layer {
                    chosen = Some(*n);
                }
            }
        });
        combo.response.labelled_by(label).on_hover_text(tl("Which objects this one meets, and which rays and areas find it: Project Settings > Layers"));
    });
    chosen
}

/// Centred title and hint for a panel with nothing to show.
pub(crate) fn empty_state(ui: &mut egui::Ui, title: &str, hint: &str) {
    let t = theme::tokens(ui);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).min(120.0));
        ui.label(egui::RichText::new(tl(title)).strong());
        ui.add(egui::Label::new(egui::RichText::new(tl(hint)).color(t.text_muted)).wrap());
    });
}

/// A field that holds a file path, picked from the project's files instead of typed.
pub(crate) struct FileField {
    pub(crate) component: &'static str,
    pub(crate) field: &'static str,
    pub(crate) label: &'static str,
    /// What an empty choice means, e.g. "None (colour above)".
    pub(crate) none: &'static str,
    /// Said when the project has no files of the kind.
    pub(crate) no_files: &'static str,
    pub(crate) files: Vec<String>,
    /// Why the chosen file does not load, if it does not.
    pub(crate) problem: Option<String>,
    /// The file opens in the graph editor (materials).
    pub(crate) editable: bool,
}

/// One file field: a choice of the project's files, an Edit button for graphs, and a warning
/// when the chosen file does not load. Returns a new choice ("" for none).
pub(crate) fn file_row(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    field: &FileField,
    current: &str,
    base: &std::path::Path,
    open: &mut Option<std::path::PathBuf>,
) -> Option<String> {
    let files = &field.files;
    let mut chosen = None;
    crate::value_editor::row(ui, t, tl(field.label), |ui, label, width| {
        // Edit sits at the right edge and the list takes what is left of the value's own rect; a
        // long file name is cut short with an ellipsis (hover shows it all), never over the label.
        ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if field.editable && !current.is_empty() {
                let edit = ui.add(egui::Button::new(tl("Edit")).min_size(egui::vec2(0.0, ROW_HEIGHT)));
                ui.ctx().accesskit_node_builder(edit.id, |node| {
                    node.set_label(crate::i18n::tf("Edit {field}", &[("field", &tl(field.label).to_lowercase().to_string())]))
                });
                if edit.on_hover_text(tl("Open it in the graph editor")).clicked() {
                    *open = Some(base.join(current));
                }
            }
            // The project's files of the kind, searched in a popup; one dragged from the Project
            // panel chooses it too.
            let choice = crate::asset_picker::Choice { current, files, none: Some(field.none), no_files: field.no_files };
            let width = (ui.available_width() - 1.0).max(16.0);
            let (list, picked) = crate::asset_picker::pick(ui, (field.component, field.field), &choice, |path| files.iter().any(|f| f == path), width);
            list.labelled_by(label);
            chosen = picked;
        });
    });
    if let Some(problem) = &field.problem {
        ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tf("Warning: {problem}", &[("problem", &problem.to_string())])).color(t.warning)).wrap());
    }
    chosen.filter(|c| c != current)
}

/// The file fields of `id`'s components, with the project's files of each kind and whether the
/// chosen file loads.
fn file_fields(editor: &mut Editor, id: bayleaf_core::StableId, base: &std::path::Path) -> Vec<FileField> {
    use bayleaf_engine::scene::components::{AudioSource, GameRules, InputMap, Mesh, Sprite, StreamedArea};
    let scene = editor.session.scene();
    let mesh = scene.get::<Mesh>(id).cloned();
    let sprite = scene.get::<Sprite>(id).cloned();
    let decal = scene.get::<bayleaf_engine::scene::components::Decal>(id).cloned();
    let input_map = scene.get::<InputMap>(id).cloned();
    let rules = scene.get::<GameRules>(id).is_some();
    let audio = scene.get::<AudioSource>(id).cloned();
    let camera = scene.get::<bayleaf_engine::scene::components::Camera>(id).cloned();
    let emitter = scene.get::<bayleaf_engine::scene::components::ParticleEmitter>(id).cloned();
    let interface = scene.get::<bayleaf_engine::scene::components::Interface>(id).cloned();
    let streamed = scene.get::<StreamedArea>(id).cloned();
    let effects_area = scene.get::<bayleaf_engine::scene::components::EffectsArea>(id).cloned();
    let keyframes = scene.get::<bayleaf_engine::scene::components::KeyframeAnimation>(id).cloned();
    let label = scene.get::<bayleaf_engine::scene::components::TextLabel>(id).cloned();
    let camera_picture = scene.get::<bayleaf_engine::scene::components::CameraPicture>(id).cloned();
    let mut fields = Vec::new();
    if let Some(picture) = camera_picture {
        let problem =
            (!picture.picture.is_empty()).then(|| bayleaf_render::assets::picture::PictureFile::load(&base.join(&picture.picture)).err()).flatten().or_else(
                || (picture.on && picture.picture.is_empty()).then(|| tl("Choose the Camera Picture it draws into; until then it draws nothing").to_owned()),
            );
        fields.push(FileField {
            component: "cameraPicture",
            field: "picture",
            label: "Picture",
            none: "None (draws nothing)",
            no_files: "No Camera Pictures (.bpicture) in the project folder; make one with Create > Rendering > Camera Picture",
            files: editor.project.picture_files(),
            problem,
            editable: false,
        });
    }
    if let Some(label) = label {
        let missing = !label.font.is_empty() && !base.join(&label.font).is_file();
        fields.push(FileField {
            component: "textLabel",
            field: "font",
            label: "Font",
            none: "The game's font",
            no_files: "No font files (TTF, OTF) in the project folder; the game's font is used",
            files: editor.project.font_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &label.font.to_string())])),
            editable: false,
        });
    }
    if let Some(keyframes) = keyframes {
        let missing = !keyframes.animation.is_empty() && !base.join(&keyframes.animation).is_file();
        fields.push(FileField {
            component: "keyframeAnimation",
            field: "animation",
            label: "Animation",
            none: "None (plays nothing)",
            no_files: "No .btimeline files in the project folder",
            files: editor.project.keyframe_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &keyframes.animation.to_string())])),
            editable: false,
        });
    }
    if let Some(interface) = interface {
        let missing = !interface.layout.is_empty() && !base.join(&interface.layout).is_file();
        fields.push(FileField {
            component: "interface",
            field: "layout",
            label: "Layout",
            none: "None (shows nothing)",
            no_files: "No .bui files in the project folder",
            files: editor.project.interface_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &interface.layout.to_string())])),
            editable: false,
        });
    }
    if let Some(emitter) = emitter {
        let missing = |path: &str| (!path.is_empty() && !base.join(path).is_file()).then(|| crate::i18n::tf("{file} is not there", &[("file", path)]));
        fields.push(FileField {
            component: "particleEmitter",
            field: "image",
            label: "Image",
            none: "None (a soft dot)",
            no_files: "No PNG or JPEG images in the project folder",
            files: editor.project.image_files(),
            problem: missing(&emitter.image),
            editable: false,
        });
        fields.push(FileField {
            component: "particleEmitter",
            field: "material",
            label: "Material",
            none: "None (colour and image)",
            no_files: "No .bmaterial files in the project folder",
            files: editor.project.material_files(),
            problem: missing(&emitter.material),
            editable: true,
        });
    }
    if let Some(animation) = scene.get::<bayleaf_engine::scene::components::ModelAnimation>(id) {
        let missing = !animation.states.is_empty() && !base.join(&animation.states).is_file();
        fields.push(FileField {
            component: "modelAnimation",
            field: "states",
            label: "States",
            none: "None (plays the animation above)",
            no_files: "No .banim files in the project folder",
            files: editor.project.animation_states_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &animation.states.to_string())])),
            editable: true,
        });
    }
    if let Some(tree) = scene.get::<bayleaf_engine::scene::components::BehaviourTree>(id) {
        let missing = !tree.tree.is_empty() && !base.join(&tree.tree).is_file();
        fields.push(FileField {
            component: "behaviourTree",
            field: "tree",
            label: "Tree",
            none: "None",
            no_files: "No .bbehaviour files in the project folder",
            files: editor.project.behaviour_tree_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &tree.tree.to_string())])),
            editable: true,
        });
    }
    if let Some(camera) = camera {
        let missing = !camera.post_processing.is_empty() && !base.join(&camera.post_processing).is_file();
        fields.push(FileField {
            component: "camera",
            field: "postProcessing",
            label: "Post-processing",
            none: "The scene's",
            no_files: "No .bpost files in the project folder",
            files: editor.project.post_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &camera.post_processing.to_string())])),
            editable: false,
        });
    }
    if let Some(source) = audio {
        let missing = !source.clip.is_empty() && !base.join(&source.clip).is_file();
        fields.push(FileField {
            component: "audioSource",
            field: "clip",
            label: "Clip",
            none: "None (silent)",
            no_files: "No sound files (WAV, Ogg Vorbis, MP3…) in the project folder",
            files: editor.project.sound_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &source.clip.to_string())])),
            editable: false,
        });
    }
    if let Some(terrain) = scene.get::<bayleaf_engine::scene::terrain::Terrain>(id) {
        let missing = !terrain.heights.is_empty() && !base.join(&terrain.heights).is_file();
        fields.push(FileField {
            component: "terrain",
            field: "heights",
            label: "Height Map",
            none: "None (flat; the button below makes one)",
            no_files: "No height maps (.bterrain) in the project folder",
            files: editor.project.height_map_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &terrain.heights.to_string())])),
            editable: false,
        });
    }
    if let Some(area) = streamed {
        let missing = !area.scene.is_empty() && !base.join(&area.scene).is_file();
        fields.push(FileField {
            component: "streamedArea",
            field: "scene",
            label: "Scene",
            none: "None (stays empty)",
            no_files: "No .bscene files in the project folder",
            files: editor.project.scene_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &area.scene.to_string())])),
            editable: false,
        });
    }
    if let Some(area) = effects_area {
        let missing = !area.post_processing.is_empty() && !base.join(&area.post_processing).is_file();
        fields.push(FileField {
            component: "effectsArea",
            field: "postProcessing",
            label: "Post-processing",
            none: "None (changes nothing)",
            no_files: "No .bpost files in the project folder",
            files: editor.project.post_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &area.post_processing.to_string())])),
            editable: false,
        });
    }
    if rules {
        fields.push(FileField {
            component: "gameRules",
            field: "playerPrefab",
            label: "Player Prefab",
            none: "None (the scene's own player)",
            no_files: "No .bprefab files in the project folder",
            files: editor.project.prefab_files(),
            problem: None,
            editable: false,
        });
    }
    if let Some(collider) = scene.get::<bayleaf_engine::scene::components::Collider>(id).cloned()
        && (collider.shape.from_model() || !collider.model.is_empty())
    {
        // A Mesh or Convex collider takes its shape from this model, else from the object's Mesh's.
        let problem = match collider.model_path(mesh.as_ref()) {
            Some(path) => editor.scene_view.assets.model_node(&base.join(path), collider.model_node(mesh.as_ref())).err(),
            None if collider.shape.from_model() => {
                Some(crate::i18n::tl("No model here or on the object's Mesh: physics makes it a box of its size").to_owned())
            }
            None => None,
        };
        fields.push(FileField {
            component: "collider",
            field: "model",
            label: "Model",
            none: "None (the object's Mesh model)",
            no_files: "No models (.glb, .gltf, .obj, .fbx) in the project folder",
            files: editor.project.model_files(),
            problem,
            editable: false,
        });
    }
    if let Some(mesh) = mesh {
        let material = (!mesh.material.is_empty()).then(|| editor.scene_view.materials.get(&base.join(&mesh.material)).err()).flatten();
        fields.push(FileField {
            component: "mesh",
            field: "material",
            label: "Material",
            none: "None (colour above)",
            no_files: "No .bmaterial files in the project folder",
            files: editor.project.material_files(),
            problem: material,
            editable: true,
        });
        let model = (!mesh.model.is_empty()).then(|| editor.scene_view.assets.model_node(&base.join(&mesh.model), &mesh.node).err()).flatten();
        // A basic shape's file the project lacks: the engine's own copy is shown instead.
        let model = match bayleaf_engine::scene::components::Shape::of_model(&mesh.model) {
            Some(shape) if model.is_some() => Some(if base.join(&mesh.model).exists() {
                crate::i18n::tf("{file} cannot be read: the engine's own {shape} is shown", &[("file", &mesh.model), ("shape", crate::i18n::tl(shape.label()))])
            } else {
                crate::i18n::tf("{file} is not there: the engine's own {shape} is shown", &[("file", &mesh.model), ("shape", crate::i18n::tl(shape.label()))])
            }),
            _ => model,
        };
        fields.push(FileField {
            component: "mesh",
            field: "model",
            label: "Model",
            none: "None (a cube)",
            no_files: "No models (.glb, .gltf, .obj, .fbx) in the project folder",
            files: editor.project.model_files(),
            problem: model,
            editable: false,
        });
    }
    if let Some(animation) = scene.get::<bayleaf_engine::scene::components::SpriteAnimation>(id).cloned() {
        let problem = (!animation.sheet.is_empty())
            .then(|| bayleaf_engine::scene::tiles::TileSet::load(&base.join(&animation.sheet)).err().map(|e| e.to_string()))
            .flatten();
        fields.push(FileField {
            component: "spriteAnimation",
            field: "sheet",
            label: "Sheet",
            none: "None (the sprite's own image)",
            no_files: "No .btileset files in the project folder",
            files: editor.project.tileset_files(),
            problem,
            editable: false,
        });
        let missing = !animation.states.is_empty() && !base.join(&animation.states).is_file();
        fields.push(FileField {
            component: "spriteAnimation",
            field: "states",
            label: "States",
            none: "None (plays the clip below)",
            no_files: "No .banim files in the project folder",
            files: editor.project.animation_states_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &animation.states.to_string())])),
            editable: true,
        });
    }
    if let Some(map) = scene.get::<bayleaf_engine::scene::components::TileMap>(id).cloned() {
        let problem =
            (!map.tile_set.is_empty()).then(|| bayleaf_engine::scene::tiles::TileSet::load(&base.join(&map.tile_set)).err().map(|e| e.to_string())).flatten();
        fields.push(FileField {
            component: "tileMap",
            field: "tileSet",
            label: "Tile Set",
            none: "None (plain colour)",
            no_files: "No .btileset files in the project folder",
            files: editor.project.tileset_files(),
            problem,
            editable: false,
        });
    }
    if let Some(sprite) = sprite {
        let image = (!sprite.image.is_empty()).then(|| editor.scene_view.assets.image(&base.join(&sprite.image)).err()).flatten();
        fields.push(FileField {
            component: "sprite",
            field: "image",
            label: "Image",
            none: "None (plain colour)",
            no_files: "No .png files or Camera Pictures in the project folder",
            files: editor.project.shown_image_files(),
            problem: image,
            editable: false,
        });
        let normal = (!sprite.normal.is_empty()).then(|| editor.scene_view.assets.image(&base.join(&sprite.normal)).err()).flatten();
        fields.push(FileField {
            component: "sprite",
            field: "normal",
            label: "Normal Map",
            none: "None (flat)",
            no_files: "No .png files in the project folder",
            files: editor.project.image_files(),
            problem: normal,
            editable: false,
        });
        // A material the 2D path cannot draw is said here, as the sprite is drawn without it.
        let material =
            (!sprite.material.is_empty()).then(|| editor.scene_view.materials.get(&base.join(&sprite.material)).and_then(|m| m.in_2d()).err()).flatten();
        fields.push(FileField {
            component: "sprite",
            field: "material",
            label: "Material",
            none: "None (colour and image above)",
            no_files: "No .bmaterial files in the project folder",
            files: editor.project.material_files(),
            problem: material,
            editable: true,
        });
    }
    if let Some(decal) = decal {
        let image = (!decal.image.is_empty()).then(|| editor.scene_view.assets.image(&base.join(&decal.image)).err()).flatten();
        fields.push(FileField {
            component: "decal",
            field: "image",
            label: "Image",
            none: "None (plain colour)",
            no_files: "No .png files in the project folder",
            files: editor.project.image_files(),
            problem: image,
            editable: false,
        });
    }
    if let Some(bend) = scene.get::<bayleaf_engine::scene::spline::BendAlongSpline>(id).cloned() {
        let model = (!bend.model.is_empty()).then(|| editor.scene_view.assets.model(&base.join(&bend.model)).err()).flatten();
        // A basic shape's file the project lacks: the engine's own copy is bent instead.
        let model = match bayleaf_engine::scene::components::Shape::of_model(&bend.model) {
            Some(shape) if model.is_some() && !base.join(&bend.model).exists() => Some(crate::i18n::tf(
                "{file} is not there: the engine's own {shape} is bent",
                &[("file", &bend.model), ("shape", crate::i18n::tl(shape.label()))],
            )),
            _ => model,
        };
        fields.push(FileField {
            component: "bendAlongSpline",
            field: "model",
            label: "Model",
            none: "None (draws nothing)",
            no_files: "No models (.glb, .gltf, .obj, .fbx) in the project folder",
            files: editor.project.model_files(),
            problem: model,
            editable: false,
        });
        let material = (!bend.material.is_empty()).then(|| editor.scene_view.materials.get(&base.join(&bend.material)).err()).flatten();
        fields.push(FileField {
            component: "bendAlongSpline",
            field: "material",
            label: "Material",
            none: "None (the model's own, tinted by the colour)",
            no_files: "No .bmaterial files in the project folder",
            files: editor.project.material_files(),
            problem: material,
            editable: true,
        });
    }
    if let Some(component) = input_map {
        let missing = !component.asset.is_empty() && !base.join(&component.asset).is_file();
        fields.push(FileField {
            component: "inputMap",
            field: "asset",
            label: "Asset",
            none: "None (the project's Input Map)",
            no_files: "No .binput files in the project folder",
            files: editor.project.input_map_files(),
            problem: missing.then(|| crate::i18n::tf("{file} is not there", &[("file", &component.asset.to_string())])),
            editable: true,
        });
    }
    fields
}

/// What the Model Animation card's clip preview shows: the model's clips and lengths, and the
/// preview playing now, if any.
struct Preview {
    clips: Vec<(String, f32)>,
    current: Option<bayleaf_engine::animation::PreviewState>,
}

/// The preview of `id`'s Model Animation, outside play mode, when its model has clips.
fn preview_of(editor: &mut Editor, id: bayleaf_core::StableId, base: &std::path::Path) -> Option<Preview> {
    if editor.session.is_playing() {
        return None;
    }
    let scene = editor.session.scene();
    scene.get::<bayleaf_engine::scene::components::ModelAnimation>(id)?;
    let model = scene.get::<bayleaf_engine::scene::components::Mesh>(id)?.model.clone();
    if model.is_empty() {
        return None;
    }
    let data = editor.scene_view.assets.model(&base.join(&model)).ok()?;
    let clips: Vec<(String, f32)> = data.skeleton.as_ref()?.animations.iter().map(|a| (a.name.clone(), a.duration)).collect();
    if clips.is_empty() {
        return None;
    }
    Some(Preview { clips, current: editor.session.animation_preview(id) })
}

/// The clip preview's rows: which clip, play or pause, stop, and a time to scrub. Gives the
/// command to send, if any.
fn preview_rows(ui: &mut egui::Ui, t: &theme::Tokens, preview: &Preview) -> Option<Pending> {
    let mut out = None;
    let clip = preview.current.as_ref().map_or_else(|| preview.clips.first().map(|c| c.0.clone()).unwrap_or_default(), |c| c.clip.clone());
    let duration = preview.clips.iter().find(|c| c.0 == clip).map_or(0.0, |c| c.1);
    let playing = preview.current.as_ref().is_some_and(|c| c.playing);
    crate::value_editor::row(ui, t, "Preview", |ui, label, width| {
        craft_ui::ComboBox::from_id_salt("animation preview clip")
            .width(width)
            .truncate()
            .selected_text(egui::RichText::new(&clip).color(t.text))
            .show_ui(ui, |ui| {
                for (name, _) in &preview.clips {
                    if ui.selectable_label(*name == clip, name).clicked() && *name != clip {
                        out = Some(Pending::Preview("animation.preview", json!({ "clip": name, "time": 0.0, "playing": playing })));
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(tl("The clip shown on the model in the scene view, without play mode"));
    });
    ui.horizontal(|ui| {
        let (text, hint) = if playing { ("Pause", "Hold the clip where it is") } else { ("Play", "Play the clip on the model, looping") };
        if ui.add(egui::Button::new(tl(text)).min_size(egui::vec2(0.0, ROW_HEIGHT))).on_hover_text(tl(hint)).clicked() {
            out = Some(Pending::Preview("animation.preview", json!({ "clip": clip, "playing": !playing })));
        }
        let stop = ui.add_enabled(preview.current.is_some(), egui::Button::new(tl("Stop")).min_size(egui::vec2(0.0, ROW_HEIGHT)));
        if stop.on_hover_text(tl("End the preview; the model shows its Model Animation again")).clicked() {
            out = Some(Pending::Preview("animation.preview.stop", json!({})));
        }
    });
    if duration > 0.0 {
        let mut time = preview.current.as_ref().map_or(0.0, |c| c.time.rem_euclid(duration));
        crate::value_editor::row(ui, t, "Time", |ui, label, width| {
            ui.spacing_mut().slider_width = (width - 64.0).max(40.0);
            let slider = ui.add(egui::Slider::new(&mut time, 0.0..=duration).suffix(" s").max_decimals(2)).labelled_by(label);
            if slider.changed() {
                out = Some(Pending::Preview("animation.preview", json!({ "clip": clip, "time": time, "playing": false })));
            }
        });
    }
    out
}

/// The rows of a mesh's morph targets: each with its weight, the file's (shown muted) until a
/// weight of its own holds it, and a button giving a held one back to the animations and the
/// file. Returns the mesh's new `morphs` when one changed, and whether a drag ended.
/// While playing, what the object's behaviour tree holds now: each tree value's name and value as
/// shown; `None` outside play, and an empty list when its tree does not run.
fn tree_values(editor: &Editor, id: bayleaf_core::StableId) -> Option<Vec<(String, String)>> {
    if !editor.session.is_playing() {
        return None;
    }
    editor.session.scene().get::<bayleaf_engine::scene::components::BehaviourTree>(id).filter(|t| !t.tree.is_empty())?;
    let report = editor.session.behaviour_report(id);
    let values = report.as_ref().and_then(|r| r["values"].as_object());
    let type_of = |name: &str| report.as_ref().and_then(|r| r["types"][name].as_str());
    Some(values.into_iter().flatten().map(|(name, value)| (name.clone(), crate::behaviour_panel::shown(editor, value, type_of(name)))).collect())
}

/// The joint of one of an object's skeleton bodies and how far it turns.
struct BoneLimit {
    joint: String,
    limited: bool,
    lower: f32,
    upper: f32,
}

/// The joints of object `id`'s skeleton bodies (its children with a Bone Body and a Joint), by
/// joint name.
fn bone_limits(editor: &Editor, id: bayleaf_core::StableId) -> Vec<BoneLimit> {
    use bayleaf_engine::scene::components::{BoneBody, Joint, SkeletonBodies};
    let scene = editor.session.scene();
    if scene.get::<SkeletonBodies>(id).is_none() {
        return Vec::new();
    }
    let mut limits: Vec<BoneLimit> = scene
        .children(Some(id))
        .iter()
        .filter_map(|c| {
            let joint = scene.get::<Joint>(*c)?;
            Some(BoneLimit { joint: scene.get::<BoneBody>(*c)?.joint.clone(), limited: joint.limited, lower: joint.lower, upper: joint.upper })
        })
        .collect();
    limits.sort_by(|a, b| a.joint.cmp(&b.joint));
    limits
}

/// The Skeleton Bodies card's rows: how far each body's joint turns, each way, in degrees, changed
/// through Set Skeleton Body Limits. Returns the change to make, and whether a drag ended.
fn bone_limit_rows(ui: &mut egui::Ui, t: &theme::Tokens, id: bayleaf_core::StableId, limits: &[BoneLimit]) -> (Option<Pending>, bool) {
    use crate::drag_wrap::WrapDrag as _;
    ui.add_space(4.0);
    ui.label(egui::RichText::new(tl("Joint Limits")).strong());
    if limits.is_empty() {
        let text = tl("No bodies are joined yet: Make Bodies makes them, each joint turning as far as its kind of bone does.");
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.text_muted)).wrap());
        return (None, false);
    }
    let (mut asked, mut ended) = (None, false);
    egui::Grid::new("skeleton body limits").num_columns(3).striped(true).show(ui, |ui| {
        ui.label(egui::RichText::new(tl("Joint")).color(t.text_muted));
        let lower_head = ui.label(egui::RichText::new(tl("Lower")).color(t.text_muted)).id;
        let upper_head = ui.label(egui::RichText::new(tl("Upper")).color(t.text_muted)).id;
        ui.end_row();
        for limit in limits {
            let colour = if limit.limited { t.text } else { t.text_muted };
            let label = ui.label(egui::RichText::new(&limit.joint).color(colour)).id;
            let hint = if limit.limited {
                crate::i18n::tf("How far the joint of {joint} turns each way, in degrees", &[("joint", &limit.joint)])
            } else {
                crate::i18n::tf("The joint of {joint} turns freely: its Joint is not limited", &[("joint", &limit.joint)])
            };
            let (mut lower, mut upper) = (limit.lower, limit.upper);
            let mut field = |ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, head: egui::Id| {
                let response = ui
                    .add(egui::DragValue::new(value).range(range).speed(0.5).max_decimals(1).suffix("°"))
                    .wrap_drag()
                    .labelled_by(label)
                    .labelled_by(head)
                    .on_hover_text(&hint);
                ended |= response.drag_stopped() || response.lost_focus();
                response.changed()
            };
            let lower_changed = field(ui, &mut lower, -180.0..=limit.upper, lower_head);
            let upper_changed = field(ui, &mut upper, limit.lower..=180.0, upper_head);
            if (lower_changed || upper_changed) && lower.is_finite() && upper.is_finite() {
                asked = Some(Pending::Drag("skeleton.bodies.limit.set", json!({ "id": id, "joint": limit.joint, "lower": lower, "upper": upper })));
            }
            ui.end_row();
        }
    });
    (asked, ended)
}

/// The Behaviour Tree card's rows at play: the tree's values now, read only.
fn tree_value_rows(ui: &mut egui::Ui, t: &theme::Tokens, values: &[(String, String)]) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(tl("Tree Values Now")).strong());
    if values.is_empty() {
        let text = tl("This tree holds no values, or it does not run: the console says why.");
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.text_muted)).wrap());
        return;
    }
    egui::Grid::new("tree values in the inspector").num_columns(2).striped(true).show(ui, |ui| {
        for (name, value) in values {
            ui.label(egui::RichText::new(name).color(t.text_muted));
            ui.add(egui::Label::new(egui::RichText::new(value).color(t.text)).wrap());
            ui.end_row();
        }
    });
}

/// What a Saved Object's card offers to keep when it keeps only some: the object's other
/// components (name and label) and the single-value properties its scripts have.
#[derive(Default)]
struct SavedChoices {
    components: Vec<(String, String)>,
    properties: Vec<String>,
}

fn saved_choices(components: &[(&'static str, Value)], kinds: &[bayleaf_engine::scene::registry::ComponentKind], cards: &[ScriptCard]) -> SavedChoices {
    if !components.iter().any(|(name, _)| *name == "savedObject") {
        return SavedChoices::default();
    }
    let kept = bayleaf_engine::scene::components::SavedObject::default();
    let components = components
        .iter()
        .filter(|(name, _)| !matches!(*name, "name" | "layer" | "prefab") && kept.keeps_component(name))
        .map(|(name, _)| ((*name).to_owned(), kinds.iter().find(|k| k.name == *name).map_or(*name, |k| k.label).to_owned()))
        .collect();
    let mut properties: Vec<String> = Vec::new();
    for card in cards {
        let declared = card.declared.as_deref().unwrap_or_default();
        let single = declared.iter().filter(|p| p.shape == bayleaf_engine::scene::components::PropertyShape::Single).map(|p| p.name.clone());
        for name in single.chain(card.script.properties.keys().cloned()) {
            if !properties.contains(&name) {
                properties.push(name);
            }
        }
    }
    SavedChoices { components, properties }
}

/// The lists of a Saved Object's card that keeps only some components or script properties: a
/// check box for each the object has, and for each the list names that it no longer has. Returns
/// the new value when one changed.
fn saved_object_rows(ui: &mut egui::Ui, t: &theme::Tokens, value: &Value, choices: &SavedChoices) -> Option<Value> {
    let mut changed = None;
    let properties: Vec<(String, String)> = choices.properties.iter().map(|p| (p.clone(), p.clone())).collect();
    let lists = [
        ("allComponents", "components", "Components to Keep", "This object has no other components.", &choices.components),
        ("allProperties", "properties", "Properties to Keep", "This object's scripts have no properties a save keeps.", &properties),
    ];
    for (all, list, heading, none, offered) in lists {
        if value[all].as_bool().unwrap_or(true) {
            continue;
        }
        let listed: Vec<String> = value[list].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        let mut options = offered.clone();
        for name in listed.iter().filter(|name| !offered.iter().any(|(n, _)| n == *name)) {
            options.push((name.clone(), name.clone()));
        }
        ui.add_space(4.0);
        ui.label(egui::RichText::new(tl(heading)).strong());
        if options.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(tl(none)).small().color(t.text_muted)).wrap());
        }
        for (name, label) in &options {
            let mut on = listed.contains(name);
            if ui.checkbox(&mut on, tl(label)).changed() {
                let mut names = listed.clone();
                if on {
                    names.push(name.clone());
                } else {
                    names.retain(|n| n != name);
                }
                let mut next = value.clone();
                next[list] = json!(names);
                changed = Some(next);
            }
        }
    }
    changed
}

/// The note under a reflection component's fields on what it costs and where it works; on a shiny
/// mesh's card that reflects no pictures of its own (`left_out`), why.
fn reflection_note(ui: &mut egui::Ui, t: &crate::theme::Tokens, component: &str, value: &Value, left_out: Option<bayleaf_render::LeftOut>) {
    if component == "mesh"
        && let Some(why) = left_out
    {
        object_reflection_note(ui, t, why);
        return;
    }
    let (text, color) = match component {
        "reflectionVolume" if value["update"] == "everyFrame" => (
            tl("Every Frame draws the scene six times more each frame for this volume: keep it for volumes where things move, and their resolution low."),
            t.warning,
        ),
        "cameraPicture" => (
            tl(
                "Draws what this camera sees into the picture, before the frame, for materials, sprites and interface images that show it. Up to 4 Camera Pictures draw a frame; inside its own picture, a picture shows as it was last drawn.",
            ),
            t.text_muted,
        ),
        "flatMirror" => (
            tl(
                "For flat shapes only: draws the scene again each frame, mirrored in the shape's flat side that faces the camera. Up to 2 mirrors draw a frame, and mirrors do not show other mirrors.",
            ),
            t.text_muted,
        ),
        _ => return,
    };
    ui.add(egui::Label::new(egui::RichText::new(text).small().color(color)).wrap());
}

/// The note on a shiny mesh's card when it reflects Scene Reflections or a Reflection Volume's
/// pictures rather than pictures of its own (Object Reflections), and why.
fn object_reflection_note(ui: &mut egui::Ui, t: &crate::theme::Tokens, why: bayleaf_render::LeftOut) {
    let text = match why {
        bayleaf_render::LeftOut::TooLarge => tl(
            "Reflects Scene Reflections, not pictures of its own (Object Reflections): it is too large to be pictured from its middle. A Reflection Volume or a Flat Mirror shows its surroundings more truly.",
        )
        .to_owned(),
        bayleaf_render::LeftOut::TooMany => crate::i18n::tf(
            "Reflects Scene Reflections, not pictures of its own (Object Reflections): {most} other shiny objects have them. One that has them keeps them until another shows {times} times larger in the Scene view, so this one takes a place only once it shows that much larger than one of them.",
            &[("most", &bayleaf_render::MAX_OBJECT_REFLECTIONS.to_string()), ("times", &bayleaf_render::OBJECT_REFLECTION_HOLD.to_string())],
        ),
        bayleaf_render::LeftOut::InVolume => {
            tl("Reflects the pictures of the Reflection Volume around it, not pictures of its own (Object Reflections).").to_owned()
        }
    };
    ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.text_muted)).wrap());
}

/// The button on a card whose component bakes something from the scene (light, walkable ground)
/// or makes objects from what it draws (a spread's copies): the command to run when it is pressed.
fn bake_button(ui: &mut egui::Ui, component: &str, params: Value) -> Option<Pending> {
    let (label, hover, command) = match component {
        "bakedLightArea" => {
            (tl("Bake Light"), tl("Works out the light inside the box from the scene as it stands and writes it to the baked file"), "light.bake")
        }
        "cameraPicture" => (tl("Draw Now"), tl("Draws the Camera Picture again with the next frame, whatever its refresh"), "picture.refresh"),
        "reflectionVolume" => {
            (tl("Capture Now"), tl("Draws the scene around the volume again now, for the shiny surfaces inside it to reflect"), "render.reflections.capture")
        }
        "navigationArea" => (
            tl("Bake Navigation"),
            tl("Works out where agents can walk inside the box from the scene's colliders and writes it to the baked file"),
            "navigation.bake",
        ),
        "spreadAlongSpline" => (
            tl("Turn Copies into Objects"),
            tl(
                "Makes each copy a child object, with a Mesh and a Collider or as a copy of the prefab, so it collides and can run scripts; the Spread Along Spline goes. One undo step",
            ),
            "spline.spread.makeObjects",
        ),
        "skeletonBodies" => (
            tl("Make Bodies"),
            tl("Makes a body for each bone of the model, joined to the one above it, in place of the bodies it had. One undo step"),
            "skeleton.bodies.make",
        ),
        _ => return None,
    };
    ui.add(egui::Button::new(label)).on_hover_text(hover).clicked().then_some(Pending::Command(command, params))
}

/// The rows a Mesh card shows below its fields: its model's morph targets, and its material's
/// properties. The change to make, and whether a drag or edit ended.
fn mesh_rows(
    ui: &mut egui::Ui,
    t: &crate::theme::Tokens,
    value: &Value,
    (model_morphs, morphs): (&[(String, f32)], Option<&Value>),
    (properties, images): (&[bayleaf_render::material::MaterialProperty], &[String]),
) -> (Option<Pending>, bool) {
    let mut asked = None;
    let mut ended = false;
    let mut set = |field: &str, made: Value| {
        let mut value = value.clone();
        value[field] = made;
        asked = Some(Pending::Set { component: "mesh", value });
    };
    if !properties.is_empty() {
        let (made, done) = material_rows(ui, t, properties, value.get("materialValues"), images, false);
        ended |= done;
        if let Some(made) = made {
            set("materialValues", made);
        }
    }
    if !model_morphs.is_empty() {
        let (made, done) = morph_rows(ui, t, model_morphs, morphs);
        ended |= done;
        if let Some(made) = made {
            set("morphs", made);
        }
    }
    (asked, ended)
}

/// The rows of a mesh's material's properties: each shows the mesh's own value, or the
/// material's (muted) where the mesh sets none, and Reset gives an own value back to the material.
/// A value the material does not take (it declares no such property, or one of another type) is said,
/// with Remove. A material variant's (`variant`) values over its base's are edited the same way.
/// Returns the values when they changed, and whether a drag or edit ended.
pub(crate) fn material_rows(
    ui: &mut egui::Ui,
    t: &crate::theme::Tokens,
    properties: &[bayleaf_render::material::MaterialProperty],
    held: Option<&Value>,
    images: &[String],
    variant: bool,
) -> (Option<Value>, bool) {
    use bayleaf_engine::graph::VariableType;
    let mut held: serde_json::Map<String, Value> = held.and_then(Value::as_object).cloned().unwrap_or_default();
    let (mut changed, mut ended) = (false, false);
    ui.add_space(4.0);
    ui.label(egui::RichText::new(tl("Material Properties")).strong());
    for property in properties {
        let name = property.name.as_str();
        ui.push_id(("material property", name), |ui| {
            ui.horizontal(|ui| {
                let own = held.get(name).filter(|v| property.ty.fits(v)).cloned();
                let label = ui.add_sized(
                    [110.0, crate::theme::ROW_HEIGHT],
                    egui::Label::new(egui::RichText::new(name).color(if own.is_some() { t.text } else { t.text_muted })).truncate(),
                );
                let hint = match (own.is_some(), variant) {
                    (true, false) => "{name}: this object's own value, over the material's",
                    (false, false) => "{name}: the material's value; change it to give this object its own",
                    (true, true) => "{name}: this variant's own value, over the base's",
                    (false, true) => "{name}: the base's value; change it to give this variant its own",
                };
                let hint = crate::i18n::tf(hint, &[("name", name)]);
                let label = label.on_hover_text(hint);
                let reset_room = if own.is_some() { 64.0 } else { 0.0 };
                let width = (ui.available_width() - reset_room).max(48.0);
                let mut shown = own.clone().unwrap_or_else(|| property.default.clone());
                let outcome = match property.ty {
                    VariableType::Number => {
                        let mut n = shown.as_f64().unwrap_or(0.0);
                        let response = match property.range {
                            Some([low, high]) => value_editor::ranged_field(ui, width, &mut n, (low, high), property.overridable, false),
                            None => {
                                use crate::drag_wrap::WrapDrag as _;
                                ui.add_sized([width, crate::theme::ROW_HEIGHT], egui::DragValue::new(&mut n).speed(0.02).max_decimals(3)).wrap_drag()
                            }
                        };
                        let response = response.labelled_by(label.id);
                        shown = json!(n);
                        value_editor::Outcome { changed: response.changed() && n.is_finite(), ended: response.drag_stopped() || response.lost_focus() }
                    }
                    VariableType::Vector => match &mut shown {
                        Value::Array(items) if items.len() == 3 => value_editor::edit_vector(ui, items, width),
                        _ => value_editor::Outcome::default(),
                    },
                    VariableType::Color => value_editor::edit_color(ui, &mut shown, label.id, width),
                    VariableType::Image => {
                        let current = shown.as_str().unwrap_or_default().to_owned();
                        // Without an image of its own the mesh takes the model's map, else none.
                        let none = if property.from_model.is_some() { "From the model" } else { "None" };
                        let choice = crate::asset_picker::Choice { current: &current, files: images, none: Some(none), no_files: "No images in the project" };
                        let (list, picked) =
                            crate::asset_picker::pick(ui, ("material property image", name), &choice, |path| images.iter().any(|f| f == path), width);
                        list.labelled_by(label.id);
                        let picked = picked.filter(|p| *p != current);
                        if let Some(picked) = &picked {
                            shown = json!(picked);
                        }
                        value_editor::Outcome { changed: picked.is_some(), ended: picked.is_some() }
                    }
                    _ => value_editor::Outcome::default(),
                };
                if outcome.changed {
                    held.insert(name.to_owned(), shown);
                    changed = true;
                }
                ended |= outcome.ended;
                if own.is_some() {
                    let gives_back = if variant { "Give {name} the base's value again" } else { "Give {name} back to the material" };
                    let reset = ui.button(tl("Reset")).on_hover_text(crate::i18n::tf(gives_back, &[("name", name)]));
                    ui.ctx().accesskit_node_builder(reset.id, |node| node.set_label(crate::i18n::tf("Reset {name}", &[("name", name)])));
                    if reset.clicked() {
                        held.remove(name);
                        changed = true;
                        ended = true;
                    }
                }
            });
        });
    }
    // Values kept from before the material changed: drawing leaves them out, so they are said.
    let unused: Vec<String> =
        held.iter().filter(|(name, value)| !properties.iter().any(|p| p.name == **name && p.ty.fits(value))).map(|(n, _)| n.clone()).collect();
    for name in unused {
        let declared = properties.iter().any(|p| p.name == name);
        let why = match (declared, variant) {
            (false, false) => "{name} is not used: the material declares no such property",
            (false, true) => "{name} is not used: the base declares no such property",
            (true, _) => "The kept value of {name} is not used: it is not of the property's type",
        };
        ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tf(why, &[("name", &name)])).small().color(t.warning)).wrap());
        let remove = ui.button(tl("Remove")).on_hover_text(crate::i18n::tf("Remove the kept value of {name}", &[("name", &name)]));
        ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(crate::i18n::tf("Remove the kept value of {name}", &[("name", &name)])));
        if remove.clicked() {
            held.remove(&name);
            changed = true;
            ended = true;
        }
    }
    (changed.then_some(Value::Object(held)), ended)
}

fn morph_rows(ui: &mut egui::Ui, t: &crate::theme::Tokens, model: &[(String, f32)], held: Option<&Value>) -> (Option<Value>, bool) {
    let mut held: serde_json::Map<String, Value> = held.and_then(Value::as_object).cloned().unwrap_or_default();
    let (mut changed, mut ended) = (false, false);
    ui.add_space(4.0);
    ui.label(egui::RichText::new(tl("Morph Targets")).strong());
    for (name, from_file) in model {
        ui.push_id(("morph", name.as_str()), |ui| {
            ui.horizontal(|ui| {
                let own = held.get(name).and_then(Value::as_f64).map(|w| w as f32);
                let mut weight = own.unwrap_or(*from_file);
                let label = ui.add_sized(
                    [110.0, 20.0],
                    egui::Label::new(egui::RichText::new(name.as_str()).color(if own.is_some() { t.text } else { t.text_muted })).truncate(),
                );
                let slider = ui.add(egui::Slider::new(&mut weight, 0.0..=1.0).clamping(egui::SliderClamping::Never).max_decimals(3));
                let hint = if own.is_some() {
                    crate::i18n::tf("{name}: held here, over the animations and the file", &[("name", name)])
                } else {
                    crate::i18n::tf("{name}: as the animations and the file set it; drag to hold it here", &[("name", name)])
                };
                let slider = slider.labelled_by(label.id).on_hover_text(hint);
                if slider.changed() && weight.is_finite() {
                    held.insert(name.clone(), Value::from(f64::from(weight.clamp(-100.0, 100.0))));
                    changed = true;
                }
                ended |= slider.drag_stopped() || slider.lost_focus();
                if own.is_some()
                    && ui.button(tl("Release")).on_hover_text(crate::i18n::tf("Give {name} back to the animations and the file", &[("name", name)])).clicked()
                {
                    held.remove(name);
                    changed = true;
                    ended = true;
                }
            });
        });
    }
    (changed.then_some(Value::Object(held)), ended)
}
