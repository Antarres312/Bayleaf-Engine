//! Layers: the names a project gives them and which meet which (Project Settings > Layers), and
//! the layer each object is on (its `layer` component; layer 0 without one).

use std::collections::BTreeMap;

use bayleaf_core::StableId;
use bayleaf_scene::components::{LAYERS, Layer, SceneComponent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// The layers every project has, by number: what objects are on by default, the player's, and
/// triggers'.
pub const BUILT_IN: [&str; 3] = bayleaf_scene::components::BUILT_IN_LAYERS;

/// The longest name a layer takes, in characters.
pub const MAX_NAME: usize = 64;

/// The project's layers: names for those it uses beyond the built-in ones, and the pairs that do
/// not meet. Every pair meets unless it is listed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayerSettings {
    /// Names of layers 3 to 31, by number; a layer without one is not offered.
    #[serde(default)]
    pub names: BTreeMap<u8, String>,
    /// Pairs of layers whose objects pass through each other and never touch.
    #[serde(default)]
    pub apart: Vec<[u8; 2]>,
}

impl LayerSettings {
    /// The name of a layer: a built-in one's, or the one the project gives it.
    pub fn name(&self, layer: u8) -> Option<&str> {
        BUILT_IN.get(usize::from(layer)).copied().or_else(|| self.names.get(&layer).map(String::as_str))
    }

    /// The layers that have a name, by number, with their names.
    pub fn named(&self) -> Vec<(u8, String)> {
        (0..LAYERS).filter_map(|layer| Some((layer, self.name(layer)?.to_owned()))).collect()
    }

    /// Every layer's name, by number; empty for a layer without one.
    pub fn all_names(&self) -> Vec<String> {
        (0..LAYERS).map(|layer| self.name(layer).unwrap_or_default().to_owned()).collect()
    }

    /// The layer with this name (letter case aside).
    pub fn find(&self, name: &str) -> Option<u8> {
        (0..LAYERS).find(|layer| self.name(*layer).is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
    }

    /// True when objects on layers `a` and `b` meet.
    pub fn meet(&self, a: u8, b: u8) -> bool {
        !self.apart.iter().any(|pair| *pair == [a, b] || *pair == [b, a])
    }

    /// For each layer, the layers it meets, one bit each.
    pub fn meets(&self) -> [u32; 32] {
        let mut meets = [u32::MAX; 32];
        for [a, b] in &self.apart {
            if let (Some(row_a), true) = (meets.get_mut(usize::from(*a)), *b < LAYERS) {
                *row_a &= !(1 << b);
            }
            if let (Some(row_b), true) = (meets.get_mut(usize::from(*b)), *a < LAYERS) {
                *row_b &= !(1 << a);
            }
        }
        meets
    }

    /// The same with `a` and `b` meeting or kept apart.
    pub fn with_meeting(&self, a: u8, b: u8, meet: bool) -> Self {
        let mut changed = self.clone();
        changed.apart.retain(|pair| *pair != [a, b] && *pair != [b, a]);
        if !meet {
            changed.apart.push([a.min(b), a.max(b)]);
            changed.apart.sort_unstable();
        }
        changed
    }

    /// The bits of the layers a query asks for, by name or number; every layer when none are given.
    pub fn mask(&self, layers: Option<&[LayerRef]>) -> Result<u32, CommandError> {
        let Some(layers) = layers else { return Ok(u32::MAX) };
        let mut mask = 0u32;
        for layer in layers {
            mask |= 1 << self.layer(layer)?;
        }
        Ok(mask)
    }

    /// The number of a layer given by name or number.
    pub fn layer(&self, layer: &LayerRef) -> Result<u8, CommandError> {
        match layer {
            LayerRef::Number(n) if *n < LAYERS => Ok(*n),
            LayerRef::Number(n) => Err(CommandError::BadParams(format!("there is no layer {n}; layers are 0 to {}", LAYERS - 1))),
            LayerRef::Name(name) => self.find(name).ok_or_else(|| {
                let known: Vec<String> = self.named().into_iter().map(|(_, n)| n).collect();
                CommandError::BadParams(format!("there is no layer named {name:?}; the project's layers are {}", known.join(", ")))
            }),
        }
    }

    /// Checks names (3 to 31, not empty, at most [`MAX_NAME`] characters, none twice and none a
    /// built-in one's) and pairs (layers 0 to 31, none twice).
    pub fn check(&self) -> Result<(), String> {
        let mut seen: Vec<String> = BUILT_IN.iter().map(|n| n.to_lowercase()).collect();
        for (layer, name) in &self.names {
            if usize::from(*layer) < BUILT_IN.len() || *layer >= LAYERS {
                return Err(format!("layer {layer} cannot be named; name layers {} to {}", BUILT_IN.len(), LAYERS - 1));
            }
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed != name || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
                return Err(format!("layer {layer}'s name must be 1 to {MAX_NAME} characters without spaces at its ends"));
            }
            if seen.contains(&name.to_lowercase()) {
                return Err(format!("two layers are named {name:?}"));
            }
            seen.push(name.to_lowercase());
        }
        let mut pairs: Vec<[u8; 2]> = Vec::new();
        for [a, b] in &self.apart {
            if *a >= LAYERS || *b >= LAYERS {
                return Err(format!("layers are 0 to {}", LAYERS - 1));
            }
            let pair = [*a.min(b), *a.max(b)];
            if pairs.contains(&pair) {
                return Err(format!("layers {a} and {b} are kept apart twice"));
            }
            pairs.push(pair);
        }
        Ok(())
    }
}

