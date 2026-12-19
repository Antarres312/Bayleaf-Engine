//! Project Settings > Modules > Plugins: the project's plugins (`bayleaf_engine::plugins`), each
//! with whether it runs and why not, a switch to use it, how it runs in the editor, what it may
//! reach, and Build; a field to add one by its folder. Every change goes through the
//! `project.plugin.*` commands, so agents can do the same.

use bayleaf_engine::plugins::{Loaded, Mode};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};

/// One change asked for in the section, run after it is drawn.
enum Asked {
    Command(&'static str, Value),
}

/// The Plugins section. Runs what was asked through the commands.
pub(crate) fn section(editor: &mut Editor, ui: &mut egui::Ui, t: &theme::Tokens) {
    let mut asked: Vec<Asked> = Vec::new();
    let project = editor.session.project_dir().is_some();
    theme::headed(t, "Plugins")
        .about(tl("Plugins add components, systems that run while the game plays, and commands. Isolated, a plugin runs in a sandbox and reaches only what you grant it; built in, it is compiled into the editor and can do anything the editor can."))
        .show(ui, |ui| {
            ui.add_space(theme::GAP);
            if !project {
                muted(ui, t.text_muted, tl("Open a project to use plugins."));
                return;
            }
            // The engine's own modules that run as plugins are turned on with the modules, not here.
            let plugins: Vec<_> = editor.session.plugins().list().iter().filter(|p| p.listed()).collect();
            if plugins.is_empty() {
                muted(ui, t.text_muted, tl("This project has no plugins yet. Add one by its folder, which holds plugin.json and the plugin's crate."));
            }
            for plugin in plugins {
                ui.add_space(theme::GAP);
                let unavailable = bayleaf_engine::plugins::rebuild::builtin_unavailable(&editor.session, &plugin.entry.id);
                card(ui, t, plugin, unavailable.as_deref(), &mut asked);
            }
            ui.add_space(theme::GAP * 2.0);
            add_row(ui, &mut asked);
            ui.add_space(theme::GAP);
            crate::rebuild_view::section(editor, ui, t);
        });
    for one in asked {
        match one {
            Asked::Command(id, params) => {
                editor.dispatch(id, &params, None);
            }
        }
    }
}

fn muted(ui: &mut egui::Ui, color: egui::Color32, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
}

/// One plugin: its name, version and state, then its switch, how it runs, what it may reach, and
/// its buttons.
/// `unavailable` says why built in cannot be chosen here (no Rust), when it cannot.
fn card(ui: &mut egui::Ui, t: &theme::Tokens, plugin: &Loaded, unavailable: Option<&str>, asked: &mut Vec<Asked>) {
    let id = plugin.entry.id.clone();
    let name = plugin.name().to_owned();
    let manifest = plugin.manifest.as_ref().ok();
    egui::Frame::new().fill(t.field).corner_radius(theme::CARD_RADIUS).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let mut on = plugin.entry.on;
            let switch = ui.checkbox(&mut on, egui::RichText::new(&name).strong());
            ui.ctx().accesskit_node_builder(switch.id, |node| node.set_label(tf("{name}: use this plugin", &[("name", &name)])));
            if switch.changed() {
                asked.push(Asked::Command("project.plugin.set", json!({"id": id, "on": on})));
            }
            let version = manifest.map(|m| m.version.as_str()).unwrap_or_default();
            ui.label(egui::RichText::new(format!("{id} {version}")).color(t.text_muted));
        });
        if let Some(description) = manifest.map(|m| m.description.as_str()).filter(|d| !d.is_empty()) {
            muted(ui, t.text_muted, description);
        }
        // Whether it runs, and why not: text, not colour alone.
        let state = match (&plugin.manifest, plugin.entry.on, plugin.failure()) {
            (Err(why), _, _) => (t.warning, tf("Does not read: {why}", &[("why", why)])),
            (_, false, _) => (t.text_muted, tl("Off").to_owned()),
            (_, true, Some(why)) => (t.warning, tf("Not running: {why}", &[("why", why)])),
            (_, true, None) => (t.text, tl("Running").to_owned()),
        };
        let said = ui.add(egui::Label::new(egui::RichText::new(state.1).color(state.0)).wrap());
        ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
        ui.horizontal(|ui| {
            ui.label(tl("Runs"));
            for (mode, label, hint) in [
                (Mode::Isolated, "Isolated", "In a sandbox: it reaches only what you grant, and reloads when it is built again"),
                (Mode::Builtin, "Built in", "Compiled into the editor: faster, with every right the editor has"),
            ] {
                let offered = mode == Mode::Isolated || plugin.entry.mode == Mode::Builtin || unavailable.is_none();
                let button = ui
                    .add_enabled(offered, egui::Button::selectable(plugin.entry.mode == mode, tl(label)).min_size(egui::vec2(0.0, ROW_HEIGHT)))
                    .on_hover_text(tl(hint))
                    .on_disabled_hover_text(tf("Not offered here: {why}", &[("why", unavailable.unwrap_or_default())]));
                ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tf("{label}: how {name} runs in the editor", &[("label", tl(label)), ("name", &name)])));
                if button.clicked() && plugin.entry.mode != mode {
                    if mode == Mode::Builtin && !plugin.entry.trusted {
                        // Asked first: built in, it runs without limits.
                        ui.data_mut(|d| d.insert_temp(asking_key(&id), true));
                    } else {
                        asked.push(Asked::Command("project.plugin.set", json!({"id": id, "mode": mode})));
                    }
                }
            }
        });
        if let Some(why) = unavailable {
            muted(ui, t.text_muted, &tf("Built in is not offered here: {why}", &[("why", why)]));
        }
        let asking = ui.data(|d| d.get_temp::<bool>(asking_key(&id))).unwrap_or(false);
        if (asking || plugin.entry.mode == Mode::Builtin) && !plugin.entry.trusted {
            muted(
                ui,
                t.warning,
                tl("Built in, a plugin can read and change any of your files, use the network and start other programs. Trust it only if you trust who made it."),
            );
            ui.horizontal(|ui| {
                let trust = ui.button(tl("Trust and Build In")).on_hover_text(tl("Its licences are checked first; it runs once the editor is built with it"));
                if trust.clicked() {
                    asked.push(Asked::Command("project.plugin.set", json!({"id": id, "mode": Mode::Builtin, "trust": true})));
                    ui.data_mut(|d| d.remove::<bool>(asking_key(&id)));
                }
                if asking && ui.button(tl("Keep Isolated")).clicked() {
                    ui.data_mut(|d| d.remove::<bool>(asking_key(&id)));
                }
            });
        }
        if let Some(asks) = manifest.map(|m| &m.reach).filter(|r| !r.is_empty()) {
            ui.label(tl("It may reach"));
            if asks.project_files {
                let mut granted = plugin.entry.granted.project_files;
                if ui.checkbox(&mut granted, tl("The project's files (reading)")).changed() {
                    asked.push(Asked::Command("project.plugin.set", json!({"id": id, "grant": {"projectFiles": granted}})));
                }
            }
            if asks.write_project_files {
                let mut granted = plugin.entry.granted.write_project_files;
                if ui.checkbox(&mut granted, tl("The project's files (writing)")).changed() {
                    asked.push(Asked::Command("project.plugin.set", json!({"id": id, "grant": {"writeProjectFiles": granted}})));
                }
            }
            if asks.network {
                network_rows(ui, t, plugin, &asks.hosts, asked);
            }
            for key in &asks.components {
                let mut granted = plugin.entry.granted.components.contains(key);
                if ui.checkbox(&mut granted, tf("The {component} component", &[("component", key)])).changed() {
                    let mut list = plugin.entry.granted.components.clone();
                    list.retain(|k| k != key);
                    if granted {
                        list.push(key.clone());
                    }
                    asked.push(Asked::Command("project.plugin.set", json!({"id": id, "grant": {"components": list}})));
                }
            }
        }
        ui.horizontal(|ui| {
            if ui.button(tl("Build")).on_hover_text(tl("Build it to WebAssembly for running isolated; it needs Rust")).clicked() {
                asked.push(Asked::Command("project.plugin.build", json!({"id": id})));
            }
            if ui.button(tl("Remove")).on_hover_text(tl("Take it off the project; what scenes hold of it is kept")).clicked() {
                asked.push(Asked::Command("project.plugin.remove", json!({"id": id})));
            }
        });
    });
}

