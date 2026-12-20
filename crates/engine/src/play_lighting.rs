//! The scene's lighting while the game plays: what scripts read of it and what they change. A
//! change lasts until play stops; the lighting asset itself never changes.

use std::sync::Arc;

use bayleaf_scene::components::Environment;
use bayleaf_scene::lighting::{Lighting, Sun};
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "play.lighting",
        label: "Change Lighting While Playing",
        menu: "",
        shortcut: "",
        params: "{skyColor?, horizonColor?, groundColor?: [r, g, b] (0 to 1), ambient? (0 to 4), fogDistance? (0, or 0.1 to 100000), showSky?, sun?: bool, \
                 sunColor?, sunIntensity? (0 to 100), sunRotation?: [x, y, z] degrees}; changes those values of the scene's lighting until play stops, \
                 as scripts do (the lighting asset does not change); {} only reads it. Returns {lighting}",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: crate::play::playing,
        run: play_lighting,
    }]
}

fn play_lighting(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let Value::Object(changes) = params else { return Err(CommandError::ParamsNotObject) };
    if !session.is_playing() {
        return Err(CommandError::Said(crate::msg!("the game is not playing")));
    }
    let mut lighting = current(session);
    for (field, value) in changes {
        let numbers = numbers(value).ok_or_else(|| CommandError::BadParams(format!("{field} must be a number, true/false or three numbers")))?;
        lighting = with_value(lighting, field, numbers).map_err(CommandError::BadParams)?;
    }
    if !changes.is_empty()
        && let Some(play) = session.play.as_mut()
    {
        play.lighting = Some(Arc::new(lighting.clone()));
    }
    Ok(json!({ "lighting": flat(&lighting) }))
}

/// A value as three numbers: a number in the first, true/false as 1 or 0, or three numbers.
fn numbers(value: &Value) -> Option<[f32; 3]> {
    match value {
        Value::Number(n) => Some([n.as_f64()? as f32, 0.0, 0.0]),
        Value::Bool(b) => Some([f32::from(u8::from(*b)), 0.0, 0.0]),
        Value::Array(parts) if parts.len() == 3 => {
            let mut out = [0.0; 3];
            for (slot, part) in out.iter_mut().zip(parts) {
                *slot = part.as_f64()? as f32;
            }
            Some(out)
        }
        _ => None,
    }
}

/// The lighting asset the scene names, read when play starts; `None` without one (or when it does
/// not read: the views then draw without it too).
pub(crate) fn from_file(session: &Session) -> Option<Lighting> {
    let path = &session.scene.settings().lighting;
    (!path.is_empty()).then(|| Lighting::load(&session.script_dir().join(path)).ok()).flatten()
}

/// The scene's lighting now: what scripts made it, else its asset's, else (in scenes not yet moved
/// to one) its first Environment's without a sun, as the views draw it.
pub(crate) fn current(session: &Session) -> Lighting {
    let play = session.play.as_ref();
    if let Some(lighting) = play.and_then(|p| p.lighting.as_deref().or(p.lighting_file.as_ref())) {
        return lighting.clone();
    }
    let scene = &session.scene;
    let environment = if scene.any_has::<Environment>() {
        scene.active_world_matrices().into_iter().find_map(|(id, _)| scene.get::<Environment>(id).cloned()).unwrap_or_default()
    } else {
        Environment::default()
    };
    Lighting::from_environment(&environment, Sun { enabled: false, ..Sun::default() })
}

/// The lighting by the names scripts use (`bayleaf_script::LIGHTING_FIELDS`).
pub(crate) fn flat(lighting: &Lighting) -> Value {
    json!({
        "skyColor": lighting.sky_color,
        "horizonColor": lighting.horizon_color,
        "groundColor": lighting.ground_color,
        "ambient": lighting.ambient,
        "fogDistance": lighting.fog_distance,
        "showSky": lighting.show_sky,
        "sun": lighting.sun.enabled,
        "sunColor": lighting.sun.color,
        "sunIntensity": lighting.sun.intensity,
        "sunRotation": lighting.sun.rotation,
    })
}

/// `lighting` with `field` set to `value` (a number in its first part, true/false as not 0), if
/// the result is in range.
pub(crate) fn with_value(mut lighting: Lighting, field: &str, [x, y, z]: [f32; 3]) -> Result<Lighting, String> {
    if ![x, y, z].iter().all(|v| v.is_finite()) {
        return Err(format!("{field} must be finite"));
    }
    match field {
        "skyColor" => lighting.sky_color = [x, y, z],
        "horizonColor" => lighting.horizon_color = [x, y, z],
        "groundColor" => lighting.ground_color = [x, y, z],
        "ambient" => lighting.ambient = x,
        "fogDistance" => lighting.fog_distance = x,
        "showSky" => lighting.show_sky = x != 0.0,
        "sun" => lighting.sun.enabled = x != 0.0,
        "sunColor" => lighting.sun.color = [x, y, z],
        "sunIntensity" => lighting.sun.intensity = x,
        "sunRotation" => lighting.sun.rotation = [x, y, z],
        _ => return Err(format!("the lighting has no value {field:?}")),
    }
    lighting.validate()?;
    Ok(lighting)
}

/// A script's change to the lighting, or a line in the console saying why it was refused.
pub(crate) fn apply(session: &mut Session, by: bayleaf_core::StableId, field: &str, value: [f32; 3]) {
    match with_value(current(session), field, value) {
        Ok(lighting) => {
            if let Some(play) = session.play.as_mut() {
                play.lighting = Some(Arc::new(lighting));
            }
        }
        Err(error) => {
            let who = session.scene.name(by).unwrap_or("Object").to_owned();
            session.say(Level::Error, crate::msg!("[{who}] could not set the lighting's {field}: {error}", who = who, field = field, error = error));
        }
    }
}
