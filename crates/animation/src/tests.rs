use std::sync::Arc;

use bayleaf_assets::skeleton::Skeleton;
use bayleaf_core::math::Vec3;

use crate::{ClipEvent, Clips, Motion, Number, Parameter, Player};

/// The generated arm model (`bayleaf_assets::fixtures`): Root, Arm under it, Hand under Arm.
fn arm(events: &[(String, ClipEvent)]) -> (Arc<Skeleton>, Clips) {
    let dir = std::env::temp_dir().join(format!("bayleaf-animation-{}-{}", std::process::id(), rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let model = bayleaf_assets::load_model(&bayleaf_assets::fixtures::skinned_arm(&dir).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let skeleton = model.skeleton.unwrap();
    let clips = Clips::of_model(&skeleton, events);
    (skeleton, clips)
}

fn rand_suffix() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn once(clip: &str) -> Motion {
    Motion::Clip { clip: clip.to_owned(), speed: 1.0, looping: false }
}

/// Where the player puts the Arm joint now (its place against Root, which stays at rest).
fn arm_at(player: &Player, skeleton: &Skeleton, clips: &Clips) -> Vec3 {
    player.pose(skeleton, clips).locals[1].translation
}

#[test]
fn a_fade_carries_one_clip_into_the_next_over_its_time() {
    let (skeleton, clips) = arm(&[]);
    let mut player = Player::new();
    player.play("", once("Stretch"), 0.0).unwrap();
    player.advance(&skeleton, &clips, 1.0);
    let stretched = arm_at(&player, &skeleton, &clips);
    assert!(stretched.x > 1.4, "Stretch at its end: {stretched}");
    player.play("", once("Raise"), 1.0).unwrap();
    player.advance(&skeleton, &clips, 0.5);
    let halfway = arm_at(&player, &skeleton, &clips);
    assert!(halfway.x > 0.1 && halfway.x < stretched.x - 0.1, "half way through the fade, part stretched: {halfway}");
    assert!(halfway.y > 0.05 && halfway.y < 0.5, "and part raised: {halfway}");
    assert!(player.layers()[0].fading());
    player.advance(&skeleton, &clips, 0.6);
    let raised = arm_at(&player, &skeleton, &clips);
    assert!(raised.x.abs() < 1e-3 && raised.y > 0.99, "after the fade, Raise alone: {raised}");
    assert!(!player.layers()[0].fading(), "the finished fade lets the old clip go");
    player.stop("", 0.0);
    assert!(arm_at(&player, &skeleton, &clips).length() < 1e-4 && !player.is_playing(), "stopped, at rest");
}

#[test]
fn a_mix_weighs_its_clips_by_where_a_parameter_lies() {
    let (skeleton, clips) = arm(&[]);
    let mut player = Player::new();
    let mix = Motion::Mix { items: vec![(once("Stretch"), 0.0), (once("Raise"), 1.0)], by: Number::Parameter("aim".to_owned()) };
    player.play("", mix, 0.0).unwrap();
    player.advance(&skeleton, &clips, 1.0);
    let mut at = |aim: f32| {
        player.set_parameter("aim", Parameter::Number(aim)).unwrap();
        arm_at(&player, &skeleton, &clips)
    };
    let (low, high, past) = (at(0.25), at(0.75), at(5.0));
    assert!(low.x > high.x && low.y < high.y, "more Raise as aim rises: {low} then {high}");
    assert!(low.x > 0.0 && low.y > 0.0, "both clips show between their points: {low}");
    assert!(past.x.abs() < 1e-4 && past.y > 0.99, "past the last point, that clip alone: {past}");
}

#[test]
fn a_layer_plays_only_on_its_joint_and_the_nodes_under_it() {
    let (skeleton, clips) = arm(&[]);
    assert_eq!(skeleton.mask("Arm"), Some(vec![0.0, 1.0, 1.0]), "Arm and Hand, not Root");
    assert_eq!(skeleton.mask("Missing"), None);
    let mut player = Player::new();
    player.play("", once("Stretch"), 0.0).unwrap();
    // Raise moves Arm, which a layer on Hand does not cover.
    player.play("Hand", once("Raise"), 0.0).unwrap();
    player.advance(&skeleton, &clips, 1.0);
    let beside = arm_at(&player, &skeleton, &clips);
    assert!(beside.x > 1.4 && beside.y.abs() < 1e-4, "a layer on Hand leaves Arm to the base: {beside}");
    player.play("Arm", once("Raise"), 0.0).unwrap();
    player.advance(&skeleton, &clips, 1.0);
    let over = arm_at(&player, &skeleton, &clips);
    assert!(over.y > 0.99, "a layer on Arm moves it: {over}");
    player.stop("Arm", 1.0);
    player.advance(&skeleton, &clips, 0.5);
    let stopping = arm_at(&player, &skeleton, &clips);
    assert!(stopping.y > 0.1 && stopping.y < 0.9, "a stopping layer fades out: {stopping}");
    player.advance(&skeleton, &clips, 0.6);
    assert!(player.layer("Arm").is_none() && arm_at(&player, &skeleton, &clips).y.abs() < 1e-4, "and goes");
}

#[test]
fn clip_events_arrive_once_each_time_their_moment_passes() {
    let marks =
        [("Stretch".to_owned(), ClipEvent { time: 0.25, name: "step".to_owned() }), ("Stretch".to_owned(), ClipEvent { time: 0.75, name: "land".to_owned() })];
    let (skeleton, clips) = arm(&marks);
    let mut player = Player::new();
    player.play("", Motion::clip("Stretch"), 0.0).unwrap();
    let mut heard = Vec::new();
    for _ in 0..20 {
        heard.extend(player.advance(&skeleton, &clips, 0.1).events);
    }
    assert_eq!(heard, ["step", "land", "step", "land"], "two loops of the clip");
    // One long step passes both.
    let mut long = Player::new();
    long.play("", once("Stretch"), 0.0).unwrap();
    assert_eq!(long.advance(&skeleton, &clips, 5.0).events, ["step", "land"], "a clip that does not loop marks them once");
    assert!(long.advance(&skeleton, &clips, 5.0).events.is_empty());
}

#[test]
fn root_motion_moves_the_object_and_keeps_the_joint_in_place() {
    let (skeleton, clips) = arm(&[]);
    let mut player = Player::new();
    player.root = Some(1);
    player.play("", Motion::clip("Stretch"), 0.0).unwrap();
    let first = player.advance(&skeleton, &clips, 0.5).root;
    assert!((first.x - 0.75).abs() < 1e-3 && first.y == 0.0, "half the clip carries it half way: {first}");
    assert!(arm_at(&player, &skeleton, &clips).x.abs() < 1e-3, "the joint is drawn where it stood");
    // Across the clip's start over, the runs add up rather than jump back.
    let across = player.advance(&skeleton, &clips, 1.0).root;
    assert!((across.x - 1.5).abs() < 1e-3, "a whole clip's length further: {across}");
    // Raise moves up only: nothing along the ground.
    player.play("", Motion::clip("Raise"), 0.0).unwrap();
    assert!(player.advance(&skeleton, &clips, 0.5).root.length() < 1e-4, "a move up is not root motion");
    assert!(arm_at(&player, &skeleton, &clips).y > 0.4, "and stays in the pose");
}

#[test]
fn a_motion_names_what_the_model_lacks() {
    let (skeleton, clips) = arm(&[]);
    let layer =
        Motion::Layer { base: Box::new(Motion::clip("Walk")), top: Box::new(Motion::clip("Wave")), joint: "Elbow".to_owned(), weight: Number::Value(1.0) };
    let problems = layer.problems(&skeleton, &clips);
    assert!(problems.iter().any(|p| p.contains("\"Walk\"") && p.contains("Stretch")), "a missing clip, with the ones there are: {problems:?}");
    assert!(problems.iter().any(|p| p.contains("\"Elbow\"")), "{problems:?}");
    assert!(Motion::clip("Wave").problems(&skeleton, &clips).is_empty());
}

mod states {
    use bayleaf_graph::{Graph, Link, PinRef};
    use serde_json::json;

    use crate::states::{CATALOG, compile};
    use crate::{Parameter, Player};

    struct Build(Graph);

    impl Build {
        fn node(&mut self, kind: &str, values: serde_json::Value) -> u32 {
            let id = self.0.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
            for (name, value) in values.as_object().unwrap() {
                self.0.set_value(&CATALOG, id, name, value.clone()).unwrap();
            }
            id
        }

        fn link(&mut self, from: u32, out: &str, to: u32, input: &str) {
            self.0.connect(&CATALOG, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
        }
    }

    /// Idle mixes Stretch and Raise by "aim"; a "wave" trigger (unless "still") goes to Wave, a layer
    /// of Wave on Hand over Stretch; after one run of Wave, or with aim past 5, back to Idle. It
    /// uses every node kind.
    fn every_node() -> Graph {
        let mut b = Build(Graph::empty(&CATALOG));
        b.node("entry", json!({"state": "Idle"}));
        let idle = b.node("state", json!({"name": "Idle"}));
        let (stretch, raise) = (b.node("clip", json!({"clip": "Stretch", "play": "Once"})), b.node("clip", json!({"clip": "Raise", "play": "Once"})));
        let mix = b.node("mix", json!({"atA": 0.0, "atB": 1.0}));
        let aim = b.node("number", json!({"name": "aim"}));
        b.link(stretch, "motion", mix, "a");
        b.link(raise, "motion", mix, "b");
        b.link(aim, "value", mix, "by");
        b.link(mix, "motion", idle, "motion");
        let wave_state = b.node("state", json!({"name": "Wave"}));
        let (base, wave) = (b.node("clip", json!({"clip": "Stretch"})), b.node("clip", json!({"clip": "Wave"})));
        let layer = b.node("layer", json!({"joint": "Hand"}));
        // The base on a plane of one motion: all of it, wherever (X, Y) is.
        let plane = b.node("mixPlane", json!({"points": [[0.5, 0.5]], "y": 2.0}));
        let aim_x = b.node("number", json!({"name": "aim"}));
        b.link(base, "motion", plane, "m1");
        b.link(aim_x, "value", plane, "x");
        b.link(plane, "motion", layer, "base");
        b.link(wave, "motion", layer, "top");
        b.link(layer, "motion", wave_state, "motion");
        let go = b.node("transition", json!({"from": "Idle", "to": "Wave", "fade": 0.0}));
        let (trigger, still) = (b.node("trigger", json!({"name": "wave"})), b.node("flag", json!({"name": "still"})));
        let (and, not) = (b.node("and", json!({})), b.node("not", json!({})));
        b.link(trigger, "value", and, "a");
        b.link(still, "value", not, "in");
        b.link(not, "result", and, "b");
        b.link(and, "result", go, "when");
        let back = b.node("transition", json!({"from": "Wave", "to": "Idle", "fade": 0.0}));
        let time = b.node("stateTime", json!({}));
        let (ran, aimed) = (b.node("compare", json!({"test": "At Least", "b": 1.0})), b.node("compare", json!({"test": "Greater", "b": 5.0})));
        b.link(time, "runs", ran, "a");
        let aim_again = b.node("number", json!({"name": "aim"}));
        b.link(aim_again, "value", aimed, "a");
        let or = b.node("or", json!({}));
        b.link(ran, "result", or, "a");
        b.link(aimed, "result", or, "b");
        b.link(or, "result", back, "when");
        b.0
    }

    #[test]
    fn animation_states_with_every_node_kind_compile_and_run() {
        let graph = every_node();
        for def in CATALOG.nodes.iter() {
            assert!(graph.nodes.iter().any(|n| n.kind == def.kind), "the test graph lacks {}", def.kind);
        }
        let machine = std::sync::Arc::new(compile(&graph).unwrap());
        assert_eq!(machine.states.len(), 2);
        assert_eq!(machine.parameters.len(), 3, "aim, wave and still: {:?}", machine.parameters);
        let (skeleton, clips) = super::arm(&[]);
        let mut player = Player::new();
        player.run_states(machine);
        player.advance(&skeleton, &clips, 0.1);
        assert_eq!(player.state(), Some("Idle"));
        player.set_parameter("wave", Parameter::Trigger(true)).unwrap();
        player.advance(&skeleton, &clips, 0.1);
        assert_eq!(player.state(), Some("Wave"), "the trigger lets the transition through");
        assert_eq!(player.parameters.get("wave"), Some(&Parameter::Trigger(false)), "and is used up");
        player.advance(&skeleton, &clips, 1.2);
        player.advance(&skeleton, &clips, 0.01);
        assert_eq!(player.state(), Some("Idle"), "after one run of Wave, back");
        player.set_parameter("still", Parameter::Flag(true)).unwrap();
        player.set_parameter("wave", Parameter::Trigger(true)).unwrap();
        player.advance(&skeleton, &clips, 0.1);
        assert_eq!(player.state(), Some("Idle"), "Not still stops it");
        assert_eq!(player.parameters.get("wave"), Some(&Parameter::Trigger(true)), "a trigger no transition used stays set");
        player.go_to("Wave", 0.0).unwrap();
        assert_eq!(player.state(), Some("Wave"));
        assert!(player.go_to("Run", 0.0).unwrap_err().contains("Idle, Wave"));
    }

    #[test]
    fn broken_animation_states_name_their_problems_on_their_nodes() {
        let mut b = Build(Graph::empty(&CATALOG));
        let first = b.node("state", json!({"name": "Idle"}));
        let twin = b.node("state", json!({"name": "Idle"}));
        let nowhere = b.node("transition", json!({"from": "Idle", "to": "Run"}));
        let mix = b.node("mix", json!({}));
        b.link(mix, "motion", first, "motion");
        let speed = b.node("number", json!({"name": "speed"}));
        let flag = b.node("flag", json!({"name": "speed"}));
        let problems = compile(&b.0).unwrap_err();
        let on = |node: u32| problems.iter().filter(|p| p.node == Some(node)).map(|p| p.message.clone()).collect::<Vec<_>>();
        assert!(!on(twin).is_empty() && !on(nowhere).is_empty() && !on(mix).is_empty(), "{problems:?}");
        assert!(on(speed).len() + on(flag).len() >= 1, "one name, two kinds: {problems:?}");
        // A motion goes only into a motion input.
        let compare = b.node("compare", json!({}));
        assert!(b.0.connect(&CATALOG, Link { from: PinRef::new(mix, "motion"), to: PinRef::new(compare, "a") }).is_err());
        assert!(b.0.connect(&CATALOG, Link { from: PinRef::new(speed, "value"), to: PinRef::new(twin, "motion") }).is_err());
    }
}

#[test]
fn frame_clips_play_by_name_showing_a_mixs_heaviest_part_and_marking_their_events() {
    let skeleton = Skeleton::empty();
    let mut clips = Clips::default();
    let step = vec![ClipEvent { time: 0.5, name: "step".to_owned() }];
    clips.insert("Walk", Arc::new(crate::FrameClip { frames: vec![10, 11, 12, 13], rate: 4.0, events: step }));
    clips.insert("Run", Arc::new(crate::FrameClip { frames: vec![20, 21], rate: 8.0, events: Vec::new() }));
    let shown = |player: &Player| {
        let (motion, time) = player.layers()[0].current()?;
        let rig = crate::Rig { skeleton: &skeleton, clips: &clips, parameters: &player.parameters };
        let (name, at) = motion.showing(&rig, time)?;
        let frame = match name {
            "Walk" => crate::FrameClip { frames: vec![10, 11, 12, 13], rate: 4.0, events: Vec::new() }.frame_at(at),
            _ => crate::FrameClip { frames: vec![20, 21], rate: 8.0, events: Vec::new() }.frame_at(at),
        };
        Some((name.to_owned(), frame))
    };

    let mut player = Player::new();
    player.play("", Motion::clip("Walk"), 0.0).unwrap();
    let passed = player.advance(&skeleton, &clips, 0.6);
    assert_eq!(passed.events, vec!["step".to_owned()], "a frame's event arrives as it shows");
    assert_eq!(shown(&player), Some(("Walk".to_owned(), Some(12))), "the third frame shows after two quarter seconds");
    player.advance(&skeleton, &clips, 0.5);
    assert_eq!(shown(&player), Some(("Walk".to_owned(), Some(10))), "a looping clip starts over");

    let mix = Motion::Mix { items: vec![(Motion::clip("Walk"), 0.0), (Motion::clip("Run"), 1.0)], by: Number::Parameter("speed".to_owned()) };
    player.play("", mix, 0.0).unwrap();
    player.set_parameter("speed", Parameter::Number(0.2)).unwrap();
    assert_eq!(shown(&player).map(|s| s.0), Some("Walk".to_owned()), "a mix shows its heaviest part");
    player.set_parameter("speed", Parameter::Number(0.8)).unwrap();
    assert_eq!(shown(&player).map(|s| s.0), Some("Run".to_owned()));
    assert!(Motion::clip("Jump").problems(&skeleton, &clips).iter().any(|p| p.contains("Jump")), "a clip it lacks is named");
}

/// The generated figure (`bayleaf_assets::fixtures::skinned_figure`) with legs of `leg` and its one
/// clip named `clip`.
fn figure(leg: f32, clip: &str) -> Arc<Skeleton> {
    let dir = std::env::temp_dir().join(format!("bayleaf-animation-figure-{}-{}", std::process::id(), rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let model = bayleaf_assets::load_model(&bayleaf_assets::fixtures::skinned_figure(&dir, "figure", leg, clip).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    model.skeleton.unwrap()
}

#[test]
fn plane_weights_give_a_point_all_its_weight_and_move_smoothly_between_points() {
    let points = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];
    let on = crate::plane_weights(&points, [1.0, 0.0]);
    assert!((on[1] - 1.0).abs() < 1e-5 && on.iter().sum::<f32>() > 0.999, "standing on a point: {on:?}");
    let between = crate::plane_weights(&points, [0.5, 0.0]);
    assert!(between[0] > 0.2 && between[1] > 0.2 && between[2] < between[1], "half way to the right: {between:?}");
    let further = crate::plane_weights(&points, [0.8, 0.0]);
    assert!(further[1] > between[1], "more of the right nearer it: {further:?}");
    let past = crate::plane_weights(&points, [5.0, 0.0]);
    assert!((past[1] - 1.0).abs() < 1e-5, "beyond the last point, that one alone: {past:?}");
    let corner = crate::plane_weights(&points, [0.5, 0.5]);
    assert!((corner[1] - corner[2]).abs() < 1e-4 && corner[1] > corner[3], "between right and forward, both alike: {corner:?}");
    for at in [[0.3, -0.7], [-2.0, 3.0], [0.01, 0.02]] {
        let w = crate::plane_weights(&points, at);
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4 && w.iter().all(|w| *w >= 0.0), "{at:?}: {w:?}");
    }
    let twins = crate::plane_weights(&[[1.0, 1.0], [1.0, 1.0]], [3.0, 3.0]);
    assert!((twins[0] - 0.5).abs() < 1e-5 && (twins[1] - 0.5).abs() < 1e-5, "points on one another share: {twins:?}");
}

#[test]
fn a_plane_mixes_its_motions_by_where_two_parameters_put_the_point() {
    let (skeleton, clips) = arm(&[]);
    let mut player = Player::new();
    let plane = Motion::Plane {
        items: vec![(Motion::Rest, [0.0, 0.0]), (once("Stretch"), [1.0, 0.0]), (once("Raise"), [0.0, 1.0])],
        x: Number::Parameter("side".to_owned()),
        y: Number::Parameter("ahead".to_owned()),
    };
    assert!(plane.problems(&skeleton, &clips).is_empty());
    player.play("", plane, 0.0).unwrap();
    player.advance(&skeleton, &clips, 1.0);
    let mut at = |side: f32, ahead: f32| {
        player.set_parameter("side", Parameter::Number(side)).unwrap();
        player.set_parameter("ahead", Parameter::Number(ahead)).unwrap();
        arm_at(&player, &skeleton, &clips)
    };
    let (still, right, up, both) = (at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(0.5, 0.5));
    assert!(still.length() < 1e-4, "at rest in the middle: {still}");
    assert!(right.x > 1.4 && right.y.abs() < 1e-4, "Stretch alone on its point: {right}");
    assert!(up.y > 0.99 && up.x.abs() < 1e-4, "Raise alone on its point: {up}");
    assert!(both.x > 0.1 && both.y > 0.05, "both between them: {both}");
}

#[test]
fn a_clip_of_another_model_with_the_same_joints_plays_by_their_names() {
    let short = figure(0.4, "Idle");
    let tall = figure(0.5, "Walk");
    let mut clips = Clips::of_model(&short, &[]);
    let added = clips.share(&short, &tall, &[("Walk".to_owned(), ClipEvent { time: 0.5, name: "step".to_owned() })]);
    assert_eq!(added, ["Walk"]);
    assert!(clips.share(&short, &figure(0.5, "Idle"), &[]).is_empty(), "a clip of a name it has keeps its own");
    let walk = clips.get("Walk").unwrap();
    assert_eq!(walk.events().len(), 1);
    let mut pose = short.rest_pose();
    walk.sample(&short, 1.0, &mut pose);
    let leg = short.node_named("UpperLeg.L").unwrap();
    let turned = pose.locals[leg].rotation.angle_between(bayleaf_core::math::Quat::IDENTITY).to_degrees();
    assert!((turned - 30.0).abs() < 0.5, "the leg turns as the tall one's does: {turned}");
    let hips = short.node_named("Hips").unwrap();
    let lift = pose.locals[hips].translation.y - short.nodes[hips].translation.y;
    assert!(lift > 0.05 && lift < 0.1, "the hips lift less on shorter legs: {lift}");
    assert!((pose.locals[short.node_named("LowerLeg.L").unwrap()].translation.y + 0.4).abs() < 1e-5, "its own bones keep their length");
    assert!(crate::missing_joints(&short, &tall).is_empty());
    let (arm_skeleton, _) = arm(&[]);
    let missing = crate::missing_joints(&short, &arm_skeleton);
    assert_eq!(missing, ["Arm", "Hand"], "the arm's moved joints the figure lacks");
}

#[test]
fn a_limb_of_two_joints_reaches_its_place_bending_toward_the_pole() {
    use bayleaf_core::math::Vec3;
    let skeleton = figure(0.5, "Walk");
    let foot = skeleton.node_named("Foot.L").unwrap();
    let knee = skeleton.node_named("LowerLeg.L").unwrap();
    let place = |pose: &bayleaf_assets::skeleton::Pose, n: usize| skeleton.world(pose)[n].w_axis.truncate();
    let rest = skeleton.rest_pose();
    let target = place(&rest, foot) + Vec3::new(0.0, 0.3, 0.1);
    let mut pose = rest.clone();
    assert!(crate::ik::reach(&skeleton, &mut pose, foot, target, Vec3::Z, 1.0));
    assert!((place(&pose, foot) - target).length() < 1e-3, "the foot is there: {} for {target}", place(&pose, foot));
    assert!(place(&pose, knee).z > place(&rest, knee).z + 0.05, "the knee bends forward, toward the pole");
    let mut back = rest.clone();
    crate::ik::reach(&skeleton, &mut back, foot, target, -Vec3::Z, 1.0);
    assert!(place(&back, knee).z < place(&rest, knee).z, "and backward toward a pole behind");
    let mut half = rest.clone();
    crate::ik::reach(&skeleton, &mut half, foot, target, Vec3::Z, 0.5);
    let (from, to, now) = (place(&rest, foot), target, place(&half, foot));
    assert!((now - from).length() > 0.05 && (now - to).length() > 0.05, "half the weight, part way: {now}");
    let far = place(&rest, foot) - Vec3::new(0.0, 5.0, 0.0);
    let mut stretched = rest.clone();
    crate::ik::reach(&skeleton, &mut stretched, foot, far, Vec3::Z, 1.0);
    let hip = place(&rest, skeleton.node_named("UpperLeg.L").unwrap());
    assert!(((place(&stretched, foot) - hip).length() - 1.0).abs() < 1e-3, "out of reach, as far as the bones go");
    let root = skeleton.node_named("Hips").unwrap();
    assert!(!crate::ik::reach(&skeleton, &mut stretched, root, far, Vec3::Z, 1.0), "the hips have no two joints above them");
}

#[test]
fn joints_placed_in_the_model_pose_the_skeleton_and_the_others_follow() {
    use bayleaf_core::math::{Mat4, Quat, Vec3};
    let skeleton = figure(0.5, "Walk");
    let hips = skeleton.node_named("Hips").unwrap();
    let foot = skeleton.node_named("Foot.L").unwrap();
    let mut pose = skeleton.rest_pose();
    let lying = Mat4::from_rotation_translation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2), Vec3::new(2.0, 0.2, 0.0));
    crate::ik::pose_by_places(&skeleton, &mut pose, &[(hips, lying)]);
    let world = skeleton.world(&pose);
    assert!((world[hips].w_axis.truncate() - Vec3::new(2.0, 0.2, 0.0)).length() < 1e-4, "the hips where they were put");
    let to_foot = world[foot].w_axis.truncate() - world[hips].w_axis.truncate();
    assert!(to_foot.x > 0.9 && to_foot.y.abs() < 0.3, "the legs lie along X with them: {to_foot}");
}
