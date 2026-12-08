//! Player Control's checks: what keeps it from steering an object, said in the console when play
//! starts and shown on the component in the Inspector.

use bayleaf_core::StableId;
use bayleaf_scene::Scene;
use bayleaf_scene::components::{CharacterBody, CharacterBody2d, InputMap, PlayerControl};
use bayleaf_script::actions::InputState;

use crate::{Message, Session};

/// The actions Player Control reads to walk on the ground, and in a 2D world.
const WALK: [&str; 5] = ["MoveForward", "MoveBack", "MoveLeft", "MoveRight", "Jump"];
const WALK_2D: [&str; 3] = ["MoveLeft", "MoveRight", "Jump"];

/// What keeps Player Control on `object` from working, reading `input` as the Input Map it uses
/// (`None` when neither the object nor the project has one). Empty when it works or the object has
/// no Player Control.
pub fn check(scene: &Scene, object: StableId, input: Option<&InputState>) -> Vec<Message> {
    if scene.get::<PlayerControl>(object).is_none() {
        return Vec::new();
    }
    let flat = scene.get::<CharacterBody2d>(object).is_some();
    let mut problems = Vec::new();
    if !flat && scene.get::<CharacterBody>(object).is_none() {
        problems.push(crate::msg!("It has no Character or Character 2D, so Player Control has nothing to move: add one."));
    }
    let Some(input) = input else {
        problems.push(crate::msg!("Neither this object nor the project has an Input Map, so Player Control reads no actions."));
        return problems;
    };
    let lacking: Vec<&str> = (if flat { &WALK_2D[..] } else { &WALK[..] }).iter().copied().filter(|a| !input.knows(a)).collect();
    if !lacking.is_empty() {
        problems.push(crate::msg!(
            "The Input Map's map {map} has no {actions}, so Player Control cannot walk that way.",
            map = input.active(),
            actions = lacking.join(", ")
        ));
    }
    problems
}

/// [`check`] with the Input Map `object` uses as its files say now: its own Input Map component's,
/// else the project's. A map that cannot be read is a problem too.
pub fn problems(session: &Session, object: StableId) -> Vec<Message> {
    if session.scene.get::<PlayerControl>(object).is_none() {
        return Vec::new();
    }
    let own = session.scene.get::<InputMap>(object).filter(|c| !c.asset.is_empty());
    let maps = match own {
        Some(component) => crate::input_cmds::load_maps(session, std::path::Path::new(&component.asset)).map(|maps| {
            let mut state = InputState::new(maps);
            state.set_active(&component.start);
            Some(state)
        }),
        None => crate::play::project_input(session).map(|maps| maps.map(InputState::new)),
    };
    match maps {
        Ok(state) => check(&session.scene, object, state.as_ref()),
        Err(problem) => vec![crate::msg!("Its Input Map could not be read, so Player Control reads no actions: {problem}", problem = problem)],
    }
}

#[cfg(test)]
mod tests {
    use super::check;
    use crate::input_cmds::{InputAction, InputAsset, InputMapDef};
    use bayleaf_scene::Scene;
    use bayleaf_script::actions::{ActionKind, InputState};
    use std::sync::Arc;

    #[test]
    fn player_control_says_when_it_has_no_character_no_input_map_or_lacks_actions() {
        let mut scene = Scene::new();
        let hero = scene.create_object(None, "Hero").unwrap();
        let plain = scene.create_object(None, "Plain").unwrap();
        scene.add_component(hero, "playerControl").unwrap();
        let starter = InputState::new(Arc::new(InputAsset::starter().maps().unwrap()));
        assert!(check(&scene, plain, None).is_empty(), "nothing to say without Player Control");

        let said = check(&scene, hero, Some(&starter));
        assert!(said.len() == 1 && said[0].to_string().contains("no Character"), "{said:?}");
        let said = check(&scene, hero, None);
        assert!(said.iter().any(|m| m.to_string().contains("Input Map")), "{said:?}");

        scene.add_component(hero, "characterBody").unwrap();
        assert!(check(&scene, hero, Some(&starter)).is_empty(), "the usual controls have every action it reads");
        let mut menu = starter.clone();
        assert!(menu.set_active("Menu"));
        let said = check(&scene, hero, Some(&menu)).iter().map(ToString::to_string).collect::<Vec<_>>();
        assert!(said.len() == 1 && said[0].contains("Menu") && said[0].contains("MoveForward") && said[0].contains("Jump"), "{said:?}");

        // Walking in 2D needs only left, right and jump.
        let sideways = ["MoveLeft", "MoveRight", "Jump"].map(|name| InputAction::new(name, ActionKind::Value, &["key:A"]));
        let flat = InputAsset::new("Side", vec![InputMapDef { name: "Side".to_owned(), actions: sideways.to_vec() }]);
        let flat = InputState::new(Arc::new(flat.maps().unwrap()));
        assert!(!check(&scene, hero, Some(&flat)).is_empty(), "on the ground it also needs forward and back");
        scene.add_component(hero, "characterBody2d").unwrap();
        assert!(check(&scene, hero, Some(&flat)).is_empty(), "a Character 2D does not");
    }
}
