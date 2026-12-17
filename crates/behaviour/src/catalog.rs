//! The node kinds of behaviour trees (domain `behaviour`, files `.bbehaviour`).
//!
//! A tree's nodes link by their Behaviour pins: a node's Children (or, for the Root and the
//! decorators, its one Child) output links into the Parent input of each node below it. A node's
//! children run in the order they sit on the canvas, top to bottom (left to right where two are
//! level). Data nodes (values, comparisons and the senses) feed the tasks' and conditions' inputs.

use bayleaf_graph::{Catalog, Node, NodeDef, PinDef, PinDefault, PinType, SettingDef, SettingKind, Shape, VariableType};

const fn pin(name: &'static str, label: &'static str, ty: PinType) -> PinDef {
    PinDef::new(name, label, ty)
}

const fn number(name: &'static str, label: &'static str, value: f32) -> PinDef {
    PinDef::with(name, label, PinType::Float, PinDefault::Float(value))
}

const fn setting(name: &'static str, label: &'static str, kind: SettingKind) -> SettingDef {
    SettingDef::new(name, label, kind)
}

const PARENT: PinDef = pin("parent", "Parent", PinType::Behaviour);
const PARENT_IN: &[PinDef] = &[PARENT];
const CHILDREN: &[PinDef] = &[pin("children", "Children", PinType::Behaviour)];
const CHILD: &[PinDef] = &[pin("child", "Child", PinType::Behaviour)];
const RESULT: &[PinDef] = &[pin("result", "Result", PinType::Bool)];
const BOOLS: &[PinDef] = &[PinDef::with("a", "A", PinType::Bool, PinDefault::Bool(false)), PinDef::with("b", "B", PinType::Bool, PinDefault::Bool(false))];
/// How Sight and Find Object pick objects.
pub const FIND: &[&str] = &["Tag", "Name", "Component"];
/// What a Condition stops when its When changes.
pub const STOPS: &[&str] = &["Nothing", "This Branch", "Lower Branches", "Both"];
/// The tests of Compare.
pub const TESTS: &[&str] = &["Greater", "Less", "At Least", "At Most", "Equal", "Not Equal"];
/// The tests of Compare Text.
pub const TEXT_TESTS: &[&str] = &["Same", "Not Same", "Contains", "Starts With", "Ends With"];
/// Whether Compare Text tells upper and lower case apart.
pub const CASES: &[&str] = &["Matters", "Ignored"];
const NAME_ITEM: &[SettingDef] = &[setting("name", "Name", SettingKind::Text("")), setting("item", "Type", SettingKind::Names)];
const SENSE_OUT: &[PinDef] = &[pin("found", "Found", PinType::Bool), pin("object", "Object", PinType::Object), pin("at", "At", PinType::Vec3)];

/// The node kinds that read or set a tree value by their `name` (and hold its type in `item`):
/// Tree Value and Set Value.
pub const VALUE_KINDS: [&str; 2] = ["value", "setValue"];

/// The node kinds that work on a list tree value by their `name` (and hold its type in `item`).
pub const LIST_KINDS: [&str; 7] = ["listAdd", "listRemove", "listRemoveValue", "listClear", "listItem", "listLength", "listContains"];

/// The node kinds that work on a map tree value by their `name` (and hold its type in `item`).
pub const MAP_KINDS: [&str; 6] = ["mapSet", "mapRemove", "mapClear", "mapValue", "mapCount", "mapKeys"];

/// The types a tree value (or each item of a list tree value) may have.
pub const VALUE_TYPES: [VariableType; 10] = [
    VariableType::Number,
    VariableType::WholeNumber,
    VariableType::TrueFalse,
    VariableType::Vector,
    VariableType::Object,
    VariableType::Text,
    VariableType::Prefab,
    VariableType::Sound,
    VariableType::Material,
    VariableType::Data,
];

/// What a tree value may be: one value, a list, or a map by text.
pub const VALUE_SHAPES: [Shape; 3] = [Shape::Single, Shape::List, Shape::Map];

