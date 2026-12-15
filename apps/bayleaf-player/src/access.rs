//! What a screen reader hears of the game's interface in a browser. The game is drawn in a canvas,
//! which a screen reader cannot look into, so each frame the interface's accessibility tree (which
//! egui builds when asked) is described as page elements. The web player keeps a hidden copy of them
//! beside the canvas and points the canvas at the one that has focus, so the reader speaks each
//! control by its name, role and state, in the reader's own language; live text (the game's
//! messages) is read as it changes.

use std::collections::HashMap;

use eframe::egui::accesskit::{Live, Node, NodeId, Role, Toggled, TreeUpdate};

/// One part of the interface as a page element.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shown {
    /// Its ARIA role; none for plain text and unnamed groups.
    pub role: Option<&'static str>,
    /// Its other attributes, by name.
    pub attributes: Vec<(&'static str, String)>,
    /// Its text, for one without children.
    pub text: Option<String>,
    pub children: Vec<NodeId>,
}

/// The interface as page elements.
#[derive(Debug, Default)]
pub(crate) struct Described {
    /// Every part that is shown, the root included.
    pub nodes: HashMap<NodeId, Shown>,
    pub root: Option<NodeId>,
    /// The part with focus, if it is not the whole interface.
    pub focus: Option<NodeId>,
}

/// The interface of one frame as page elements. Hidden parts are left out with what they hold.
pub(crate) fn describe(update: &TreeUpdate) -> Described {
    let given: HashMap<NodeId, &Node> = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let Some(root) = update.tree.as_ref().map(|t| t.root) else { return Described::default() };
    let mut nodes = HashMap::new();
    let mut waiting = vec![root];
    while let Some(id) = waiting.pop() {
        let Some(node) = given.get(&id) else { continue };
        if node.is_hidden() || nodes.contains_key(&id) {
            continue;
        }
        let children: Vec<NodeId> = node.children().iter().copied().filter(|c| given.get(c).is_some_and(|n| !n.is_hidden())).collect();
        waiting.extend(children.iter().copied());
        nodes.insert(id, shown(node, children));
    }
    let focus = (update.focus != root && nodes.contains_key(&update.focus)).then_some(update.focus);
    Described { root: nodes.contains_key(&root).then_some(root), nodes, focus }
}

fn shown(node: &Node, children: Vec<NodeId>) -> Shown {
    let label = node.label().filter(|l| !l.is_empty()).map(str::to_owned);
    let value = node.value().filter(|v| !v.is_empty()).map(str::to_owned);
    let role = aria_role(node.role(), label.is_some());
    let mut attributes = Vec::new();
    let mut text = None;
    match role {
        // Plain text is read as it is.
        None => text = label.or(value),
        // A text field's text is what was typed; its label names it.
        Some("textbox") => {
            attributes.extend(label.map(|l| ("aria-label", l)));
            if node.role() == Role::MultilineTextInput {
                attributes.push(("aria-multiline", "true".to_owned()));
            }
            text = value;
        }
        Some(_) => {
            attributes.extend(label.map(|l| ("aria-label", l)));
            if let Some(number) = node.numeric_value() {
                attributes.push(("aria-valuenow", number.to_string()));
                attributes.extend(node.min_numeric_value().map(|n| ("aria-valuemin", n.to_string())));
                attributes.extend(node.max_numeric_value().map(|n| ("aria-valuemax", n.to_string())));
                attributes.extend(value.map(|v| ("aria-valuetext", v)));
            }
        }
    }
    if let Some(toggled) = node.toggled() {
        let state = match toggled {
            Toggled::True => "true",
            Toggled::False => "false",
            Toggled::Mixed => "mixed",
        };
        attributes.push((if role == Some("button") { "aria-pressed" } else { "aria-checked" }, state.to_owned()));
    }
    attributes.extend(node.is_expanded().map(|e| ("aria-expanded", e.to_string())));
    attributes.extend(node.is_selected().map(|s| ("aria-selected", s.to_string())));
    if node.is_disabled() {
        attributes.push(("aria-disabled", "true".to_owned()));
    }
    match node.live() {
        Some(Live::Polite) => attributes.push(("aria-live", "polite".to_owned())),
        Some(Live::Assertive) => attributes.push(("aria-live", "assertive".to_owned())),
        Some(Live::Off) | None => {}
    }
    // Text in an element would take the place of its children.
    if !children.is_empty() {
        text = None;
    }
    Shown { role, attributes, text, children }
}

