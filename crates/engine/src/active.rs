//! Switching objects on and off (their `active` component; on without one). An object switched off,
//! and everything under it, is left out of the game: not drawn or heard, without a physics body,
//! not met by rays and areas, skipped by navigation and behaviour trees, and its scripts wait.

use bayleaf_core::StableId;
use bayleaf_scene::components::{Active, SceneComponent};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "scene.object.setActive",
        label: "Set Active",
        menu: "",
        shortcut: "",
        params: "{ids: [id], active: true | false}: switches the objects on or off, as one undo step. An object switched off, and everything \
                 under it, is left out of the game: it is not drawn or heard, has no physics body, is not met by rays and areas, navigation \
                 and behaviour trees skip it, and its scripts wait (they get the message \"deactivated\" as it goes off and \"activated\" \
                 as it comes back). scene.object.inspect says {active, activeInWorld}. While the game plays it lasts until play stops. \
                 Returns {changed: how many objects' own switch changed}",
        prompt: Prompt::None,
        mutates: Mutates::Scene,
        enabled: always,
        run: set_active,
    }]
}

/// The most objects one Set Active changes.
const MAX_OBJECTS: usize = 10_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetActiveParams {
    ids: Vec<StableId>,
    active: bool,
}

fn set_active(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetActiveParams = parse(params)?;
    if p.ids.is_empty() || p.ids.len() > MAX_OBJECTS {
        return Err(CommandError::BadParams(format!("give 1 to {MAX_OBJECTS} objects")));
    }
    if let Some(missing) = p.ids.iter().find(|id| !session.scene.contains(**id)) {
        return Err(CommandError::BadParams(format!("there is no object {}", missing.to_hex())));
    }
    let mut changed = 0;
    for id in &p.ids {
        if session.scene.set_active(*id, p.active)? {
            changed += 1;
            crate::prefab_cmds::note_override(&mut session.scene, *id, Active::NAME);
        }
    }
    if changed > 0 {
        settle(session);
    }
    Ok(json!({ "changed": changed }))
}

/// Switches `object` on or off for a script that asked (`Object::set_active`) during play.
pub(crate) fn switch_for_script(session: &mut Session, by: StableId, object: StableId, active: bool) {
    if let Err(error) = session.scene.set_active(object, active) {
        let who = session.scene.name(by).unwrap_or("Object").to_owned();
        let target = session.scene.name(object).unwrap_or("Object").to_owned();
        let what = if active { "on" } else { "off" };
        session
            .say(crate::Level::Error, crate::msg!("[{who}] could not switch {target} {what}: {error}", who = who, target = target, what = what, error = error));
    }
}

/// While the game plays, brings what follows the switches up to date at once, so what is asked
/// before the next step (a ray, an area) already sees the change: physics bodies come and go.
/// Scripts, sounds and the rest follow at the next step.
pub(crate) fn settle(session: &mut Session) {
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    if let Some(play) = session.play.as_mut()
        && let Some(physics) = play.physics.as_mut()
    {
        physics.sync(&session.scene);
    }
    #[cfg(not(any(feature = "physics", feature = "physics2d")))]
    let _ = session;
}

#[cfg(test)]
mod tests;
