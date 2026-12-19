use serde_json::json;

use super::*;

const NUM: PinDef = PinDef::new("value", "Value", PinType::Float);
const CATALOG: Catalog = Catalog {
    domain: "test",
    label: "Test",
    extension: "btest",
    added: std::borrow::Cow::Borrowed(&[]),
    nodes: std::borrow::Cow::Borrowed(&[
        NodeDef {
            kind: "number",
            label: "Number",
            category: "Values",
            description: "",
            inputs: &[],
            outputs: &[NUM],
            settings: &[SettingDef { name: "value", label: "Value", kind: SettingKind::Float(0.0), ..SettingDef::BASE }],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "add",
            label: "Add",
            category: "Math",
            description: "",
            inputs: &[PinDef::new("a", "A", PinType::Any), PinDef::new("b", "B", PinType::Any)],
            outputs: &[PinDef::new("result", "Result", PinType::Any)],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "vector",
            label: "Vector",
            category: "Values",
            description: "",
            inputs: &[],
            outputs: &[PinDef::new("vector", "Vector", PinType::Vec3)],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "out",
            label: "Output",
            category: "Output",
            description: "",
            inputs: &[PinDef::new("flow", "Run", PinType::Flow), PinDef::new("amount", "Amount", PinType::Float), PinDef::new("on", "On", PinType::Bool)],
            outputs: &[PinDef::new("then", "Then", PinType::Flow)],
            settings: &[],
            unique: true,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "plane",
            label: "Plane",
            category: "Values",
            description: "",
            inputs: &[],
            outputs: &[],
            settings: &[SettingDef { name: "points", label: "Points", kind: SettingKind::Points(&[[0.0, 0.0], [1.0, 0.0]]), ..SettingDef::BASE }],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "ramp",
            label: "Ramp",
            category: "Values",
            description: "",
            inputs: &[],
            outputs: &[],
            settings: &[SettingDef { name: "stops", label: "Stops", kind: SettingKind::Stops(&[Stop::new(0.0, [0.0, 0.0, 0.0, 1.0])]), ..SettingDef::BASE }],
            unique: false,
            ..NodeDef::BASE
        },
    ]),
    converts: false,
    starter: &[("out", [300.0, 0.0])],
    variant: crate::no_variant,
    upgrade: crate::no_upgrade,
    fractional: &[],
};

fn link(from: u32, from_pin: &str, to: u32, to_pin: &str) -> Link {
    Link { from: PinRef::new(from, from_pin), to: PinRef::new(to, to_pin) }
}

#[test]
fn incompatible_pins_are_refused_with_both_types_named() {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    let v = g.add_node(&CATALOG, "vector", [0.0, 0.0]).unwrap();
    let error = g.connect(&CATALOG, link(v, "vector", out, "amount")).unwrap_err().to_string();
    assert!(error.contains("Vector") && error.contains("Number"), "{error}");
    assert!(g.connect(&CATALOG, link(v, "vector", out, "on")).is_err(), "vectors are not true/false");
    let n = g.add_node(&CATALOG, "number", [0.0, 0.0]).unwrap();
    assert!(g.connect(&CATALOG, link(n, "value", out, "amount")).is_ok());
}

#[test]
fn a_link_that_would_close_a_loop_is_refused() {
    let mut g = Graph::empty(&CATALOG);
    let a = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
    let b = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
    g.connect(&CATALOG, link(a, "result", b, "a")).unwrap();
    assert!(g.connect(&CATALOG, link(b, "result", a, "a")).unwrap_err().to_string().contains("loop"));
    assert!(g.connect(&CATALOG, link(a, "result", a, "b")).is_err(), "no self links");
}

#[test]
fn a_data_input_keeps_only_its_newest_link() {
    let mut g = Graph::empty(&CATALOG);
    let one = g.add_node(&CATALOG, "number", [0.0, 0.0]).unwrap();
    let two = g.add_node(&CATALOG, "number", [0.0, 0.0]).unwrap();
    let add = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
    g.connect(&CATALOG, link(one, "value", add, "a")).unwrap();
    g.connect(&CATALOG, link(two, "value", add, "a")).unwrap();
    assert_eq!(g.links.len(), 1);
    assert_eq!(g.link_into(add, "a").map(|l| l.from.node), Some(two));
    // One output may feed many inputs.
    g.connect(&CATALOG, link(two, "value", add, "b")).unwrap();
    assert_eq!(g.links_from(two, "value").count(), 2);
}

