//! Cutscenes: built with the `timeline.*` and `cutscene.*` commands, posed in the editor, played by
//! a Cutscene Player or a script.

use std::path::PathBuf;

use bayleaf_core::StableId;
use bayleaf_scene::components::Transform;
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A mono 16-bit WAV file of `seconds` at 8 kHz.
fn beep(seconds: f64) -> Vec<u8> {
    let frames = (8_000.0 * seconds) as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + frames * 2).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    for value in [1u16, 1] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in [8_000u32, 16_000] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in [2u16, 16] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(frames * 2).to_le_bytes());
    for _ in 0..frames {
        bytes.extend_from_slice(&8_000i16.to_le_bytes());
    }
    bytes
}

/// A visual script that logs `text` for each `(message, text)` it hears, and runs `actions`
/// (`(message, node kind)`) on the messages they name.
fn listener(file: &std::path::Path, logs: &[(&str, &str)], actions: &[(&str, &str)]) {
    use bayleaf_graph::{Graph, Link, PinRef};
    let catalog = &bayleaf_script::visual::CATALOG;
    let mut graph = Graph::empty(catalog);
    for (message, text) in logs {
        let event = graph.add_node(catalog, "message", [0.0, 0.0]).unwrap();
        graph.set_value(catalog, event, "message", json!(message)).unwrap();
        let log = graph.add_node(catalog, "log", [0.0, 0.0]).unwrap();
        graph.set_value(catalog, log, "message", json!(text)).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(event, "then"), to: PinRef::new(log, "run") }).unwrap();
    }
    for (message, kind) in actions {
        let event = if *message == "start" {
            graph.add_node(catalog, "start", [0.0, 0.0]).unwrap()
        } else {
            let event = graph.add_node(catalog, "message", [0.0, 0.0]).unwrap();
            graph.set_value(catalog, event, "message", json!(message)).unwrap();
            event
        };
        let action = graph.add_node(catalog, kind, [0.0, 0.0]).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(event, "then"), to: PinRef::new(action, "run") }).unwrap();
    }
    std::fs::write(file, graph.to_json()).unwrap();
}

/// A saved scene with a Main camera (the scene's own), two cutscene cameras, a Hero, a Door that
/// logs "door opened" on `open`, and a Director whose Cutscene Player plays `intro.btimeline`: the
/// Hero walks from x 0 to 8 over 4 seconds, the cameras cut from Near (0 s) to Far (2 s), a long
/// sound starts at 1 s, the Hero goes off at 2.5 s and the Door hears `open` at 3 s.
struct Fixture {
    registry: CommandRegistry,
    session: Session,
    dir: PathBuf,
    main: StableId,
    near: StableId,
    far: StableId,
    hero: StableId,
    director: StableId,
}