/// A layer as commands take it: its number or its name.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum LayerRef {
    Number(u8),
    Name(String),
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "scene.object.setLayer",
        label: "Set Layer",
        menu: "",
        shortcut: "",
        params: "{ids: [id], layer: name | number}: puts the objects on a layer of the project (Project Settings > Layers; 0 \"Default\", 1 \"Player\", 2 \"Triggers\", others as the project names them, by name or number 0 to 31). Physics meets only the layers the project's table says meet, and queries take the layers they look on. On Default an object needs no layer component, and it loses its own",
        prompt: Prompt::None,
        mutates: Mutates::Scene,
        enabled: always,
        run: set_layer,
    }]
}

/// The most objects one Set Layer changes.
const MAX_OBJECTS: usize = 10_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetLayerParams {
    ids: Vec<StableId>,
    layer: LayerRef,
}

fn set_layer(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetLayerParams = parse(params)?;
    if p.ids.is_empty() || p.ids.len() > MAX_OBJECTS {
        return Err(CommandError::BadParams(format!("give 1 to {MAX_OBJECTS} objects")));
    }
    let layer = crate::project_cmds::settings_of(session).layers.layer(&p.layer)?;
    if let Some(missing) = p.ids.iter().find(|id| !session.scene.contains(**id)) {
        return Err(CommandError::BadParams(format!("there is no object {}", missing.to_hex())));
    }
    for id in &p.ids {
        put_on(&mut session.scene, *id, layer)?;
        crate::prefab_cmds::note_override(&mut session.scene, *id, Layer::NAME);
    }
    Ok(json!({ "layer": layer }))
}

/// Puts an object on a layer: on layer 0 without a layer component, else with one.
pub(crate) fn put_on(scene: &mut bayleaf_scene::Scene, id: StableId, layer: u8) -> Result<(), CommandError> {
    if layer == 0 {
        if scene.get::<Layer>(id).is_some() {
            scene.remove_component(id, Layer::NAME)?;
        }
        return Ok(());
    }
    Ok(scene.set(id, Layer(layer))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_kept_apart_meet_no_more_on_either_side_and_names_are_checked() {
        let settings = LayerSettings { names: [(3, "Enemies".to_owned())].into(), apart: Vec::new() }.with_meeting(3, 1, false);
        assert!(!settings.meet(1, 3) && !settings.meet(3, 1) && settings.meet(3, 3) && settings.meet(0, 3));
        let meets = settings.meets();
        assert_eq!(meets[1] & (1 << 3), 0);
        assert_eq!(meets[3] & (1 << 1), 0);
        assert_eq!(settings.find("enemies"), Some(3));
        assert_eq!(settings.with_meeting(1, 3, true), LayerSettings { apart: Vec::new(), ..settings.clone() });
        for bad in [
            LayerSettings { names: [(1, "Mine".to_owned())].into(), ..Default::default() },
            LayerSettings { names: [(3, " Padded".to_owned())].into(), ..Default::default() },
            LayerSettings { names: [(3, "player".to_owned())].into(), ..Default::default() },
            LayerSettings { names: [(3, "A".to_owned()), (4, "a".to_owned())].into(), ..Default::default() },
            LayerSettings { apart: vec![[0, 32]], ..Default::default() },
            LayerSettings { apart: vec![[1, 2], [2, 1]], ..Default::default() },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        assert!(settings.check().is_ok());
    }
}