#[test]
fn removing_a_node_removes_its_links_and_unique_kinds_stay_unique() {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    assert!(g.add_node(&CATALOG, "out", [0.0, 0.0]).is_err());
    let n = g.add_node(&CATALOG, "number", [0.0, 0.0]).unwrap();
    g.connect(&CATALOG, link(n, "value", out, "amount")).unwrap();
    g.remove_node(n).unwrap();
    assert!(g.links.is_empty());
    assert!(g.remove_node(n).is_err());
}

#[test]
fn values_are_checked_against_the_pin_or_setting() {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    assert!(g.set_value(&CATALOG, out, "amount", json!(2.5)).is_ok());
    assert!(g.set_value(&CATALOG, out, "amount", json!("lots")).is_err());
    assert!(g.set_value(&CATALOG, out, "on", json!(true)).is_ok());
    assert!(g.set_value(&CATALOG, out, "flow", json!(1)).is_err(), "flow inputs hold no value");
    assert!(g.set_value(&CATALOG, out, "missing", json!(1)).is_err());
    g.set_value(&CATALOG, out, "amount", serde_json::Value::Null).unwrap();
    assert!(g.value(out, "amount").is_none(), "null restores the default");
}

#[test]
fn files_round_trip_and_broken_files_are_refused() {
    let mut g = Graph::new(&CATALOG);
    let n = g.add_node(&CATALOG, "number", [10.0, 20.0]).unwrap();
    g.set_value(&CATALOG, n, "value", json!(3.0)).unwrap();
    g.connect(&CATALOG, link(n, "value", g.nodes[0].id, "amount")).unwrap();
    let text = g.to_json();
    assert_eq!(Graph::from_json(&text, &CATALOG).unwrap(), g);

    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["links"][0]["to"]["pin"] = json!("on");
    assert!(Graph::from_json(&value.to_string(), &CATALOG).is_err(), "a number into a true/false input");
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["nodes"][1]["kind"] = json!("explode");
    assert!(Graph::from_json(&value.to_string(), &CATALOG).unwrap_err().to_string().contains("explode"));
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["domain"] = json!("material");
    assert!(Graph::from_json(&value.to_string(), &CATALOG).is_err());
    assert!(Graph::from_json("{", &CATALOG).is_err());
}

#[test]
fn comments_keep_their_limits_and_survive_a_file_round_trip() {
    let mut graph = Graph::empty(&CATALOG);
    let id = graph.add_comment("Movement", [10.0, 20.0], [1.0, 1.0]).unwrap();
    let small = graph.comment(id).unwrap().size;
    assert!(small[0] >= MIN_COMMENT_SIZE[0] && small[1] >= MIN_COMMENT_SIZE[1], "a tiny box grows to the smallest size");
    let long = "x".repeat(MAX_COMMENT_TEXT + 1);
    assert!(graph.edit_comment(id, Some(&long), None, None).is_err());
    assert!(graph.edit_comment(id, None, Some([f32::NAN, 0.0]), None).is_err());
    assert_eq!(graph.comment(id).unwrap().text, "Movement", "a refused edit changes nothing");
    graph.edit_comment(id, Some("Jumping"), Some([5.0, 5.0]), None).unwrap();

    let loaded = Graph::from_json(&graph.to_json(), &CATALOG).unwrap();
    assert_eq!(loaded.comments, graph.comments);
    let mut bad: serde_json::Value = serde_json::from_str(&graph.to_json()).unwrap();
    bad["comments"][0]["size"] = json!([1.0, 1.0]);
    assert!(Graph::from_json(&bad.to_string(), &CATALOG).is_err(), "a file with a box below the smallest size is refused");
    graph.remove_comment(id).unwrap();
    assert!(graph.remove_comment(id).is_err());
}