/// A list node: it names a list tree value and holds what it holds.
const fn list_node(kind: &'static str, label: &'static str, description: &'static str, inputs: &'static [PinDef], outputs: &'static [PinDef]) -> NodeDef {
    NodeDef { kind, label, category: "Lists", description, inputs, outputs, settings: NAME_ITEM, unique: false, ..NodeDef::BASE }
}

/// A map node: it names a map tree value and holds what it holds.
const fn map_node(kind: &'static str, label: &'static str, description: &'static str, inputs: &'static [PinDef], outputs: &'static [PinDef]) -> NodeDef {
    NodeDef { kind, label, category: "Maps", description, inputs, outputs, settings: NAME_ITEM, unique: false, ..NodeDef::BASE }
}

const INDEX: PinDef = PinDef::with("index", "Index", PinType::Int, PinDefault::Int(0));
const KEY: PinDef = PinDef::with("key", "Key", PinType::Text, PinDefault::Text(""));

/// The node kinds of behaviour trees: [`CATALOG`] with those the engine's modules and a project's
/// plugins registered (`bayleaf_graph::register`), as editors, commands and the compiler use them.
pub fn registered() -> &'static Catalog {
    bayleaf_graph::registered(&CATALOG)
}

/// The node kinds of behaviour trees.
pub const CATALOG: Catalog = Catalog {
    domain: "behaviour",
    label: "Behaviour Tree",
    extension: "bbehaviour",
    converts: false,
    starter: &[("root", [40.0, 40.0]), ("selector", [260.0, 40.0])],
    variant,
    upgrade: bayleaf_graph::no_upgrade,
    fractional: &[],
    added: std::borrow::Cow::Borrowed(&[]),
    nodes: std::borrow::Cow::Borrowed(&[
        NodeDef {
            kind: "root",
            label: "Root",
            category: "Tree",
            description: "Where the tree starts. Its child runs again each time it finishes.",
            inputs: &[],
            outputs: CHILD,
            settings: &[],
            unique: true,
            ..NodeDef::BASE
        },
        // Flow.
        NodeDef {
            kind: "sequence",
            label: "Sequence",
            category: "Flow",
            description: "Runs its children in turn while each succeeds. Fails when one fails; succeeds when the last succeeds.",
            inputs: PARENT_IN,
            outputs: CHILDREN,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "selector",
            label: "Selector",
            category: "Flow",
            description: "Runs its children in turn until one succeeds, and succeeds then. Fails when every child fails.",
            inputs: PARENT_IN,
            outputs: CHILDREN,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "parallel",
            label: "Parallel",
            category: "Flow",
            description: "Runs every child at once. With Succeeds When at All, it succeeds when all succeed and fails when one fails; at One, it succeeds when one succeeds and fails when all fail. Children still running then stop.",
            inputs: PARENT_IN,
            outputs: CHILDREN,
            settings: &[setting("succeed", "Succeeds When", SettingKind::Choice(&["All", "One"]))],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "random",
            label: "Random Choice",
            category: "Flow",
            description: "Picks one child at random each time it starts, runs it, and gives its result.",
            inputs: PARENT_IN,
            outputs: CHILDREN,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "weighted",
            label: "Weighted Choice",
            category: "Flow",
            description: "Picks one child each time it starts, the more often the more weight it has, runs it, and gives its result. Weights are numbers in the children's order, separated by commas (\"3, 1, 1\"); a child without one weighs 1.",
            inputs: PARENT_IN,
            outputs: CHILDREN,
            settings: &[setting("weights", "Weights", SettingKind::Text(""))],
            unique: false,
            ..NodeDef::BASE
        },
        // Decorators.
        NodeDef {
            kind: "invert",
            label: "Invert",
            category: "Decorators",
            description: "Runs its child and gives the opposite result: success for failure, failure for success.",
            inputs: PARENT_IN,
            outputs: CHILD,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "repeat",
            label: "Repeat",
            category: "Decorators",
            description: "Runs its child again each time it succeeds, Times times in all, then succeeds; 0 repeats for ever. Fails when the child fails. The child runs at most once a tick.",
            inputs: PARENT_IN,
            outputs: CHILD,
            settings: &[setting("times", "Times", SettingKind::Float(0.0)).ranged(0.0, crate::tree::MAX_TIMES, "")],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "retry",
            label: "Retry",
            category: "Decorators",
            description: "Runs its child again each time it fails, up to Tries times in all, then fails. Succeeds when the child succeeds.",
            inputs: PARENT_IN,
            outputs: CHILD,
            settings: &[setting("tries", "Tries", SettingKind::Float(3.0)).ranged(0.0, crate::tree::MAX_TIMES, "")],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "cooldown",
            label: "Cooldown",
            category: "Decorators",
            description: "After its child finishes, fails for Seconds without running it; then lets it run again.",
            inputs: &[PARENT, number("seconds", "Seconds", 2.0)],
            outputs: CHILD,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "timeLimit",
            label: "Time Limit",
            category: "Decorators",
            description: "Stops its child and fails when the child has run for longer than Seconds.",
            inputs: &[PARENT, number("seconds", "Seconds", 5.0)],
            outputs: CHILD,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "runOnce",
            label: "Run Once",
            category: "Decorators",
            description: "Runs its child once in a play; after that it gives the result the child gave, without running it.",
            inputs: PARENT_IN,
            outputs: CHILD,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "condition",
            label: "Condition",
            category: "Decorators",
            description: "Runs its child only when When is true; otherwise it fails. Stops says what a change of When stops: This Branch stops the running child when When turns false; Lower Branches, under a Selector, stops a later child running when When turns true, and runs this one; Both does both.",
            inputs: &[PARENT, PinDef::with("when", "When", PinType::Bool, PinDefault::Bool(true))],
            outputs: CHILD,
            settings: &[setting("stops", "Stops", SettingKind::Choice(STOPS))],
            unique: false,
            ..NodeDef::BASE
        },
        // Tasks.
        NodeDef {
            kind: "wait",
            label: "Wait",
            category: "Tasks",
            description: "Succeeds after Seconds, plus up to Random Extra more seconds picked each time it starts.",
            inputs: &[PARENT, number("seconds", "Seconds", 1.0), number("random", "Random Extra", 0.0)],
            outputs: &[],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "moveTo",
            label: "Move To",
            category: "Tasks",
            description: "Moves the object towards Target (when linked, else Position) at Speed, and succeeds within Arrive Within of it; fails when the target is gone. It walks the object's Character when it has one, else moves the object. On baked navigation ground it follows a path around walls (an object's Navigation Agent takes it there); without, it goes straight.",
            inputs: &[
                PARENT,
                pin("target", "Target", PinType::Object),
                PinDef::with("position", "Position", PinType::Vec3, PinDefault::Vec3([0.0; 3])),
                number("speed", "Speed", 3.0),
                number("within", "Arrive Within", 0.5),
            ],
            outputs: &[],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "lookAt",
            label: "Look At",
            category: "Tasks",
            description: "Turns the object about its up axis to face Target (when linked, else Position), at Turn Speed degrees a second (0: at once), and succeeds when it faces it.",
            inputs: &[
                PARENT,
                pin("target", "Target", PinType::Object),
                PinDef::with("position", "Position", PinType::Vec3, PinDefault::Vec3([0.0; 3])),
                number("turnSpeed", "Turn Speed", 360.0),
            ],
            outputs: &[],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "playAnimation",
            label: "Play Animation",
            category: "Tasks",
            description: "Plays one of the object's clips by its name, or with Plays at State goes to a state of its animation states, fading over Fade seconds. Succeeds once it has started.",
            inputs: PARENT_IN,
            outputs: &[],
            settings: &[
                setting("plays", "Plays", SettingKind::Choice(&["Clip", "State"])),
                setting("name", "Name", SettingKind::Text("")),
                setting("fade", "Fade", SettingKind::Float(0.25)).ranged(0.0, 60.0, "s"),
                setting("repeat", "Clip Plays", SettingKind::Choice(&["Loop", "Once"])),
            ],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "playSound",
            label: "Play Sound",
            category: "Tasks",
            description: "Plays Sound File from the object at Volume, or with no file the object's Audio Source. A sound value linked into Sound Value plays in place of Sound File. Hearing nodes within Heard Within hear it (0: none do). Succeeds once it has started.",
            inputs: &[PARENT, number("volume", "Volume", 1.0), PinDef::with("soundValue", "Sound Value", PinType::Text, PinDefault::Implicit("Sound File"))],
            outputs: &[],
            settings: &[
                setting("sound", "Sound File", SettingKind::Text("")).file(bayleaf_graph::SOUND_EXTENSIONS),
                setting("heard", "Heard Within", SettingKind::Float(20.0)).ranged(0.0, crate::tree::MAX_RANGE, "units"),
            ],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "setValue",
            label: "Set Value",
            category: "Tasks",
            description: "Sets the tree value named in Name to Value, and succeeds.",
            inputs: &[PARENT, number("value", "Value", 0.0)],
            outputs: &[],
            settings: NAME_ITEM,
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "sendEvent",
            label: "Send Event",
            category: "Tasks",
            description: "Sends the event (a script message) named in Event, with Value, to the scripts of To (when linked, else this object), and succeeds. Hearing nodes within Heard Within hear it (0: none do).",
            inputs: &[PARENT, pin("to", "To", PinType::Object), number("value", "Value", 0.0)],
            outputs: &[],
            settings: &[
                setting("event", "Event", SettingKind::Text("")),
                setting("heard", "Heard Within", SettingKind::Float(0.0)).ranged(0.0, crate::tree::MAX_RANGE, "units"),
            ],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "spawn",
            label: "Spawn",
            category: "Tasks",
            description: "Places a copy of Prefab at Position (unlinked: this object's place), keeps the new object in the object value named in Keep In (when one is named), and succeeds. A prefab value linked into Prefab Value is placed in place of Prefab. Fails when the prefab cannot be placed.",
            inputs: &[
                PARENT,
                PinDef::with("position", "Position", PinType::Vec3, PinDefault::Implicit("this object's position")),
                PinDef::with("prefabValue", "Prefab Value", PinType::Text, PinDefault::Implicit("Prefab")),
            ],
            outputs: &[],
            settings: &[setting("prefab", "Prefab", SettingKind::Text("")).file(&["bprefab"]), setting("keep", "Keep In", SettingKind::Text(""))],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "runFunction",
            label: "Run Function",
            category: "Tasks",
            description: "Calls the function named in Function of the object's scripts: a visual script's function, which takes its inputs from the tree values of the same names and keeps its outputs in them, or a Rust script's answer to the message \"call:\" and the name. With Finishes at At Once it then succeeds; at When the Script Says it runs until a script finishes it (Finish Task), with success or failure.",
            inputs: PARENT_IN,
            outputs: &[],
            settings: &[
                setting("function", "Function", SettingKind::Text("")),
                setting("finish", "Finishes", SettingKind::Choice(&["At Once", "When the Script Says"])),
            ],
            unique: false,
            ..NodeDef::BASE
        },
        // Senses.
        NodeDef {
            kind: "sight",
            label: "Sight",
            category: "Senses",
            description: "Whether the object sees an object it looks for (by tag, name or component) within Range, inside a cone of Cone Angle degrees ahead of it, with nothing in between: a ray from Eye Height above the object to the other's middle meets no wall. Gives the nearest such object and where it is, and keeps them in the values named in Keep Seen In and Keep Place In.",
            inputs: &[],
            outputs: SENSE_OUT,
            settings: &[
                setting("find", "Looks For", SettingKind::Choice(FIND)),
                setting("what", "Named", SettingKind::Text("Player")),
                setting("range", "Range", SettingKind::Float(15.0)).ranged(0.0, crate::tree::MAX_RANGE, "units"),
                setting("angle", "Cone Angle", SettingKind::Float(120.0)).ranged(0.0, 360.0, "°"),
                setting("eye", "Eye Height", SettingKind::Float(1.6)).ranged(-1000.0, 1000.0, "units"),
                setting("keepObject", "Keep Seen In", SettingKind::Text("")),
                setting("keepPlace", "Keep Place In", SettingKind::Text("")),
            ],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "hearing",
            label: "Hearing",
            category: "Senses",
            description: "Whether the object heard a sound or event since its last tick, made within Range and within the distance it carries (its Heard Within). Listens For names the event to hear; empty hears every sound and event. Gives who made the latest and where, and keeps them in the values named in Keep Heard In and Keep Place In.",
            inputs: &[],
            outputs: SENSE_OUT,
            settings: &[
                setting("range", "Range", SettingKind::Float(20.0)).ranged(0.0, crate::tree::MAX_RANGE, "units"),
                setting("listen", "Listens For", SettingKind::Text("")),
                setting("keepObject", "Keep Heard In", SettingKind::Text("")),
                setting("keepPlace", "Keep Place In", SettingKind::Text("")),
            ],
            unique: false,
            ..NodeDef::BASE
        },
        // Values.
        NodeDef {
            kind: "value",
            label: "Tree Value",
            category: "Values",
            description: "A value the tree keeps, by its name: declared in the tree's Values with a type and what it starts at; scripts read and set it too.",
            inputs: &[],
            outputs: &[pin("value", "Value", PinType::Float)],
            settings: NAME_ITEM,
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "thisObject",
            label: "This Object",
            category: "Values",
            description: "The object running the tree, and where it is.",
            inputs: &[],
            outputs: &[pin("object", "Object", PinType::Object), pin("position", "Position", PinType::Vec3)],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "findObject",
            label: "Find Object",
            category: "Values",
            description: "The nearest object with the tag, name or component in Named. Found is false when there is none.",
            inputs: &[],
            outputs: &[pin("object", "Object", PinType::Object), pin("found", "Found", PinType::Bool)],
            settings: &[setting("find", "Looks For", SettingKind::Choice(FIND)), setting("what", "Named", SettingKind::Text("Player"))],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "positionOf",
            label: "Position Of",
            category: "Values",
            description: "Where an object is. Found is false when no object is linked in or it is gone.",
            inputs: &[pin("object", "Object", PinType::Object)],
            outputs: &[pin("position", "Position", PinType::Vec3), pin("found", "Found", PinType::Bool)],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "distance",
            label: "Distance",
            category: "Values",
            description: "How far apart two places are.",
            inputs: &[PinDef::with("a", "A", PinType::Vec3, PinDefault::Vec3([0.0; 3])), PinDef::with("b", "B", PinType::Vec3, PinDefault::Vec3([0.0; 3]))],
            outputs: &[pin("distance", "Distance", PinType::Float)],
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "compare",
            label: "Compare",
            category: "Values",
            description: "Whether A is greater than, less than, at least, at most, equal to or not equal to B.",
            inputs: &[number("a", "A", 0.0), number("b", "B", 0.0)],
            outputs: RESULT,
            settings: &[setting("test", "Test", SettingKind::Choice(TESTS))],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "compareText",
            label: "Compare Text",
            category: "Values",
            description: "Whether A is the same text as B, not the same, contains B, starts with B or ends with B. With Case at Ignored, upper and lower case letters count as the same.",
            inputs: &[PinDef::with("a", "A", PinType::Text, PinDefault::Text("")), PinDef::with("b", "B", PinType::Text, PinDefault::Text(""))],
            outputs: RESULT,
            settings: &[setting("test", "Test", SettingKind::Choice(TEXT_TESTS)), setting("case", "Case", SettingKind::Choice(CASES))],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "and",
            label: "And",
            category: "Values",
            description: "True when A and B are both true.",
            inputs: BOOLS,
            outputs: RESULT,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "or",
            label: "Or",
            category: "Values",
            description: "True when A or B (or both) is true.",
            inputs: BOOLS,
            outputs: RESULT,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "not",
            label: "Not",
            category: "Values",
            description: "True when In is false.",
            inputs: &[PinDef::with("in", "In", PinType::Bool, PinDefault::Bool(false))],
            outputs: RESULT,
            settings: &[],
            unique: false,
            ..NodeDef::BASE
        },
        // Lists.
        list_node(
            "listAdd",
            "Add to List",
            "Puts Value at the end of the list value named in Name, and succeeds. Fails when the list is full (1,024 items).",
            &[PARENT, number("value", "Value", 0.0)],
            &[],
        ),
        list_node(
            "listRemove",
            "Remove from List",
            "Takes the item at Index (from 0) out of the list value named in Name, the items after it moving back, and succeeds. Fails past the end.",
            &[PARENT, INDEX],
            &[],
        ),
        list_node(
            "listRemoveValue",
            "Remove Value from List",
            "Takes the first item equal to Value out of the list value named in Name, and succeeds. Fails when the list holds no such item.",
            &[PARENT, number("value", "Value", 0.0)],
            &[],
        ),
        list_node("listClear", "Clear List", "Takes every item out of the list value named in Name, and succeeds.", PARENT_IN, &[]),
        list_node(
            "listItem",
            "List Item",
            "The item at Index (from 0) of the list value named in Name. Past the end, Found is false and the value is empty.",
            &[INDEX],
            &[pin("value", "Value", PinType::Float), pin("found", "Found", PinType::Bool)],
        ),
        list_node("listLength", "List Length", "How many items the list value named in Name holds.", &[], &[pin("length", "Length", PinType::Int)]),
        list_node(
            "listContains",
            "List Contains",
            "Whether the list value named in Name holds Value, and the index of the first such item (-1 when it holds none).",
            &[number("value", "Value", 0.0)],
            &[pin("result", "Result", PinType::Bool), pin("index", "Index", PinType::Int)],
        ),
        // Maps.
        map_node(
            "mapSet",
            "Set Map Value",
            "Keeps Value under Key in the map value named in Name, in place of what it held there, and succeeds. Fails when the map is full (1,024 keys).",
            &[PARENT, KEY, number("value", "Value", 0.0)],
            &[],
        ),
        map_node(
            "mapRemove",
            "Remove from Map",
            "Takes Key and its value out of the map value named in Name, and succeeds. Fails when the map has no such key.",
            &[PARENT, KEY],
            &[],
        ),
        map_node("mapClear", "Clear Map", "Takes every key out of the map value named in Name, and succeeds.", PARENT_IN, &[]),
        map_node(
            "mapValue",
            "Map Value",
            "The value the map value named in Name holds under Key. Found says whether it holds one; when not, the value is empty.",
            &[KEY],
            &[pin("value", "Value", PinType::Float), pin("found", "Found", PinType::Bool)],
        ),
        map_node("mapCount", "Map Count", "How many keys the map value named in Name holds.", &[], &[pin("count", "Count", PinType::Int)]),
        map_node(
            "mapKeys",
            "Map Keys",
            "The keys of the map value named in Name, in order, as a list of text: for a list value, or to go through with list nodes.",
            &[],
            &[pin("keys", "Keys", PinType::List(VariableType::Text))],
        ),
    ]),
};

