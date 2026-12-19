//! Hidden in Scene View: objects the Scene view leaves out while editing, with everything under
//! them (`scene.view.hide`, `scene.view.hidden`, `scene.view.showAll`). It is the editor's choice
//! for this session only: not kept in the scene file, no undo step, the scene not marked modified,
//! and the running game, the Game view, exports and `scene.render` (unless it asks) still draw
//! the objects. Opening another scene starts with nothing hidden; a prefab open on its own has
//! its own, and the scene's come back when it closes.

use std::collections::BTreeSet;

use bayleaf_core::StableId;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "scene.view.hide",
            label: "Hide in Scene View",
            menu: "",
            shortcut: "",
            params: "{ids: [id], hidden: true | false}: hides the objects in the Scene view, with everything under them, or shows them \
                     again. Only the Scene view leaves them out (not drawn, not picked by a click or a selection rectangle, no \
                     handles, icons or outlines); they can still be selected in the Hierarchy and edited in the Inspector. It is \
                     the editor's choice for this session: not kept in the scene file, no undo step, the scene is not marked \
                     modified, and the game, the Game view, exports and scene.render (unless asked with withoutHidden) still draw \
                     them. Returns {changed: how many objects' own setting changed, hidden: [id]}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: hide,
        },
        CommandSpec {
            id: "scene.view.hidden",
            label: "List Hidden in Scene View",
            menu: "",
            shortcut: "",
            params: "none; returns {hidden: [id]}: the objects hidden in the Scene view themselves (scene.view.hide), in no \
                     particular order; what is under them is hidden too",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: list,
        },
        CommandSpec {
            id: "scene.view.showAll",
            label: "Show All in Scene View",
            menu: "Object/Show All in Scene View",
            shortcut: "",
            params: "none: shows every object hidden in the Scene view again; returns {shown: how many were hidden}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: any_hidden,
            run: show_all,
        },
    ]
}

/// The most objects one Hide in Scene View changes.
const MAX_OBJECTS: usize = 10_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HideParams {
    ids: Vec<StableId>,
    hidden: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

fn any_hidden(session: &Session) -> Result<(), crate::Message> {
    if session.hidden_in_scene_view().is_empty() { Err(crate::msg!("nothing is hidden in the Scene view")) } else { Ok(()) }
}

fn hide(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: HideParams = parse(params)?;
    if p.ids.is_empty() || p.ids.len() > MAX_OBJECTS {
        return Err(CommandError::BadParams(format!("give 1 to {MAX_OBJECTS} objects")));
    }
    if let Some(missing) = p.ids.iter().find(|id| !session.scene.contains(**id)) {
        return Err(CommandError::BadParams(format!("there is no object {}", missing.to_hex())));
    }
    let hidden = &mut session.scene_view_hidden;
    let changed = p.ids.iter().filter(|id| if p.hidden { hidden.insert(**id) } else { hidden.remove(*id) }).count();
    Ok(json!({ "changed": changed, "hidden": listed(session) }))
}

fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: NoParams = parse(params)?;
    Ok(json!({ "hidden": listed(session) }))
}

fn show_all(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: NoParams = parse(params)?;
    let shown = listed(session).len();
    session.scene_view_hidden.clear();
    Ok(json!({ "shown": shown }))
}

/// The objects of the scene hidden themselves (an object deleted since stays in the set, so undo
/// brings it back hidden, but is not listed).
fn listed(session: &Session) -> Vec<StableId> {
    session.scene_view_hidden.iter().copied().filter(|id| session.scene.contains(*id)).collect()
}

impl Session {
    /// The objects hidden in the Scene view themselves (`scene.view.hide`); everything under
    /// them is hidden too. For [`bayleaf_render::FrameOptions::hidden`] of the Scene view's
    /// frame; it may name objects since deleted.
    pub fn hidden_in_scene_view(&self) -> &BTreeSet<StableId> {
        &self.scene_view_hidden
    }

    /// True when `id` or an object above it is hidden in the Scene view.
    pub fn is_hidden_in_scene_view(&self, id: StableId) -> bool {
        bayleaf_render::is_hidden(&self.scene, &self.scene_view_hidden, id)
    }

    /// Forgets what the Scene view hides, for a scene opened in place of another, and gives it
    /// back (a prefab opened on its own keeps the scene's to give back when it closes).
    pub(crate) fn take_hidden_in_scene_view(&mut self) -> BTreeSet<StableId> {
        std::mem::take(&mut self.scene_view_hidden)
    }

    /// What the Scene view hides from now on, as [`Session::take_hidden_in_scene_view`] gave it.
    pub(crate) fn give_back_hidden_in_scene_view(&mut self, hidden: BTreeSet<StableId>) {
        self.scene_view_hidden = hidden;
    }
}

#[cfg(test)]
mod tests;