#[test]
fn points_of_a_plane_are_pairs_of_finite_numbers_up_to_the_limit_and_survive_a_round_trip() {
    let mut g = Graph::new(&CATALOG);
    let plane = g.add_node(&CATALOG, "plane", [0.0, 0.0]).unwrap();
    assert!(g.set_value(&CATALOG, plane, "points", json!([[0, 0], [1.5, -2]])).is_ok());
    for bad in [json!([[0, 0, 0]]), json!([[0, "x"]]), json!([[1e40, 0]]), json!("points"), json!(vec![[0.0, 0.0]; MAX_POINTS + 1])] {
        assert!(g.set_value(&CATALOG, plane, "points", bad.clone()).is_err(), "{bad} was taken");
    }
    let again = Graph::from_json(&g.to_json(), &CATALOG).unwrap();
    assert_eq!(again.value(plane, "points").and_then(as_points), Some(vec![[0.0, 0.0], [1.5, -2.0]]));
}

#[test]
fn colour_stops_lie_from_0_to_1_with_four_finite_numbers_up_to_the_limit_and_survive_a_round_trip() {
    let mut g = Graph::new(&CATALOG);
    let ramp = g.add_node(&CATALOG, "ramp", [0.0, 0.0]).unwrap();
    let stops = json!([{ "position": 0.75, "color": [1, 0.5, 0, 1] }, { "position": 0.25, "color": [0, 0, 1, 0.5] }]);
    assert!(g.set_value(&CATALOG, ramp, "stops", stops).is_ok());
    let one = |position: serde_json::Value, color: serde_json::Value| json!([{ "position": position, "color": color }]);
    for bad in [
        json!([]),
        one(json!(1.5), json!([0, 0, 0, 1])),
        one(json!(-0.1), json!([0, 0, 0, 1])),
        one(json!(0.5), json!([0, 0, 0])),
        one(json!(0.5), json!([0, 0, 1e40, 1])),
        one(json!("x"), json!([0, 0, 0, 1])),
        json!([{ "position": 0.5, "color": [0, 0, 0, 1], "extra": 1 }]),
        json!(vec![json!({ "position": 0.5, "color": [0, 0, 0, 1] }); MAX_STOPS + 1]),
    ] {
        assert!(g.set_value(&CATALOG, ramp, "stops", bad.clone()).is_err(), "{bad} was taken");
    }
    let again = Graph::from_json(&g.to_json(), &CATALOG).unwrap();
    assert_eq!(again.value(ramp, "stops").and_then(as_stops), Some(vec![Stop::new(0.75, [1.0, 0.5, 0.0, 1.0]), Stop::new(0.25, [0.0, 0.0, 1.0, 0.5])]));
}

#[test]
fn a_typed_component_goes_into_its_own_type_its_bases_and_any_component_but_not_down() {
    let spin = ComponentType::parse("script.Spin<script.Mover").unwrap();
    let mover = ComponentType::parse("script.Mover").unwrap();
    let character = ComponentType::of(&["Character"]);
    let (spin, mover, character) = (PinType::ComponentOf(spin), PinType::ComponentOf(mover), PinType::ComponentOf(character));
    assert!(spin.connects_to(spin) && spin.connects_to(mover), "into its own type and its base");
    assert!(spin.connects_to(PinType::Component) && character.connects_to(PinType::Component), "any component goes into Component");
    assert!(!mover.connects_to(spin), "a base into a derived type takes an As node");
    assert!(!PinType::Component.connects_to(mover), "a component of any type into a typed pin takes an As node");
    assert!(!character.connects_to(mover) && !spin.connects_to(character), "unrelated types stay apart");
    assert!(!spin.connects_to(PinType::Object) && spin.links_to(PinType::Object, true), "a component goes into an object pin only where links convert");
    assert!(!PinType::Object.links_to(spin, true), "an object is not a component");
}