/// The type a Tree Value, Set Value or list node holds (its `item`; of each item, for a list); a
/// number when it says none.
pub fn item_type(node: &Node) -> VariableType {
    item_of(node).0
}

/// The type and shape a Tree Value, Set Value, list or map node holds (its `item`: `number`,
/// `list:text`, `map:text:number`); one number when it says none, or a map by other keys.
pub fn item_of(node: &Node) -> (VariableType, Shape) {
    node.values
        .get("item")
        .and_then(|v| v.as_array()?.first()?.as_str().and_then(VariableType::from_shaped_code))
        .filter(|(_, shape, key)| *shape != Shape::Map || *key == VariableType::Text)
        .map_or((VariableType::Number, Shape::Single), |(ty, shape, _)| (ty, shape))
}

/// The `item` value of a node holding one value of `ty`.
pub fn item_value(ty: VariableType) -> serde_json::Value {
    shaped_item_value(ty, Shape::Single)
}

/// The `item` value of a node holding a value of `ty` in `shape` (a list node's, the list's).
pub fn shaped_item_value(ty: VariableType, shape: Shape) -> serde_json::Value {
    serde_json::json!([ty.shaped_code(shape, VariableType::Text)])
}

/// A pin of one value of `ty` (as pins carry it: a file as text), with its type's default when
/// it is an input.
fn typed_pin(base: &PinDef, ty: VariableType, input: bool) -> PinDef {
    let (pin, default) = match ty.stored() {
        VariableType::WholeNumber => (PinType::Int, PinDefault::Int(0)),
        VariableType::TrueFalse => (PinType::Bool, PinDefault::Bool(false)),
        VariableType::Vector | VariableType::Color => (PinType::Vec3, PinDefault::Vec3([0.0; 3])),
        VariableType::Object => (PinType::Object, PinDefault::None),
        VariableType::Text => (PinType::Text, PinDefault::Text("")),
        _ => (PinType::Float, PinDefault::Float(0.0)),
    };
    PinDef { ty: pin, default: if input { default } else { PinDefault::None }, ..*base }
}