/// The ARIA role of an interface part; a group only when it is named.
fn aria_role(role: Role, named: bool) -> Option<&'static str> {
    Some(match role {
        Role::Button | Role::DefaultButton => "button",
        Role::CheckBox => "checkbox",
        Role::Switch => "switch",
        Role::RadioButton => "radio",
        Role::Slider => "slider",
        Role::SpinButton => "spinbutton",
        Role::ProgressIndicator => "progressbar",
        Role::TextInput
        | Role::MultilineTextInput
        | Role::SearchInput
        | Role::EmailInput
        | Role::NumberInput
        | Role::PasswordInput
        | Role::PhoneNumberInput
        | Role::UrlInput => "textbox",
        Role::ComboBox | Role::EditableComboBox => "combobox",
        Role::Link => "link",
        Role::Image => "img",
        Role::Heading => "heading",
        Role::List => "list",
        Role::ListItem => "listitem",
        Role::Tab => "tab",
        Role::TabList => "tablist",
        Role::TabPanel => "tabpanel",
        Role::Menu => "menu",
        Role::MenuItem => "menuitem",
        Role::Dialog => "dialog",
        Role::Window if named => "dialog",
        Role::Tooltip => "tooltip",
        Role::Group | Role::GenericContainer | Role::Pane | Role::ScrollView if named => "group",
        _ => return None,
    })
}

/// The hidden copy of the interface in the page.
#[cfg(target_arch = "wasm32")]
pub(crate) mod page {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use eframe::egui;
    use eframe::egui::accesskit::NodeId;

    use super::{Described, Shown, describe};

    /// The element that holds the copy.
    const HOLDER_ID: &str = "bayleaf-interface";
    /// Kept in the page's accessibility tree but not drawn.
    const UNSEEN: &str = "position:absolute;width:1px;height:1px;margin:-1px;padding:0;border:0;overflow:hidden;clip-path:inset(50%);white-space:nowrap";

    /// The id of a part's page element.
    fn element_id(id: NodeId) -> String {
        format!("bayleaf-node-{}", id.0)
    }

    struct Page {
        document: web_sys::Document,
        canvas: web_sys::Element,
        holder: web_sys::Element,
        elements: HashMap<NodeId, (web_sys::Element, Shown)>,
        root: Option<NodeId>,
        focus: Option<NodeId>,
    }

    thread_local! {
        static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
    }

    /// Asks egui for the interface's accessibility tree and copies it into the page each frame.
    pub(crate) fn start(ctx: &egui::Context, canvas: &web_sys::Element) {
        let Some(document) = canvas.owner_document() else { return };
        let Ok(holder) = document.create_element("div") else { return };
        let _ = holder.set_attribute("id", HOLDER_ID);
        let _ = holder.set_attribute("style", UNSEEN);
        if canvas.after_with_node_1(&holder).is_err() {
            return;
        }
        // The canvas takes the keys, as a game does, and owns the copy, so the part with focus
        // is read as the canvas's own.
        let _ = canvas.set_attribute("role", "application");
        let _ = canvas.set_attribute("aria-owns", HOLDER_ID);
        PAGE.with(|p| *p.borrow_mut() = Some(Page { document, canvas: canvas.clone(), holder, elements: HashMap::new(), root: None, focus: None }));
        ctx.enable_accesskit();
        ctx.add_plugin(Copy);
    }

    struct Copy;

    impl egui::plugin::Plugin for Copy {
        fn debug_name(&self) -> &'static str {
            "interface copy for screen readers"
        }

        fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
            let Some(update) = &output.platform_output.accesskit_update else { return };
            let described = describe(update);
            PAGE.with(|p| {
                if let Some(page) = p.borrow_mut().as_mut() {
                    page.apply(described);
                }
            });
        }
    }

    impl Page {
        fn apply(&mut self, described: Described) {
            let Described { nodes, root, focus } = described;
            self.elements.retain(|id, (element, _)| {
                let keep = nodes.contains_key(id);
                if !keep {
                    element.remove();
                }
                keep
            });
            let mut reordered = Vec::new();
            for (id, shown) in nodes {
                if !self.elements.contains_key(&id) {
                    let Ok(element) = self.document.create_element("div") else { continue };
                    let _ = element.set_attribute("id", &element_id(id));
                    self.elements.insert(id, (element, Shown::default()));
                }
                let Some((element, old)) = self.elements.get_mut(&id) else { continue };
                if *old != shown {
                    write(element, old, &shown);
                    if old.children != shown.children {
                        reordered.push(id);
                    }
                    *old = shown;
                }
            }
            // Children in their order: appending one already in the page moves it.
            for id in reordered {
                let Some((element, shown)) = self.elements.get(&id) else { continue };
                for child in &shown.children {
                    if let Some((child, _)) = self.elements.get(child) {
                        let _ = element.append_child(child);
                    }
                }
            }
            if root != self.root {
                self.holder.set_inner_html("");
                if let Some((element, _)) = root.and_then(|r| self.elements.get(&r)) {
                    let _ = self.holder.append_child(element);
                }
                self.root = root;
            }
            if focus != self.focus {
                let _ = match focus {
                    Some(id) => self.canvas.set_attribute("aria-activedescendant", &element_id(id)),
                    None => self.canvas.remove_attribute("aria-activedescendant"),
                };
                self.focus = focus;
            }
        }
    }

    /// Changes an element from what it showed to what it shows now.
    fn write(element: &web_sys::Element, old: &Shown, new: &Shown) {
        if old.role != new.role {
            let _ = match new.role {
                Some(role) => element.set_attribute("role", role),
                None => element.remove_attribute("role"),
            };
        }
        for (name, _) in &old.attributes {
            if !new.attributes.iter().any(|(n, _)| n == name) {
                let _ = element.remove_attribute(name);
            }
        }
        for (name, value) in &new.attributes {
            if !old.attributes.iter().any(|(n, v)| n == name && v == value) {
                let _ = element.set_attribute(name, value);
            }
        }
        if old.text != new.text && new.children.is_empty() {
            element.set_text_content(new.text.as_deref());
        }
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use super::*;

    /// One frame of an interface with a focused button, a ticked box, a slider and a live
    /// message, as the page would show it.
    fn frame() -> (Described, egui::Id, egui::Id) {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut ids = (egui::Id::NULL, egui::Id::NULL);
        let mut run = |ui: &mut egui::Ui| {
            let start = ui.button("Start");
            start.request_focus();
            let mut music = true;
            let sound = ui.checkbox(&mut music, "Music");
            let mut volume = 0.5_f32;
            ui.add(egui::Slider::new(&mut volume, 0.0..=1.0).text("Volume"));
            let message = ui.label("Saved");
            ui.ctx().accesskit_node_builder(message.id, |node| node.set_live(Live::Polite));
            ids = (start.id, sound.id);
        };
        // Focus asked for in one frame holds from the next.
        ctx.run_ui(egui::RawInput::default(), &mut run).drop_without_applying_deltas();
        let mut output = ctx.run_ui(egui::RawInput::default(), &mut run);
        let update = output.platform_output.accesskit_update.take().expect("egui gives the tree once asked");
        output.drop_without_applying_deltas();
        (describe(&update), ids.0, ids.1)
    }

    #[test]
    fn the_page_copy_names_each_control_its_state_and_the_one_with_focus() {
        let (described, start, music) = frame();
        let find = |role: &str| described.nodes.values().find(|s| s.role == Some(role)).unwrap_or_else(|| panic!("no {role} in the copy"));
        let attribute = |shown: &Shown, name: &str| shown.attributes.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone());

        assert!(described.root.is_some_and(|r| described.nodes.contains_key(&r)), "the copy has its root");
        assert_eq!(described.focus, Some(start.accesskit_id()), "the focused button is the one the canvas points at");
        assert!(attribute(find("button"), "aria-label").is_some_and(|l| l.starts_with("Start")));
        let checkbox = described.nodes.get(&music.accesskit_id()).expect("the box is in the copy");
        assert_eq!(attribute(checkbox, "aria-checked").as_deref(), Some("true"));
        assert!(attribute(find("slider"), "aria-valuenow").is_some(), "a slider says where it is");
        let saved = |id: &NodeId| described.nodes.get(id).is_some_and(|s| s.text.as_deref() == Some("Saved"));
        assert!(
            described.nodes.values().any(|s| attribute(s, "aria-live").is_some() && (s.text.as_deref() == Some("Saved") || s.children.iter().any(saved))),
            "live text is read as it changes"
        );
        // Every part's children are in the copy too, so nothing points at a missing element.
        assert!(described.nodes.values().flat_map(|s| &s.children).all(|c| described.nodes.contains_key(c)));
    }
}
