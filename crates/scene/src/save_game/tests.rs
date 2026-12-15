use super::*;
use crate::components::SceneComponent;
use serde_json::json;

fn id(n: u128) -> StableId {
    StableId::parse_hex(&format!("{n:032x}")).unwrap()
}

fn sample() -> SaveGame {
    let mut properties = BTreeMap::new();
    properties.insert("health".to_owned(), PropertyValue::Number(42.0));
    SaveGame {
        scene: Some("scenes/main.bscene".to_owned()),
        saved_at: time_text(1_765_000_000),
        play_time: 12.5,
        label: "The harbour".to_owned(),
        picture: Some("iVBORw0KGgo=".to_owned()),
        game: BTreeMap::from([("coins".to_owned(), 7.0)]),
        players: BTreeMap::new(),
        objects: vec![ObjectState {
            id: id(1),
            components: BTreeMap::from([("transform".to_owned(), json!({"position": [1, 2, 3], "rotation": [0, 0, 0], "scale": [1, 1, 1]}))]),
            scripts: vec![ScriptState { index: 0, module: "scripts/mover.wasm".to_owned(), properties }],
            velocity: Some([0.0, -2.0, 0.0]),
            carried: Some([0.0, 0.0, 0.0]),
        }],
        spawned: vec![SpawnedCopy { prefab: "prefabs/coin.bprefab".to_owned(), parent: None, ids: vec![id(9), id(10)] }],
        removed: vec![id(3)],
    }
}

#[test]
fn a_slot_reads_back_as_it_was_written() {
    let save = sample();
    let text = save.to_text();
    assert!(text.starts_with("{\n  \"format\": \"bayleaf.save\",\n  \"version\": 1,"), "the format and version come first: {text}");
    assert_eq!(SaveGame::from_text(&text).unwrap(), save);
}

#[test]
fn newer_and_unknown_versions_are_refused_in_words() {
    let newer = SaveGame::from_text(r#"{"format": "bayleaf.save", "version": 2, "savedAt": "2026-12-15T10:30:00Z"}"#).unwrap_err().to_string();
    assert!(newer.contains("newer version") && newer.contains("up to 1"), "{newer}");
    let never = SaveGame::from_text(r#"{"format": "bayleaf.save", "version": 0, "savedAt": "2026-12-15T10:30:00Z"}"#).unwrap_err().to_string();
    assert!(never.contains("ever wrote"), "{never}");
    let other = SaveGame::from_text(r#"{"format": "bayleaf.scene", "version": 1}"#).unwrap_err().to_string();
    assert!(other.contains("not a save game"), "{other}");
}

/// Hostile-input sweep of slot files: each is refused with a reason, and nothing panics.
#[test]
fn hostile_slot_files_are_refused_without_panicking() {
    let fine = serde_json::from_str::<Value>(&sample().to_text()).unwrap();
    let with = |pointer: &str, value: Value| {
        let mut file = fine.clone();
        *file.pointer_mut(pointer).unwrap() = value;
        file.to_string()
    };
    let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let hostile = [
        String::new(),
        "{".to_owned(),
        "null".to_owned(),
        "[]".to_owned(),
        deep,
        "{\"format\": \"bayleaf.save\", \"version\": 4294967296}".to_owned(),
        "{\"format\": 5, \"version\": \"one\"}".to_owned(),
        with("/scene", json!("../../outside.bscene")),
        with("/scene", json!("C:/Windows/main.bscene")),
        with("/scene", json!("/etc/main.bscene")),
        with("/scene", json!("scenes/main.png")),
        with("/savedAt", json!("yesterday")),
        with("/playTime", json!(-1)),
        with("/playTime", json!("forever")),
        with("/label", json!("x".repeat(MAX_LABEL + 1))),
        with("/label", json!("line\nbreak")),
        with("/picture", json!("<script>")),
        with("/picture", json!("A".repeat(MAX_PICTURE + 1))),
        with("/game", json!({"": 1})),
        with("/game", json!({"coins": "many"})),
        with("/objects/0/id", json!("not-hex")),
        with("/objects/0/components", json!({"savedObject": {}})),
        with("/objects/0/components", json!({"scripts": []})),
        with("/objects/0/components", json!({"../../etc": 1})),
        with("/objects/0/scripts/0/index", json!(usize::MAX)),
        with("/objects/0/scripts/0/module", json!("")),
        with("/objects/0/scripts/0/properties", json!({"a:b": 1})),
        with("/objects/0/scripts/0/properties", json!({"speed": f64::MAX})),
        with("/objects/0/velocity", json!([1e30, 0, 0])),
        with("/objects/0/carried", json!([0, 0])),
        with("/objects", json!([{"id": format!("{:032x}", 1)}, {"id": format!("{:032x}", 1)}])),
        with("/spawned/0/prefab", json!("../../outside.bprefab")),
        with("/spawned/0/prefab", json!("prefabs/coin.bscene")),
        with("/spawned/0/ids", json!([])),
        with("/spawned/0/ids", json!([format!("{:032x}", 9), format!("{:032x}", 9)])),
        with("/removed", json!([format!("{:032x}", 9)])),
        with("/removed", json!("all")),
        with("/version", json!(1)).replace("\"removed\"", "\"unexpected\""),
    ];
    for text in hostile {
        assert!(SaveGame::from_text(&text).is_err(), "accepted {}", &text[..text.len().min(200)]);
    }
}

#[test]
fn slot_names_that_could_leave_the_folder_are_refused() {
    for good in ["slot1", "Chapter 2", "auto-save_3", "Zapis gry", "a.b"] {
        assert!(valid_slot_name(good), "{good} is refused");
    }
    for bad in ["", "../x", "..", "a/b", "a\\b", "C:x", "/root", ".hidden", "trailing ", "end.", "con", "NUL.txt", "COM1", "lpt9", "tab\there", &"x".repeat(65)]
    {
        assert!(!valid_slot_name(bad), "{bad:?} is accepted");
        assert!(slot_name_problem(bad).is_some());
    }
}

#[test]
fn times_are_written_in_utc_and_shown_to_the_minute() {
    let text = time_text(1_765_794_600);
    assert_eq!(text, "2025-12-15T10:30:00Z");
    assert_eq!(time_shown(&text), "2025-12-15 10:30 UTC");
    assert_eq!(time_shown("not a time"), "not a time", "a text that is no time is shown as it is");
}

#[test]
fn a_saved_object_keeps_what_it_names() {
    let chosen = SavedObject {
        all_components: false,
        components: vec!["transform".to_owned()],
        all_properties: false,
        properties: vec!["health".to_owned()],
        ..Default::default()
    };
    assert!(chosen.keeps_component("transform") && !chosen.keeps_component("rigidBody"));
    assert!(chosen.keeps_property("health") && !chosen.keeps_property("speed"));
    let all = SavedObject::default();
    assert!(all.keeps_component("rigidBody") && !all.keeps_component("scripts") && !all.keeps_component("savedObject"), "never the list of scripts or itself");
    assert!(SavedObject { components: vec!["scripts".to_owned()], ..Default::default() }.validate().is_err());
    assert!(SavedObject { components: vec!["noSuchThing".to_owned()], ..Default::default() }.validate().is_err());
    assert!(SavedObject { properties: vec!["a:b".to_owned()], ..Default::default() }.validate().is_err());
    assert!(SavedObject { components: vec!["transform".to_owned(), "transform".to_owned()], ..Default::default() }.validate().is_err());
}