/// Variants made so far, by node kind, the type pins carry and the shape.
type Variants = Vec<(String, VariableType, Shape, &'static NodeDef)>;
static VARIANTS: std::sync::Mutex<Variants> = std::sync::Mutex::new(Vec::new());

/// A Tree Value, Set Value, list or map node's pins take the type it holds: a Value pin of that
/// type, or a list's or map's for a Tree Value or Set Value of a list or map; a Tree Value of one
/// object also says whether it holds one (Found). The catalog's own pins are a number's.
fn variant(node: &Node) -> Option<&'static NodeDef> {
    let is_value = VALUE_KINDS.contains(&node.kind.as_str());
    if !is_value && !LIST_KINDS.contains(&node.kind.as_str()) && !MAP_KINDS.contains(&node.kind.as_str()) {
        return None;
    }
    let (ty, shape) = item_of(node);
    let ty = ty.stored();
    // A list or map node's Value is one item.
    let shape = if is_value { shape } else { Shape::Single };
    if ty == VariableType::Number && shape == Shape::Single {
        return None;
    }
    let mut made = VARIANTS.lock().ok()?;
    if let Some((_, _, _, def)) = made.iter().find(|(kind, t, s, _)| *kind == node.kind && *t == ty && *s == shape) {
        return Some(def);
    }
    let base = CATALOG.get(&node.kind)?;
    let retyped = |pins: &[PinDef], input: bool| -> Vec<PinDef> {
        pins.iter()
            .map(|p| match p.name {
                "value" if shape == Shape::List => PinDef { ty: PinType::List(ty), default: PinDefault::None, ..*p },
                "value" if shape == Shape::Map => PinDef { ty: PinType::Map(VariableType::Text, ty), default: PinDefault::None, ..*p },
                "value" => typed_pin(p, ty, input),
                _ => *p,
            })
            .collect()
    };
    let mut outputs = retyped(base.outputs, false);
    if node.kind == "value" && ty == VariableType::Object && shape == Shape::Single {
        outputs.push(pin("found", "Found", PinType::Bool));
    }
    let def = NodeDef { inputs: Box::leak(retyped(base.inputs, true).into_boxed_slice()), outputs: Box::leak(outputs.into_boxed_slice()), ..*base };
    // At most one per kind, type and shape, so the leak is bounded.
    let def: &'static NodeDef = Box::leak(Box::new(def));
    made.push((node.kind.clone(), ty, shape, def));
    Some(def)
}