impl Fixture {
    fn new(name: &str, play_on_start: bool, director_actions: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("bayleaf-cutscene-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("theme.wav"), beep(5.0)).unwrap();
        listener(&dir.join("door.bscript"), &[("open", "door opened")], &[]);
        listener(&dir.join("director.bscript"), &[("cutsceneStarted", "cutscene began"), ("cutsceneFinished", "cutscene ended")], director_actions);
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("main.bscene")})).unwrap();
        let mut f = Self {
            registry,
            session,
            dir,
            main: StableId::from_u128(0),
            near: StableId::from_u128(0),
            far: StableId::from_u128(0),
            hero: StableId::from_u128(0),
            director: StableId::from_u128(0),
        };
        f.main = f.object(json!({"name": "Main", "components": {"camera": {"projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 1000}}}));
        f.near = f.object(json!({"name": "Near", "components": {"camera": {"projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 1000}, "transform": {"position": [0, 1, 5], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}));
        f.far = f.object(json!({"name": "Far", "components": {"camera": {"projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 1000}, "transform": {"position": [0, 10, 40], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}));
        f.hero = f.object(json!({"name": "Hero"}));
        let door = f.object(json!({"name": "Door", "components": {"scripts": [{"module": "door.bscript"}]}}));
        let path = f.dir.join("intro.btimeline");
        f.run("timeline.new", json!({"cutscene": true, "length": 4.0, "path": path}));
        let position = json!({"component": "transform", "field": "position"});
        f.run("timeline.key.set", json!({"part": f.hero, "track": position, "time": 0.0, "value": [0, 0, 0], "ease": "linear"}));
        f.run("timeline.key.set", json!({"part": f.hero, "track": position, "time": 4.0, "value": [8, 0, 0]}));
        f.run("cutscene.key.set", json!({"track": {"kind": "cuts"}, "time": 0.0, "camera": f.near}));
        f.run("cutscene.key.set", json!({"track": {"kind": "cuts"}, "time": 2.0, "camera": f.far}));
        let music = f.run("cutscene.track.add", json!({"kind": "sound", "name": "Music"}))["track"].clone();
        f.run("cutscene.key.set", json!({"track": music, "time": 1.0, "sound": "theme.wav", "volume": 0.5}));
        let story = f.run("cutscene.track.add", json!({"kind": "event", "name": "Story"}))["track"].clone();
        f.run("cutscene.key.set", json!({"track": story, "time": 3.0, "message": "open", "target": door}));
        let shown = f.run("cutscene.track.add", json!({"kind": "active", "part": f.hero}))["track"].clone();
        f.run("cutscene.key.set", json!({"track": shown, "time": 2.5, "on": false}));
        f.run("timeline.save", json!({}));
        f.run("timeline.close", json!({}));
        let player = json!({"cutscene": "intro.btimeline", "playOnStart": play_on_start, "end": "once", "speed": 1, "skippable": true});
        f.director = f.object(json!({"name": "Director", "components": {"cutscenePlayer": player, "scripts": [{"module": "director.bscript"}]}}));
        f.run("scene.save", json!({}));
        f
    }

    fn object(&mut self, params: Value) -> StableId {
        StableId::parse_hex(self.run("scene.object.create", params)["id"].as_str().unwrap()).unwrap()
    }

    fn run(&mut self, id: &str, params: Value) -> Value {
        self.registry.execute(&mut self.session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
    }

    /// Steps play mode on to `seconds` since it started, in tenths.
    fn play_to(&mut self, seconds: f64) {
        while self.session.play_time() < seconds - 1e-6 {
            let step = (seconds - self.session.play_time()).min(0.1);
            self.run("play.step", json!({"seconds": step}));
        }
    }

    fn camera(&self) -> Option<StableId> {
        bayleaf_render::camera_object(self.session.scene())
    }

    fn x(&self) -> f64 {
        self.session.scene().get::<Transform>(self.hero).map_or(0.0, |t| t.position[0])
    }

    fn said(&self, text: &str) -> usize {
        self.session.console().iter().filter(|l| l.text.contains(text)).count()
    }

    /// How many copies of the cutscene's sound play.
    fn themes(&mut self) -> usize {
        let playing = self.run("audio.playing", Value::Null);
        playing["sounds"].as_array().unwrap().iter().filter(|s| s["source"] == "theme.wav").count()
    }

    fn state(&mut self) -> String {
        let status = self.run("cutscene.status", json!({"id": self.director}));
        status["cutscenes"][0]["state"].as_str().unwrap().to_owned()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

#[test]
fn a_cutscene_played_through_cuts_its_cameras_moves_its_objects_and_does_each_key_once() {
    let mut f = Fixture::new("through", true, &[]);
    assert_eq!(f.camera(), Some(f.main), "out of play the scene's own camera shows");
    f.run("play.start", Value::Null);
    assert_eq!(f.camera(), Some(f.near), "its first cut shows at once");
    assert_eq!(f.said("cutscene began"), 1, "the Director's scripts hear it start");
    f.play_to(1.5);
    let x = f.x();
    assert!(x > 1.0 && x < 4.0, "the Hero walks with the cutscene: {x}");
    if cfg!(feature = "audio") {
        assert_eq!(f.themes(), 1, "the sound started as the playhead passed it");
    }
    f.play_to(2.6);
    assert_eq!(f.camera(), Some(f.far), "the second cut shows from its moment");
    assert!(!f.session.scene().is_shown(f.hero), "the Hero went off at 2.5 s");
    assert_eq!(f.said("door opened"), 0, "the event waits for its moment");
    f.play_to(3.5);
    assert_eq!(f.said("door opened"), 1, "the Door heard its message");
    if cfg!(feature = "audio") {
        assert_eq!(f.themes(), 1, "the sound started once");
    }
    f.play_to(5.0);
    assert_eq!(f.said("door opened"), 1, "each event happens once");
    assert_eq!(f.said("cutscene ended"), 1, "the Director's scripts hear it end");
    assert_eq!(f.state(), "stopped", "played once, it stops at its end");
    assert_eq!(f.camera(), Some(f.main), "and the scene's own camera shows again");
    assert!((f.x() - 8.0).abs() < 1e-3, "the Hero stays where the cutscene left it");
    f.run("play.stop", Value::Null);
    assert!(f.session.scene().is_shown(f.hero), "stopping play brings the scene back as it was");
    assert_eq!(f.x(), 0.0);
}

/// A Cutscene Player off when play starts waits: switched on later, it is read then and starts as
/// its Play On Start says.
#[test]
fn a_cutscene_player_off_when_play_starts_starts_when_it_comes_on() {
    let mut f = Fixture::new("off-on", true, &[]);
    f.run("scene.object.setActive", json!({"ids": [f.director], "active": false}));
    f.run("play.start", Value::Null);
    f.play_to(0.5);
    assert_eq!(f.camera(), Some(f.main), "off, it does not play");
    assert_eq!(f.x(), 0.0);
    let off = f.registry.execute(&mut f.session, "cutscene.play", &json!({"id": f.director})).unwrap_err().to_string();
    assert!(off.contains("off"), "a command says it is off: {off}");
    f.run("scene.object.setActive", json!({"ids": [f.director], "active": true}));
    f.play_to(0.6);
    assert_eq!(f.camera(), Some(f.near), "on, it starts at once");
    f.play_to(2.0);
    let x = f.x();
    assert!(x > 1.0 && x < 4.0, "and plays from its start: {x}");
    assert_eq!(f.said("cutscene began"), 1, "its scripts hear it start once");
    // Off and on again, it does not start over.
    f.run("scene.object.setActive", json!({"ids": [f.director], "active": false}));
    f.play_to(2.1);
    f.run("scene.object.setActive", json!({"ids": [f.director], "active": true}));
    f.play_to(2.3);
    assert_eq!(f.said("cutscene began"), 1, "coming on again does not start it over");
    f.run("play.stop", Value::Null);

    // Without Play On Start, coming on reads it and it waits to be played.
    let mut f = Fixture::new("off-on-waits", false, &[]);
    f.run("scene.object.setActive", json!({"ids": [f.director], "active": false}));
    f.run("play.start", Value::Null);
    f.play_to(0.3);
    f.run("scene.object.setActive", json!({"ids": [f.director], "active": true}));
    f.play_to(0.6);
    assert_eq!(f.camera(), Some(f.main), "it does not play by itself");
    assert_eq!(f.state(), "stopped", "but it is read");
    f.run("cutscene.play", json!({"id": f.director}));
    assert_eq!(f.camera(), Some(f.near));
    f.run("play.stop", Value::Null);
}

#[test]
fn moving_a_cutscene_forward_sends_what_it_passes_without_sounds_and_back_sends_nothing() {
    let mut f = Fixture::new("seek", false, &[]);
    f.run("play.start", Value::Null);
    assert_eq!(f.state(), "stopped", "without Play On Start it waits");
    assert_eq!(f.camera(), Some(f.main));
    f.run("cutscene.play", json!({"id": f.director}));
    f.run("cutscene.seek", json!({"id": f.director, "time": 3.5}));
    assert_eq!(f.said("door opened"), 1, "the message it passed over arrives");
    if cfg!(feature = "audio") {
        assert_eq!(f.themes(), 0, "a sound passed over does not play");
    }
    assert_eq!(f.camera(), Some(f.far), "it shows the camera of its moment");
    f.run("cutscene.seek", json!({"id": f.director, "time": 0.5}));
    assert_eq!(f.said("door opened"), 1, "going back sends nothing");
    assert_eq!(f.camera(), Some(f.near));
    // Paused, it stays where it is.
    f.run("cutscene.pause", json!({"id": f.director}));
    let at = f.x();
    f.play_to(1.0);
    assert_eq!(f.x(), at, "paused, nothing moves");
    assert_eq!(f.state(), "paused");
    f.run("cutscene.pause", json!({"id": f.director, "paused": false}));
    // Skipped, the messages it skips still arrive, and the end is told as skipped.
    f.run("cutscene.skip", json!({"id": f.director}));
    assert_eq!(f.said("door opened"), 2, "played again past the event, it is sent again");
    assert_eq!(f.said("cutscene ended"), 1);
    assert_eq!(f.state(), "stopped");
    assert_eq!(f.camera(), Some(f.main));
    // Not skippable, it refuses.
    f.run("cutscene.play", json!({"id": f.director}));
    let mut player = f.session.scene().component(f.director, "cutscenePlayer").unwrap();
    player["skippable"] = json!(false);
    f.run("scene.component.set", json!({"id": f.director, "component": "cutscenePlayer", "value": player}));
    assert!(f.registry.execute(&mut f.session, "cutscene.skip", &json!({"id": f.director})).is_err(), "a cutscene that is not skippable plays out");
    f.run("play.stop", Value::Null);
}

#[test]
fn a_script_starts_a_cutscene_and_stops_it() {
    let mut f = Fixture::new("script", false, &[("start", "playCutscene"), ("halt", "stopCutscene")]);
    f.run("play.start", Value::Null);
    f.play_to(0.2);
    assert_eq!(f.state(), "playing", "the script's Play Cutscene started it");
    assert_eq!(f.said("cutscene began"), 1);
    assert_eq!(f.camera(), Some(f.near));
    f.run("play.message", json!({"id": f.director, "name": "halt"}));
    assert_eq!(f.state(), "stopped", "its Stop Cutscene stopped it");
    assert_eq!(f.camera(), Some(f.main), "and the scene's own camera shows again");
    assert_eq!(f.said("cutscene ended"), 0, "a stop is not an end");
    let x = f.x();
    f.play_to(1.0);
    assert_eq!(f.x(), x, "stopped, it moves nothing");
    f.run("play.stop", Value::Null);
}

#[test]
fn the_editor_poses_a_cutscene_at_the_playhead_with_its_camera_and_puts_it_back() {
    let mut f = Fixture::new("pose", false, &[]);
    f.run("timeline.open", json!({"path": f.dir.join("intro.btimeline")}));
    let dirty = f.session.is_dirty();
    let history = f.session.history().len();
    f.run("timeline.seek", json!({"time": 3.0}));
    assert_eq!(f.camera(), Some(f.far), "the playhead shows its cut's camera");
    assert!(!f.session.scene().is_shown(f.hero), "and hides what is off then");
    assert!(f.x() > 5.0, "and poses its parts");
    assert_eq!(f.said("door opened"), 0, "the editor's playhead sends no messages");
    // A cutscene edit keeps the pose on show.
    f.run("cutscene.key.set", json!({"track": {"kind": "cuts"}, "time": 3.0, "camera": f.near}));
    assert_eq!(f.camera(), Some(f.near), "the pose follows the edit");
    assert_eq!(f.session.is_dirty(), dirty, "the pose does not dirty the scene");
    assert_eq!(f.session.history().len(), history + 1, "only the edit is an undo step");
    f.run("scene.object.create", json!({"name": "Other"}));
    assert_eq!(f.camera(), Some(f.main), "any other command ends the pose");
    assert!(f.session.scene().is_shown(f.hero));
    assert_eq!(f.x(), 0.0);
}

#[test]
fn cutscene_edits_are_checked_and_a_wrong_one_changes_nothing() {
    let mut f = Fixture::new("checks", false, &[]);
    f.run("timeline.open", json!({"path": f.dir.join("intro.btimeline")}));
    let before = f.session.timeline().unwrap().timeline.clone();
    let refused = [
        ("cutscene.key.set", json!({"track": {"kind": "cuts"}, "time": 1.0})),
        ("cutscene.key.set", json!({"track": {"kind": "cuts"}, "time": 9.0, "camera": f.near})),
        ("cutscene.key.set", json!({"track": {"kind": "cuts"}, "time": 1.0, "camera": f.near, "sound": "theme.wav"})),
        ("cutscene.key.set", json!({"track": {"kind": "sound", "index": 0}, "time": 1.0, "volume": 100})),
        ("cutscene.key.set", json!({"track": {"kind": "sound", "index": 7}, "time": 1.0, "sound": "theme.wav"})),
        ("cutscene.key.set", json!({"track": {"kind": "event", "index": 0}, "time": 1.0, "message": "a\u{7}b"})),
        ("cutscene.key.set", json!({"track": {"kind": "cuts"}, "time": 1.0, "camera": StableId::from_u128(77)})),
        ("cutscene.track.add", json!({"kind": "active", "part": f.hero})),
        ("cutscene.track.add", json!({"kind": "sound", "part": f.hero})),
        ("cutscene.track.remove", json!({"track": {"kind": "cuts"}})),
        ("cutscene.key.remove", json!({"track": {"kind": "cuts"}, "time": 1.0})),
        ("cutscene.key.move", json!({"track": {"kind": "cuts"}, "time": 2.0, "to": -1.0})),
    ];
    for (id, params) in refused {
        assert!(f.registry.execute(&mut f.session, id, &params).is_err(), "{id} took {params}");
        assert_eq!(f.session.timeline().unwrap().timeline, before, "{id} with {params} changed the cutscene");
    }
    // A Keyframe Animation has no scene tracks.
    f.run("timeline.close", json!({}));
    f.run("scene.prefab.create", json!({"id": f.hero, "path": "hero.bprefab"}));
    f.run("timeline.new", json!({"prefab": "hero.bprefab"}));
    assert!(f.registry.execute(&mut f.session, "cutscene.track.add", &json!({"kind": "sound"})).is_err());
    // Moved and removed, keys go where they are told.
    f.run("timeline.close", json!({"discard": true}));
    f.run("timeline.open", json!({"path": f.dir.join("intro.btimeline")}));
    f.run("cutscene.key.move", json!({"track": {"kind": "cuts"}, "time": 2.0, "to": 1.0}));
    f.run("cutscene.key.remove", json!({"track": {"kind": "cuts"}, "time": 0.0}));
    let cuts: Vec<f32> = f.session.timeline().unwrap().timeline.cutscene.as_ref().unwrap().cuts.iter().map(|c| c.time).collect();
    assert_eq!(cuts, [1.0]);
    let dropped = f.run("timeline.set", json!({"length": 2.0}));
    assert!(dropped["dropped"].as_u64().unwrap() >= 2, "a shorter cutscene drops the event and the Hero's last key: {dropped}");
}

#[test]
fn a_cutscene_outside_the_folders_an_agent_may_read_does_not_play() {
    let mut f = Fixture::new("confined", false, &[]);
    // The same cutscene, beside the project folder.
    let outside = f.dir.with_extension("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::copy(f.dir.join("intro.btimeline"), outside.join("intro.btimeline")).unwrap();
    let mut player = f.session.scene().component(f.director, "cutscenePlayer").unwrap();
    player["cutscene"] = json!(format!("../{}/intro.btimeline", outside.file_name().unwrap().to_string_lossy()));
    f.run("scene.component.set", json!({"id": f.director, "component": "cutscenePlayer", "value": player}));
    let dir = f.dir.clone();
    f.session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    f.run("play.start", Value::Null);
    assert!(f.registry.execute(&mut f.session, "cutscene.play", &json!({"id": f.director})).is_err(), "the cutscene file is outside the roots");
    assert_eq!(f.camera(), Some(f.main));
    f.run("play.stop", Value::Null);
    std::fs::remove_dir_all(&outside).ok();
}

#[test]
fn a_render_at_the_playhead_of_a_cutscene_shows_its_cut_camera() {
    let mut f = Fixture::new("render", false, &[]);
    // Near looks at a red card, Far at a blue one far off.
    let card = |color: [f32; 4], z: f64| json!({"sprite": {"color": color, "size": [40, 40]}, "transform": {"position": [0, 0, z], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
    f.object(json!({"name": "Red", "components": card([1.0, 0.0, 0.0, 1.0], 0.0)}));
    let blue = f.object(json!({"name": "Blue", "components": card([0.0, 0.0, 1.0, 1.0], 0.0)}));
    f.run("scene.component.set", json!({"id": f.far, "component": "transform", "value": {"position": [500, 0, 5], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}));
    f.run("scene.component.set", json!({"id": blue, "component": "transform", "value": {"position": [500, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}));
    f.run("scene.component.set", json!({"id": f.near, "component": "transform", "value": {"position": [0, 0, 5], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}));
    f.run("timeline.open", json!({"path": f.dir.join("intro.btimeline")}));
    let render = |f: &mut Fixture, name: &str| {
        let png = f.dir.join(name);
        f.registry.execute(&mut f.session, "scene.render", &json!({"path": png, "width": 32, "height": 32})).ok()?;
        let image = bayleaf_render::assets::load_image(&png).unwrap();
        let i = (16 * image.width as usize + 16) * 4;
        Some([image.rgba[i], image.rgba[i + 2]])
    };
    f.run("timeline.seek", json!({"time": 0.5}));
    let Some([red, blue_at_near]) = render(&mut f, "near.png") else {
        assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "no GPU to render with");
        return; // no GPU here
    };
    assert!(red > blue_at_near, "at 0.5 s the Near camera sees the red card: {red} {blue_at_near}");
    f.run("timeline.seek", json!({"time": 3.0}));
    let [red, blue] = render(&mut f, "far.png").unwrap();
    assert!(blue > red, "at 3 s the cut to Far shows the blue card: {red} {blue}");
}

impl Fixture {
    fn intensity(&self, id: StableId) -> f64 {
        self.session.scene().component(id, "pointLight").ok().and_then(|l| l["intensity"].as_f64()).unwrap_or(f64::NAN)
    }
}

#[test]
fn light_and_post_processing_tracks_animate_their_values_and_the_pose_puts_them_back() {
    let mut f = Fixture::new("light", false, &[]);
    let lamp = f.object(json!({"name": "Lamp", "components": {"pointLight": {"color": [1, 1, 1], "intensity": 1, "range": 10}}}));
    f.run("scene.save", json!({}));
    f.run("timeline.open", json!({"path": f.dir.join("intro.btimeline")}));
    assert!(
        f.registry.execute(&mut f.session, "cutscene.track.add", &json!({"kind": "light", "part": f.hero, "value": "intensity"})).is_err(),
        "the Hero has no light"
    );
    let bright = f.run("cutscene.track.add", json!({"kind": "light", "part": lamp, "value": "intensity"}))["track"].clone();
    assert_eq!(bright, json!({"kind": "light", "part": lamp, "value": "intensity"}));
    assert!(
        f.registry.execute(&mut f.session, "cutscene.track.add", &json!({"kind": "light", "part": lamp, "value": "intensity"})).is_err(),
        "one track a value"
    );
    f.run("cutscene.key.set", json!({"track": bright, "time": 0.0, "value": 1.0, "ease": "linear"}));
    f.run("cutscene.key.set", json!({"track": bright, "time": 4.0, "value": 9.0}));
    assert!(
        f.registry.execute(&mut f.session, "cutscene.key.set", &json!({"track": bright, "time": 1.0, "value": [1, 2]})).is_err(),
        "an intensity is a number"
    );
    let tint = f.run("cutscene.track.add", json!({"kind": "light", "part": lamp, "value": "color"}))["track"].clone();
    f.run("cutscene.key.set", json!({"track": tint, "time": 0.0, "value": [1, 0, 0]}));
    let grey = f.run("cutscene.track.add", json!({"kind": "post", "value": "saturation"}))["track"].clone();
    f.run("cutscene.key.set", json!({"track": grey, "time": 0.0, "value": 1.0, "ease": "linear"}));
    f.run("cutscene.key.set", json!({"track": grey, "time": 4.0, "value": 0.0}));
    assert!(f.registry.execute(&mut f.session, "cutscene.key.set", &json!({"track": grey, "time": 1.0, "value": 3.0})).is_err(), "saturation goes to 2");

    f.run("timeline.seek", json!({"time": 2.0}));
    let halfway = f.intensity(lamp);
    assert!(halfway > 4.0 && halfway < 6.0, "the light's intensity halfway between its keys: {halfway}");
    let light = f.session.scene().component(lamp, "pointLight").unwrap();
    assert_eq!(light["color"], json!([1.0, 0.0, 0.0]), "and its colour keyed");
    let saturation = f.session.scene().post_keys().saturation.unwrap_or(f32::NAN);
    assert!(saturation > 0.3 && saturation < 0.7, "the picture's saturation halfway: {saturation}");
    f.run("scene.object.create", json!({"name": "Other"}));
    assert_eq!(f.intensity(lamp), 1.0, "the pose ends with the light as it was");
    assert!(f.session.scene().post_keys().is_empty(), "and the picture's own post-processing");

    // Saved and read again, a timeline of format 4 keeps them.
    f.run("timeline.save", json!({}));
    let text = std::fs::read_to_string(f.dir.join("intro.btimeline")).unwrap();
    let read = bayleaf_scene::timeline::Timeline::from_json(&text).unwrap();
    assert_eq!(read.version, 4);
    assert_eq!(read.part(lamp).map(|p| p.lights.len()), Some(2));
    assert_eq!(read.cutscene.as_ref().map(|c| c.post.len()), Some(1));
    f.run("timeline.close", json!({}));

    // Played, the light brightens and the picture greys; stopped, the picture is its own again.
    f.run("play.start", Value::Null);
    f.run("cutscene.play", json!({"id": f.director}));
    f.play_to(3.0);
    assert!(f.intensity(lamp) > 5.0, "{}", f.intensity(lamp));
    assert!(f.session.scene().post_keys().saturation.is_some_and(|s| s < 0.5));
    f.run("cutscene.stop", json!({"id": f.director}));
    assert!(f.session.scene().post_keys().is_empty(), "a stopped cutscene keys the picture no more");
    f.run("play.stop", Value::Null);
}

#[test]
fn a_sound_track_placed_at_an_object_plays_from_it_and_a_skip_stops_it() {
    let mut f = Fixture::new("placed", false, &[]);
    let radio = f.object(json!({"name": "Radio", "components": {"transform": {"position": [20, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}));
    f.run("scene.save", json!({}));
    f.run("timeline.open", json!({"path": f.dir.join("intro.btimeline")}));
    let music = json!({"kind": "sound", "index": 0});
    assert!(f.registry.execute(&mut f.session, "cutscene.track.set", &json!({"track": music, "range": 12.0})).is_err(), "a range needs a place");
    assert!(f.registry.execute(&mut f.session, "cutscene.track.set", &json!({"track": {"kind": "cuts"}, "at": radio})).is_err(), "only sounds are placed");
    f.run("cutscene.track.set", json!({"track": music, "at": radio}));
    f.run("cutscene.track.set", json!({"track": music, "range": 12.0, "name": "Radio Music"}));
    let track = f.session.timeline().unwrap().timeline.cutscene.as_ref().unwrap().sounds[0].clone();
    assert_eq!((track.name.as_str(), track.at.map(|a| (a.object, a.range))), ("Radio Music", Some((radio, 12.0))));
    f.run("edit.undo", Value::Null);
    let track = f.session.timeline().unwrap().timeline.cutscene.as_ref().unwrap().sounds[0].clone();
    assert_eq!(track.at.map(|a| a.range), Some(bayleaf_scene::timeline::SOUND_RANGE), "each change an undo step");
    f.run("cutscene.track.set", json!({"track": music, "range": 12.0}));
    f.run("timeline.save", json!({}));
    f.run("timeline.close", json!({}));

    f.run("play.start", Value::Null);
    f.run("cutscene.play", json!({"id": f.director}));
    f.play_to(1.5);
    if cfg!(feature = "audio") {
        let playing = f.run("audio.playing", Value::Null);
        let sound = playing["sounds"].as_array().unwrap().iter().find(|s| s["source"] == "theme.wav").cloned().expect("the placed sound plays");
        assert_eq!(sound["object"], json!(radio), "from the Radio's place, following it");
        f.run("cutscene.skip", json!({"id": f.director}));
        assert_eq!(f.themes(), 0, "a skip stops the sounds it placed in the world too");
    }
    // Back to everywhere.
    f.run("play.stop", Value::Null);
    f.run("timeline.open", json!({"path": f.dir.join("intro.btimeline")}));
    f.run("cutscene.track.set", json!({"track": music, "at": null}));
    assert!(f.session.timeline().unwrap().timeline.cutscene.as_ref().unwrap().sounds[0].at.is_none());
}