/// The network grant: a switch, then the hosts its requests may go to, as one field of names
/// separated by commas, set when Enter is pressed or the field is left.
fn network_rows(ui: &mut egui::Ui, t: &theme::Tokens, plugin: &Loaded, asked_hosts: &[String], asked: &mut Vec<Asked>) {
    let id = plugin.entry.id.clone();
    let name = plugin.name().to_owned();
    let mut granted = plugin.entry.granted.network;
    let switch = ui
        .checkbox(&mut granted, tl("The network (to the hosts listed)"))
        .on_hover_text(tl("Its commands and importers make web requests through the editor, only to the hosts listed here"));
    ui.ctx().accesskit_node_builder(switch.id, |node| node.set_label(tf("The network (to the hosts listed): {name}", &[("name", &name)])));
    if switch.changed() {
        asked.push(Asked::Command("project.plugin.set", json!({"id": id, "grant": {"network": granted}})));
    }
    if !granted {
        return;
    }
    let key = egui::Id::unique(("plugin hosts", id.as_str()));
    let listed = plugin.entry.granted.hosts.join(", ");
    let mut text: String = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_else(|| listed.clone());
    ui.horizontal(|ui| {
        ui.label(tl("Hosts"));
        let width = (ui.available_width() - theme::GAP).max(80.0);
        let field = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut text).hint_text(tl("api.example.com, *.example.org")));
        ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(tf("Hosts {name} may reach, separated by commas", &[("name", &name)])));
        let entered = field.lost_focus();
        if entered && text != listed {
            let hosts: Vec<&str> = text.split([',', ' ']).map(str::trim).filter(|h| !h.is_empty()).collect();
            asked.push(Asked::Command("project.plugin.set", json!({"id": id, "grant": {"hosts": hosts}})));
        }
        if entered || !field.has_focus() {
            ui.data_mut(|d| d.remove::<String>(key));
        } else {
            ui.data_mut(|d| d.insert_temp(key, text.clone()));
        }
    });
    if !asked_hosts.is_empty() {
        muted(ui, t.text_muted, &tf("It asks for: {hosts}", &[("hosts", &asked_hosts.join(", "))]));
    } else if plugin.entry.granted.hosts.is_empty() {
        muted(ui, t.warning, tl("No hosts are listed, so its requests are refused."));
    }
    if let Err(why) = bayleaf_engine::plugins::network_available() {
        muted(ui, t.warning, &tf("This editor cannot make its requests: {why}", &[("why", why)]));
    }
}

/// Where the section keeps that it asks whether to trust the plugin `id`.
fn asking_key(id: &str) -> egui::Id {
    egui::Id::unique(("plugin trust asked", id))
}

/// The field for a plugin's folder and the button that adds it.
fn add_row(ui: &mut egui::Ui, asked: &mut Vec<Asked>) {
    let key = egui::Id::unique("plugins add folder");
    let mut folder: String = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_default();
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 96.0).max(80.0);
        let field = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut folder).hint_text(tl("Plugin folder")));
        ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(tl("Plugin folder, from the project folder or a full path")));
        let add = ui.add_enabled(!folder.trim().is_empty(), egui::Button::new(tl("Add Plugin")));
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (add.clicked() || entered) && !folder.trim().is_empty() {
            asked.push(Asked::Command("project.plugin.add", json!({"path": folder.trim()})));
            folder.clear();
        }
    });
    ui.data_mut(|d| d.insert_temp(key, folder));
}