#[test]
fn component_type_codes_round_trip_and_refuse_what_cannot_be_a_type() {
    let spin = ComponentType::script("Spin", &["Mover".to_owned()]).unwrap();
    assert_eq!(ComponentType::parse(&spin.code()), Some(spin));
    assert_eq!((spin.label(), spin.script_name(), spin.bases().len()), ("Spin", Some("Spin"), 1));
    assert_eq!(ComponentType::of(&["PointLight"]).label(), "Point Light");
    assert_eq!(ComponentType::of(&["Light2D"]).label(), "Light 2D");
    let deep = (0..=MAX_TYPE_DEPTH).map(|n| format!("script.S{n}")).collect::<Vec<_>>().join("<");
    for bad in ["", "Point Light", "script.", "script.A<script.a", "script.A:B", &deep] {
        assert!(ComponentType::parse(bad).is_none(), "{bad:?} was taken");
    }
    let pin = PinType::ComponentOf(spin);
    let json = serde_json::to_value(pin).unwrap();
    assert_eq!(serde_json::from_value::<PinType>(json).unwrap(), pin, "a typed pin survives a round trip");
}

#[test]
fn a_value_type_of_a_component_is_kept_as_its_code_and_plain_types_keep_their_words() {
    for ty in VariableType::ALL {
        let json = serde_json::to_value(ty).unwrap();
        assert_eq!(serde_json::from_value::<VariableType>(json).unwrap(), ty, "{ty:?} survives a round trip");
    }
    assert_eq!(serde_json::to_value(VariableType::TrueFalse).unwrap(), json!("trueFalse"), "files written before stay the same");
    let spin: VariableType = serde_json::from_value(json!("component/script.Spin<script.Mover")).unwrap();
    assert_eq!(serde_json::from_value::<VariableType>(serde_json::to_value(spin).unwrap()).unwrap(), spin);
    assert!(
        spin.pin(Shape::Single, VariableType::Text)
            .connects_to(VariableType::from_code("component/script.Mover").unwrap().pin(Shape::Single, VariableType::Text))
    );
    for bad in ["component/", "component/a b", "components", "component/script.A<script.A"] {
        assert!(serde_json::from_value::<VariableType>(json!(bad)).is_err(), "{bad} is not a type");
    }
}

/// A domain of its own for the registration tests, so other tests' catalogs never see its kinds.
static REGISTERING: Catalog = Catalog { domain: "registering", ..CATALOG };

/// What a node of `glow` at version 1 kept as `size` is its `radius` from version 2 on.
fn glow_upgrade(node: &mut Node, from: u32) {
    if from < 2
        && let Some(size) = node.values.remove("size")
    {
        node.values.insert("radius".to_owned(), size);
    }
}

static GLOW: [NodeDef; 1] = [NodeDef {
    kind: "glow",
    label: "Glow",
    category: "Effects",
    description: "",
    outputs: &[NUM],
    settings: &[SettingDef::new("radius", "Radius", SettingKind::Float(1.0)).ranged(0.0, 10.0, "units")],
    search: &["halo", "bloom"],
    version: 2,
    upgrade: Some(glow_upgrade),
    ..NodeDef::BASE
}];

#[test]
fn a_module_registers_kinds_that_the_domain_then_holds_and_keeps_its_own() {
    let set = KindSet { domain: "registering", owner: "effects", kinds: &GLOW, compile: None };
    register(&REGISTERING, set).unwrap();
    register(&REGISTERING, set).unwrap();
    let catalog = registered(&REGISTERING);
    assert!(catalog.get("glow").is_some() && catalog.get("number").is_some(), "its own kinds and the registered ones");
    assert_eq!(catalog.nodes.iter().filter(|d| d.kind == "glow").count(), 1, "registering the same set twice adds it once");
    assert_eq!(catalog.owner("glow"), Some("effects"));
    assert_eq!(catalog.owner("number"), None, "the domain's own kinds are no module's");
    assert!(catalog.get("glow").is_some_and(|d| d.matches("bloom")), "found by its search words");
    // A kind whose id is taken, or that is badly described, is refused, saying why.
    static TAKEN: [NodeDef; 1] = [NodeDef { kind: "number", label: "Mine", category: "Mine", ..NodeDef::BASE }];
    let error = register(&REGISTERING, KindSet { domain: "registering", owner: "other", kinds: &TAKEN, compile: None }).unwrap_err();
    assert!(error.contains("number"), "{error}");
    static BAD: [NodeDef; 1] = [NodeDef {
        kind: "bad",
        label: "Bad",
        category: "Bad",
        settings: &[SettingDef::new("size", "Size", SettingKind::Float(20.0)).ranged(0.0, 10.0, "")],
        ..NodeDef::BASE
    }];
    let error = register(&REGISTERING, KindSet { domain: "registering", owner: "other", kinds: &BAD, compile: None }).unwrap_err();
    assert!(error.contains("outside its range"), "{error}");
    assert!(register(&CATALOG, set).is_err(), "a set goes only into its own domain");
    assert!(check_kinds(registered(&REGISTERING)).is_empty(), "{:?}", check_kinds(registered(&REGISTERING)));
}

