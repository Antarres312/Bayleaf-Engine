use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A new project in a folder of its own, open in a fresh session.
fn project(name: &str) -> (CommandRegistry, Session, std::path::PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-sound-groups-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    (registry, session, dir)
}

fn names(groups: &Value) -> Vec<String> {
    groups.as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_project_starts_with_master_music_effects_and_voices_and_its_groups_change_only_into_a_tree() {
    let (registry, mut session, dir) = project("tree");
    let groups = registry.execute(&mut session, "sound.groups", &Value::Null).unwrap()["groups"].clone();
    assert_eq!(names(&groups), ["Master", "Music", "Effects", "Voices"]);
    assert_eq!(groups[3]["duck"]["group"], "Music", "voices lower the music");

    let added = registry.execute(&mut session, "sound.group.add", &json!({"name": "Footsteps", "parent": "Effects"})).unwrap();
    assert_eq!(added["groups"][4]["parent"], "Effects");
    let echo = json!({"on": true, "delay": 0.5, "feedback": 0.4, "mix": 0.3});
    registry
        .execute(&mut session, "sound.group.set", &json!({"name": "Footsteps", "volume": 0.4, "echo": echo, "lowPass": {"on": true, "cutoff": 800}}))
        .unwrap();
    let footsteps = crate::project_cmds::settings_of(&session).sound.group("Footsteps").cloned().unwrap();
    assert!(footsteps.volume < 0.5 && footsteps.echo.on && footsteps.low_pass.on, "the changes are in the project file");

    // Refused, with the file left as it was.
    let before = crate::project_cmds::settings_of(&session).sound;
    for bad in [
        ("sound.group.add", json!({"name": "effects"})),
        ("sound.group.add", json!({"name": "Rain", "parent": "Nowhere"})),
        ("sound.group.set", json!({"name": "Effects", "parent": "Footsteps"})),
        ("sound.group.set", json!({"name": "Music", "volume": 1.5})),
        ("sound.group.set", json!({"name": "Music", "echo": {"on": true, "delay": 9, "feedback": 0.4, "mix": 0.3}})),
        ("sound.group.set", json!({"name": "Music", "duck": {"group": "Music", "amount": 0.5, "attack": 0.1, "release": 0.1}})),
        ("sound.group.set", json!({"name": "Master", "rename": "Main"})),
        ("sound.group.set", json!({"name": "Master", "parent": "Music"})),
        ("sound.group.remove", json!({"name": "Master"})),
        ("sound.group.remove", json!({"name": "Nothing"})),
    ] {
        assert!(registry.execute(&mut session, bad.0, &bad.1).is_err(), "{} accepted {}", bad.0, bad.1);
    }
    assert_eq!(crate::project_cmds::settings_of(&session).sound, before, "nothing refused was written");

    // Renaming follows into the groups that name it; removing hands its groups to its parent.
    registry.execute(&mut session, "sound.group.set", &json!({"name": "Music", "rename": "Score"})).unwrap();
    let sound = crate::project_cmds::settings_of(&session).sound;
    assert_eq!(sound.group("Voices").and_then(|v| v.duck.as_ref()).map(|d| d.group.as_str()), Some("Score"), "the ducking follows the new name");
    registry.execute(&mut session, "sound.group.set", &json!({"name": "Voices", "duck": null})).unwrap();
    assert!(crate::project_cmds::settings_of(&session).sound.group("Voices").is_some_and(|v| v.duck.is_none()), "null stops the ducking");
    let left = registry.execute(&mut session, "sound.group.remove", &json!({"name": "Effects"})).unwrap();
    assert_eq!(names(&left["groups"]), ["Master", "Score", "Voices", "Footsteps"]);
    assert_eq!(left["groups"][3]["parent"], "Master", "Footsteps now plays into Effects' parent");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_project_from_before_sound_groups_opens_with_the_default_groups() {
    let (registry, mut session, dir) = project("old");
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let mut text: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    text["version"] = json!(21);
    text["settings"].as_object_mut().unwrap().remove("sound");
    std::fs::write(&file, serde_json::to_string_pretty(&text).unwrap()).unwrap();
    registry.execute(&mut session, "project.open", &json!({"path": dir})).unwrap();
    let groups = registry.execute(&mut session, "sound.groups", &Value::Null).unwrap()["groups"].clone();
    assert_eq!(names(&groups), ["Master", "Music", "Effects", "Voices"]);
    registry.execute(&mut session, "sound.group.set", &json!({"name": "Music", "volume": 0.5})).unwrap();
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["version"], crate::project_cmds::PROJECT_VERSION, "written at the current version");
    assert_eq!(written["settings"]["sound"]["groups"][1]["volume"], 0.5);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_games_group_volumes_are_kept_for_the_next_play() {
    let (registry, mut session, dir) = project("kept");
    crate::tests::script_file(&dir.join("scripts/quiet.bscript"), &[("setGroupVolume", json!({"group": "Music", "volume": 0.3}))]);
    registry
        .execute(&mut session, "scene.object.create", &json!({"name": "Settings", "components": {"scripts": [{"module": "scripts/quiet.bscript"}]}}))
        .unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
    let kept = super::read_volumes(&session).unwrap();
    assert_eq!(kept.get("Music"), Some(&0.3), "a script's volume is kept in saves: {kept:?}");
    let set = registry.execute(&mut session, "audio.group.setVolume", &json!({"group": "Effects", "volume": 0.6})).unwrap();
    assert_eq!(set["volume"], json!(0.6f32));
    assert!(registry.execute(&mut session, "audio.group.setVolume", &json!({"group": "Nothing", "volume": 0.6})).is_err());
    assert!(registry.execute(&mut session, "audio.group.setVolume", &json!({"group": "Music", "volume": f64::NAN})).is_err());
    #[cfg(feature = "audio")]
    {
        let playing = registry.execute(&mut session, "audio.playing", &Value::Null).unwrap();
        let effects = playing["groups"].as_array().unwrap().iter().find(|g| g["name"] == "Effects").cloned().unwrap();
        assert_eq!(effects["volume"], json!(0.6f32), "the mixer follows an agent's volume: {playing}");
    }
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(
        crate::project_cmds::settings_of(&session).sound.group("Music").map(|g| g.volume),
        Some(1.0),
        "the project's own volume stays as made; the game's settings are apart"
    );
    let (groups, problem) = super::starting(&session);
    assert!(problem.is_none());
    let volume = |name: &str| groups.iter().find(|g| g.name == name).map(|g| g.volume);
    assert_eq!((volume("Music"), volume("Effects")), (Some(0.3), Some(0.6)), "the next play starts with them");
    std::fs::write(dir.join(super::VOLUMES_FILE), "not json").unwrap();
    assert!(super::starting(&session).1.is_some(), "a file that does not read is said");
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "audio")]
#[test]
fn sources_play_into_their_group_and_a_sound_area_changes_it_where_the_listener_is() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-sound-area-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hum.wav"), crate::tests::beep(1.0)).unwrap();
    let source = json!({"clip": "hum.wav", "volume": 1, "looping": true, "playOnStart": true, "spatial": false, "range": 30, "group": "Music"});
    registry.execute(&mut session, "scene.object.create", &json!({"name": "Radio", "components": {"audioSource": source}})).unwrap();
    let area = json!({"group": "Music", "size": [10, 10, 10], "fadeDistance": 4, "volume": 0.5, "lowPass": {"on": true, "cutoff": 500}, "highPass": {"on": false, "cutoff": 200}, "echo": {"on": false, "delay": 0.3, "feedback": 0.3, "mix": 0.3}});
    registry.execute(&mut session, "scene.object.create", &json!({"name": "Cave", "components": {"soundArea": area}})).unwrap();
    let camera = registry.execute(&mut session, "scene.object.create", &json!({"name": "Camera"})).unwrap()["id"].clone();
    registry.execute(&mut session, "scene.component.add", &json!({"id": camera, "component": "camera"})).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("cave.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let music = |registry: &CommandRegistry, session: &mut Session| {
        registry.execute(session, "play.step", &json!({"seconds": 0.05})).unwrap();
        let playing = registry.execute(session, "audio.playing", &Value::Null).unwrap();
        assert_eq!(playing["sounds"][0]["group"], "Music", "the source plays into its group");
        playing["groups"].as_array().unwrap().iter().find(|g| g["name"] == "Music").map_or(0.0, |g| g["level"].as_f64().unwrap())
    };
    let inside = music(&registry, &mut session);
    let place = |x: f64| json!({"id": camera, "component": "transform", "value": {"position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
    registry.execute(&mut session, "scene.component.set", &place(7.0)).unwrap();
    let edge = music(&registry, &mut session);
    registry.execute(&mut session, "scene.component.set", &place(50.0)).unwrap();
    let outside = music(&registry, &mut session);
    assert!(inside < edge && edge < outside, "quieter inside the cave, fading out at its edge: {inside} {edge} {outside}");
    assert!((outside - 1.0).abs() < 1e-6, "outside it the group is as made: {outside}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}
