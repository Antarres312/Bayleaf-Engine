//! Reflection Volumes (`render.reflections.capture`): asks the volumes to draw the scene around them
//! again. The pictures themselves are drawn by the renderer, at the next frame it draws.

use bayleaf_core::StableId;
use bayleaf_scene::components::{ReflectionUpdate, ReflectionVolume};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "render.reflections.capture",
        label: "Capture Reflections",
        menu: "",
        shortcut: "",
        params: "{id?}: asks the Reflection Volume on object id, or every one in the scene (each drawn again also when the scene is opened or edited, not while it plays), to draw the scene around it again; the pictures are drawn with the next frame a view or scene.render draws (volumes whose update is Every Frame are drawn every frame anyway). Returns {volumes: [id], everyFrame: [id]}",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: always,
        run: capture,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureParams {
    #[serde(default)]
    id: Option<StableId>,
}

fn capture(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let params: CaptureParams = parse(params)?;
    let scene = &session.scene;
    let volumes: Vec<(StableId, ReflectionUpdate)> = match params.id {
        Some(id) => {
            if !scene.contains(id) {
                return Err(CommandError::Failed(format!("no object {id}")));
            }
            let volume = scene.get::<ReflectionVolume>(id).ok_or_else(|| CommandError::Failed(format!("object {id} has no Reflection Volume")))?;
            vec![(id, volume.update)]
        }
        None => scene.world_matrices().into_iter().filter_map(|(id, _)| scene.get::<ReflectionVolume>(id).map(|v| (id, v.update))).collect(),
    };
    if volumes.is_empty() {
        return Err(CommandError::Failed("the scene has no Reflection Volume".to_owned()));
    }
    session.scene.capture_reflections(params.id);
    let ids = |update: ReflectionUpdate| volumes.iter().filter(|(_, u)| *u == update).map(|(id, _)| json!(id)).collect::<Vec<_>>();
    Ok(json!({ "volumes": volumes.iter().map(|(id, _)| json!(id)).collect::<Vec<_>>(), "everyFrame": ids(ReflectionUpdate::EveryFrame) }))
}