#[test]
fn a_node_saved_at_an_older_version_of_its_kind_is_upgraded_and_a_newer_one_refused() {
    register(&REGISTERING, KindSet { domain: "registering", owner: "effects", kinds: &GLOW, compile: None }).unwrap();
    let catalog = registered(&REGISTERING);
    let mut graph = Graph::empty(catalog);
    let id = graph.add_node(catalog, "glow", [0.0, 0.0]).unwrap();
    assert_eq!(graph.node(id).map(|n| n.version), Some(2), "a new node is of its kind's version");
    let saved = graph.to_json();
    assert!(saved.contains("\"version\": 2"), "{saved}");
    // As version 1 kept it: no version, and the radius as size.
    let old = saved.replace("\"version\": 2", "\"values\": { \"size\": 4.0 }");
    let read = Graph::from_json(&old, catalog).unwrap();
    let node = read.node(id).unwrap();
    assert_eq!((node.version, node.values.get("radius")), (2, Some(&json!(4.0))), "upgraded on reading");
    let newer = saved.replace("\"version\": 2", "\"version\": 3");
    assert!(Graph::from_json(&newer, catalog).unwrap_err().to_string().contains("version 3"), "a version this engine lacks is refused");
}

#[test]
fn every_kind_of_the_test_catalog_passes_the_checks_for_all_kinds() {
    assert_eq!(check_kinds(&CATALOG), Vec::<String>::new());
}

/// A domain of its own for the plugin tests, as [`REGISTERING`] is.
static PLUGGING: Catalog = Catalog { domain: "plugging", ..CATALOG };

#[test]
fn a_plugin_read_again_replaces_its_kinds_and_names_them_after_itself() {
    static FIRST: [NodeDef; 1] = [NodeDef { kind: "test.plugin.wave", label: "Wave", category: "Test", outputs: &[NUM], ..NodeDef::BASE }];
    static SECOND: [NodeDef; 2] = [
        NodeDef { kind: "test.plugin.wave", label: "Wave Again", category: "Test", outputs: &[NUM], ..NodeDef::BASE },
        NodeDef { kind: "test.plugin.ripple", label: "Ripple", category: "Test", outputs: &[NUM], ..NodeDef::BASE },
    ];
    let set = |kinds: &'static [NodeDef]| KindSet { domain: "plugging", owner: "test.plugin", kinds, compile: None };
    register(&PLUGGING, set(&FIRST)).unwrap();
    assert_eq!(registered(&PLUGGING).get("test.plugin.wave").map(|d| d.label), Some("Wave"));
    assert!(register(&PLUGGING, set(&SECOND)).is_err(), "registered again, its ids are taken");
    replace(&PLUGGING, set(&SECOND)).unwrap();
    let catalog = registered(&PLUGGING);
    assert_eq!(catalog.get("test.plugin.wave").map(|d| d.label), Some("Wave Again"), "read again, the catalog is built again");
    assert_eq!(catalog.nodes.iter().filter(|d| d.kind == "test.plugin.wave").count(), 1);
    assert_eq!(catalog.owner("test.plugin.ripple"), Some("test.plugin"));
    // A plugin's kinds start with its id; a module's have no dots.
    static STRAY: [NodeDef; 1] = [NodeDef { kind: "other.plugin.wave", label: "Wave", category: "Test", outputs: &[NUM], ..NodeDef::BASE }];
    assert!(replace(&PLUGGING, set(&STRAY)).is_err_and(|e| e.contains("its id")));
    assert!(register(&PLUGGING, KindSet { domain: "plugging", owner: "effects", kinds: &FIRST, compile: None }).is_err());
    assert!(check_kinds(registered(&PLUGGING)).is_empty(), "{:?}", check_kinds(registered(&PLUGGING)));
}
