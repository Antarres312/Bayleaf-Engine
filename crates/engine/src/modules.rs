//! Modules (`docs/modules.md`): parts of the engine a project turns on or off. Each module's
//! manifest says what it adds; when a project turns a module off, its components leave Add
//! Component, its visual script nodes leave the node menu, its commands refuse, and play mode leaves
//! it out. Data that uses it stays as written and is reported, so turning the module back on brings
//! it back as it was.
//!
//! The project file lists the modules it uses (`modules`); a project file without the list (written
//! before modules existed) and a scene outside any project use every module.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::project_cmds::{self, PROJECT_VERSION, ProjectFile};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session};

/// What a module is and what it adds.
#[derive(Clone, Copy, Debug)]
pub struct Module {
    /// Its id in project files and commands.
    pub id: &'static str,
    /// Its name in the editor (a translation key).
    pub name: &'static str,
    /// One line on what it adds (a translation key).
    pub description: &'static str,
    /// The part of a game it belongs to, which the Modules window groups it by.
    pub area: Area,
    /// The modules it needs on.
    pub needs: &'static [&'static str],
    /// The components it adds, by their key in scene files.
    pub components: &'static [&'static str],
    /// The visual script node kinds it adds that are still in the visual script catalog's own
    /// list. Kinds a module registers through the node framework are its own (see [`nodes_of`]).
    pub nodes: &'static [&'static str],
    /// The commands it adds, by id.
    pub commands: &'static [&'static str],
    /// Whether this build of the engine has it; a project may turn on one the build lacks, for a
    /// build that has it.
    pub built: bool,
}

/// The parts of a game modules belong to, in the order the Modules window shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// Drawing and physics in three dimensions.
    ThreeD,
    /// Sprites, tiles, their lights, animation and physics on a plane.
    TwoD,
    /// Ground, curves and worlds too large to load at once.
    World,
    /// What players control and how characters find their way.
    Gameplay,
    Sound,
}

impl Area {
    pub const ALL: [Area; 5] = [Area::ThreeD, Area::TwoD, Area::World, Area::Gameplay, Area::Sound];

    /// Its id in `project.modules`.
    pub fn id(self) -> &'static str {
        match self {
            Area::ThreeD => "3d",
            Area::TwoD => "2d",
            Area::World => "world",
            Area::Gameplay => "gameplay",
            Area::Sound => "sound",
        }
    }

    /// Its name in the editor (a translation key).
    pub fn name(self) -> &'static str {
        match self {
            Area::ThreeD => "3D",
            Area::TwoD => "2D",
            Area::World => "World",
            Area::Gameplay => "Gameplay",
            Area::Sound => "Sound",
        }
    }
}

/// Every module the engine knows.
pub const MODULES: &[Module] = &[
    Module {
        id: "render3d",
        name: "3D Drawing",
        description: "Meshes, lit materials, lights, shadows and the sky, and the particles and model animations that draw with them",
        area: Area::ThreeD,
        needs: &[],
        components: &[
            "mesh",
            "directionalLight",
            "pointLight",
            "spotLight",
            "environment",
            "bakedLightArea",
            "decal",
            "particleEmitter",
            "modelAnimation",
            "followJoint",
            "inverseKinematics",
        ],
        nodes: &[
            "playParticles",
            "stopParticles",
            "burstParticles",
            "playClip",
            "stopClip",
            "setAnimationNumber",
            "setAnimationFlag",
            "triggerAnimation",
            "animationState",
            "jointPosition",
            "setLimbWeight",
            "setLimbTarget",
        ],
        commands: &[
            "animation.clips.check",
            "animation.get",
            "animation.joint.get",
            "animation.limb.set",
            "animation.parameter.set",
            "animation.play",
            "animation.preview",
            "animation.preview.stop",
            "animation.state.set",
            "animation.stop",
            "animation.trigger",
            "light.bake",
        ],
        built: cfg!(feature = "render3d"),
    },
    Module {
        id: "render2d",
        name: "2D Drawing",
        description: "Sprites, drawn by layer and order, for 2D cameras in whole pixels",
        area: Area::TwoD,
        needs: &[],
        components: &["sprite"],
        nodes: &[],
        commands: &[],
        built: cfg!(feature = "render2d"),
    },
    Module {
        id: "lights2d",
        name: "2D Lights",
        description: "Point, spot and global lights for sprites in the world",
        area: Area::TwoD,
        needs: &["render2d"],
        components: &["light2d", "shadowCaster2d"],
        nodes: &[],
        commands: &[],
        // Sprites take the light in the 2D drawing path.
        built: cfg!(feature = "render2d"),
    },
    Module {
        id: "tilemap",
        name: "Tile Maps",
        description: "Tile sets cut from images, painted onto grids in the Scene view; their solid tiles collide in 2D Physics",
        area: Area::TwoD,
        needs: &["render2d"],
        components: &["tileMap"],
        nodes: &[],
        commands: &["tileset.create", "tileset.get", "tileset.solid.set", "tileset.oneWay.set", "tileset.normal.set", "tilemap.paint", "tilemap.cells"],
        // Tiles draw in the 2D drawing path.
        built: cfg!(feature = "render2d"),
    },
    Module {
        id: "animation2d",
        name: "Sprite Animation",
        description: "Clips of frames from sprite sheets, played on sprites alone or by animation states, with events scripts get",
        area: Area::TwoD,
        needs: &["render2d"],
        components: &["spriteAnimation"],
        nodes: &["playClip", "stopClip", "setAnimationNumber", "setAnimationFlag", "triggerAnimation", "animationState"],
        commands: &[
            "animation.get",
            "animation.parameter.set",
            "animation.play",
            "animation.preview",
            "animation.preview.stop",
            "animation.state.set",
            "animation.stop",
            "animation.trigger",
            "asset.sequence.import",
        ],
        // Frames draw in the 2D drawing path.
        built: cfg!(feature = "render2d"),
    },
    Module {
        id: "physics",
        name: "3D Physics",
        description: "Rigid bodies, colliders, characters and joints that move and collide in 3D in play mode",
        area: Area::ThreeD,
        needs: &[],
        components: &["rigidBody", "collider", "characterBody", "joint", "skeletonBodies", "boneBody"],
        nodes: &[
            "triggerEntered",
            "triggerLeft",
            "collisionStarted",
            "collisionEnded",
            "addImpulse",
            "setVelocity",
            "velocity",
            "raycast",
            "walk",
            "jump",
            "setLimp",
        ],
        commands: &["physics.raycast", "physics.castShape", "physics.overlap", "skeleton.bodies.make", "skeleton.bodies.limp"],
        built: cfg!(feature = "physics"),
    },
    Module {
        id: "physics2d",
        name: "2D Physics",
        description: "Rigid bodies, colliders (boxes, circles, capsules and polygons), characters and joints that move and collide on the XY plane in play mode",
        area: Area::TwoD,
        needs: &[],
        components: &["rigidBody2d", "collider2d", "characterBody2d", "joint2d"],
        // Contacts, pushes, velocities, rays, walking and jumping work the same in 2D; dropping
        // through one-way colliders is 2D's own.
        nodes: &[
            "triggerEntered",
            "triggerLeft",
            "collisionStarted",
            "collisionEnded",
            "addImpulse",
            "setVelocity",
            "velocity",
            "raycast",
            "walk",
            "jump",
            "dropThrough",
        ],
        commands: &["physics.raycast", "physics.castShape", "physics.overlap"],
        built: cfg!(feature = "physics2d"),
    },
    Module {
        id: "audio",
        name: "Sound",
        description: "Audio Sources and Sound Areas, sounds that scripts play in play mode, and the volumes of sound groups that the game's settings change",
        area: Area::Sound,
        needs: &[],
        components: &["audioSource", "soundArea"],
        nodes: &["playSound", "stopSound", "playSoundAt", "groupVolume", "setGroupVolume"],
        commands: &["audio.playing", "audio.play", "audio.stop", "audio.group.setVolume"],
        built: cfg!(feature = "audio"),
    },
    Module {
        id: "gameplay",
        name: "Gameplay",
        description: "Player Control, Game Rules and Player Start",
        area: Area::Gameplay,
        needs: &[],
        components: &["playerControl", "gameRules", "playerStart"],
        nodes: &[],
        commands: &[],
        built: cfg!(feature = "gameplay"),
    },
    Module {
        id: "navigation",
        name: "Navigation",
        description: "Walkable ground baked from colliders, paths found on it, and agents that follow them around each other, in 3D and 2D",
        area: Area::Gameplay,
        needs: &[],
        components: &["navigationArea", "navigationAgent", "navigationLink", "navigationObstacle"],
        nodes: &["findPath", "moveTo", "stopMoving", "arrived"],
        commands: &["navigation.bake", "navigation.path", "navigation.agent.moveTo", "navigation.agent.stop", "navigation.agent.get"],
        built: cfg!(feature = "navigation"),
    },
    Module {
        id: "streaming",
        name: "World Streaming",
        description: "Streamed Areas: parts of a large world that load and unload as the camera moves",
        area: Area::World,
        needs: &[],
        components: &["streamedArea"],
        nodes: &[],
        commands: &["stream.areas", "stream.wait", "stream.split"],
        built: cfg!(feature = "streaming"),
    },
    Module {
        id: "terrain",
        name: "Terrain",
        description: "Ground sculpted and painted with material layers in the Scene view, drawn in chunks and colliding in 3D Physics; and trees, grass and rocks scattered over it or anywhere",
        area: Area::World,
        needs: &["render3d"],
        components: &["terrain", "scatter"],
        nodes: &[],
        commands: crate::terrain_cmds::IDS,
        built: cfg!(feature = "terrain"),
    },
    Module {
        id: "splines",
        name: "Splines",
        description: "Curves of points with handles, edited in the Scene view: objects that follow them in play, copies of a model or prefab spread along them, and scripts that read places on them",
        area: Area::World,
        needs: &[],
        components: &["spline", "followSpline", "spreadAlongSpline", "bendAlongSpline"],
        // Point on Spline and Spline Length register through the node framework (`spline_nodes`).
        nodes: &[],
        commands: crate::spline_cmds::IDS,
        built: cfg!(feature = "splines"),
    },
];

/// The scene a new project starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartScene {
    /// A camera only.
    Empty,
    /// A camera, a sun, a ground and a turning cube, under a daylight sky.
    Lit,
    /// A 2D camera in whole pixels over a ground and a player, as sprites.
    Flat,
}

/// A starting point for a new project: the modules it turns on and the scene it starts with.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    /// Its id in `project.new`.
    pub id: &'static str,
    /// Its name in the editor (a translation key).
    pub name: &'static str,
    /// One line on what the project starts with (a translation key).
    pub description: &'static str,
    /// The modules it turns on; the project can change them later in Window > Modules.
    pub modules: &'static [&'static str],
    pub scene: StartScene,
    /// The small game `project.new` can add beside the first scene, if it offers one.
    pub sample: Option<Sample>,
}

/// A small game to try and take apart, in a new project's `sample/` folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    /// A ball rolled by the Move actions, collecting gems in a walled yard.
    Lit,
    /// A sprite that walks and jumps over platforms at night, collecting coins by lamp light.
    Flat,
}

/// The starting points `project.new` and the New Project window offer, the usual one first.
pub const STARTS: &[Start] = &[
    Start {
        id: "3d",
        name: "3D Game",
        description: "A lit 3D scene, with 3D Drawing, 3D Physics, Sound and Gameplay",
        modules: &["render3d", "physics", "audio", "gameplay"],
        scene: StartScene::Lit,
        sample: Some(Sample::Lit),
    },
    Start {
        id: "2d",
        name: "2D Game",
        description: "A flat scene of sprites seen by a 2D camera in whole pixels, with 2D Drawing, 2D Physics, Sound and Gameplay",
        modules: &["render2d", "lights2d", "tilemap", "animation2d", "physics2d", "audio", "gameplay"],
        scene: StartScene::Flat,
        sample: Some(Sample::Flat),
    },
    Start {
        id: "largeWorld",
        name: "Large World",
        description: "A lit 3D scene with 3D Drawing, 3D Physics, Sound, Gameplay and World Streaming, for worlds too large to load at once",
        modules: &["render3d", "physics", "audio", "gameplay", "streaming"],
        scene: StartScene::Lit,
        sample: Some(Sample::Lit),
    },
    Start { id: "empty", name: "Empty", description: "A scene with only a camera, and no modules", modules: &[], scene: StartScene::Empty, sample: None },
];

/// Where a player program says which modules it holds: this tag, the ids of the modules built into
/// it, each followed by a comma and padded with spaces, then [`MARK_END`]. Export reads it to pick
/// the smallest player that holds a project's modules, and to refuse one that lacks some.
const MARK_TAG: [u8; 16] = *b" bayleaf modules";
const MARK_END: [u8; 4] = *b"end ";
const MARK_IDS: usize = 192;
/// The length of a modules mark.
pub const MARK_LEN: usize = MARK_TAG.len() + MARK_IDS + MARK_END.len();

/// Every module id with its comma fits in a mark.
const _: () = assert!(ids_length() <= MARK_IDS, "the module ids outgrew the modules mark");

const fn ids_length() -> usize {
    let (mut total, mut i) = (0, 0);
    while i < MODULES.len() {
        total += MODULES[i].id.len() + 1;
        i += 1;
    }
    total
}

/// This build's modules mark. The player keeps it in its program (`std::hint::black_box`).
pub static BUILT_MARK: [u8; MARK_LEN] = built_mark();

const fn built_mark() -> [u8; MARK_LEN] {
    let mut mark = [b' '; MARK_LEN];
    let mut i = 0;
    while i < MARK_TAG.len() {
        mark[i] = MARK_TAG[i];
        i += 1;
    }
    let (mut at, mut m) = (MARK_TAG.len(), 0);
    while m < MODULES.len() {
        if MODULES[m].built {
            let id = MODULES[m].id.as_bytes();
            let mut j = 0;
            while j < id.len() {
                mark[at] = id[j];
                at += 1;
                j += 1;
            }
            mark[at] = b',';
            at += 1;
        }
        m += 1;
    }
    let mut e = 0;
    while e < MARK_END.len() {
        mark[MARK_TAG.len() + MARK_IDS + e] = MARK_END[e];
        e += 1;
    }
    mark
}

/// A modules mark listing `ids`, as a player built with them carries.
#[cfg(test)]
pub(crate) fn mark_of(ids: &[&str]) -> Vec<u8> {
    let mut mark = MARK_TAG.to_vec();
    let listed: String = ids.iter().map(|id| format!("{id},")).collect();
    mark.extend_from_slice(listed.as_bytes());
    mark.resize(MARK_TAG.len() + MARK_IDS, b' ');
    mark.extend_from_slice(&MARK_END);
    mark
}

/// The module ids a modules mark found at the start of `bytes` lists, if it is one.
pub fn read_mark(bytes: &[u8]) -> Option<Vec<String>> {
    let mark = bytes.get(..MARK_LEN)?;
    if mark[..MARK_TAG.len()] != MARK_TAG || mark[MARK_LEN - MARK_END.len()..] != MARK_END {
        return None;
    }
    let ids = std::str::from_utf8(&mark[MARK_TAG.len()..MARK_LEN - MARK_END.len()]).ok()?;
    Some(ids.split(',').map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned).collect())
}

/// The tag a modules mark starts with, for finding one in a program.
pub fn mark_tag() -> &'static [u8] {
    &MARK_TAG
}

/// The modules the open project uses, by id.
pub fn used(session: &Session) -> Vec<&'static str> {
    MODULES.iter().filter(|m| is_on(session, m.id)).map(|m| m.id).collect()
}

/// The modules the open project uses that this build of the engine lacks.
pub fn missing_from_build(session: &Session) -> Vec<&'static Module> {
    MODULES.iter().filter(|m| is_on(session, m.id) && !m.built).collect()
}

/// The names of the modules `ids`, for a message: "3D Drawing and 3D Physics".
pub fn names(ids: &[&str]) -> String {
    let names: Vec<&str> = ids.iter().map(|id| module(id).map_or(*id, |m| m.name)).collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// What a scene or prefab file's objects keep of modules the project has turned off, one line each,
/// as [`problems`] says it for the open scene.
pub fn problems_in(session: &Session, doc: &Value) -> Vec<crate::Message> {
    let registry = bayleaf_scene::registry::ComponentRegistry::builtin();
    let label_of = |name: &str| registry.kinds().iter().find(|k| k.name == name).map(|k| k.label);
    let mut counts: Vec<(&'static Module, usize, Vec<&'static str>)> = Vec::new();
    for object in doc["objects"].as_array().into_iter().flatten() {
        let mut seen: Vec<&'static str> = Vec::new();
        for name in object["components"].as_object().into_iter().flat_map(|c| c.keys()) {
            if let Some(module) = component_off(session, name)
                && !seen.contains(&module.id)
            {
                seen.push(module.id);
                let label = label_of(name).unwrap_or(module.name);
                match counts.iter_mut().find(|(m, _, _)| m.id == module.id) {
                    Some((_, count, labels)) => {
                        *count += 1;
                        if !labels.contains(&label) {
                            labels.push(label);
                        }
                    }
                    None => counts.push((module, 1, vec![label])),
                }
            }
        }
    }
    counts
        .into_iter()
        .map(|(module, count, labels)| {
            crate::msg!(count = count;
                "1 object uses {components} of the {module} module, which this project has turned off: the game will not have them (turn it on in Window > Modules).",
                "{n} objects use {components} of the {module} module, which this project has turned off: the game will not have them (turn it on in Window > Modules).",
                components = labels.join(", "),
                module = module.name
            )
        })
        .collect()
}

/// The starting point with `id`.
pub fn start(id: &str) -> Option<&'static Start> {
    STARTS.iter().find(|s| s.id == id)
}

/// The module with `id`.
pub fn module(id: &str) -> Option<&'static Module> {
    MODULES.iter().find(|m| m.id == id)
}

/// The module that adds the component `name` (its key in scene files).
pub fn of_component(name: &str) -> Option<&'static Module> {
    MODULES.iter().find(|m| m.components.contains(&name))
}

/// The module that adds the visual script node kind `kind` (the first, when several do).
pub fn of_node(kind: &str) -> Option<&'static Module> {
    MODULES.iter().find(|m| adds_node(m, kind))
}

/// The node kinds `module` adds, in every graph domain: those its manifest lists, then those it
/// registered through the node framework.
pub fn nodes_of(module: &Module) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = module.nodes.to_vec();
    for catalog in crate::graph_cmds::catalogs() {
        kinds.extend(catalog.added.iter().filter(|set| set.owner == module.id).flat_map(|set| set.kinds.iter().map(|k| k.kind)));
    }
    kinds
}

/// Whether `module` adds the visual script node kind `kind`, by its manifest or by registering it.
fn adds_node(module: &Module, kind: &str) -> bool {
    module.nodes.contains(&kind) || crate::graph_cmds::catalog_for_domain("script").and_then(|c| c.owner(kind)) == Some(module.id)
}

/// The module that adds the command `id` (the first, when several do).
pub fn of_command(id: &str) -> Option<&'static Module> {
    MODULES.iter().find(|m| m.commands.contains(&id))
}

/// The first module that adds something, when the project has every module that adds it turned off.
fn all_off(session: &Session, adds: impl Fn(&Module) -> bool) -> Option<&'static Module> {
    let mut adding = MODULES.iter().filter(|m| adds(m)).peekable();
    let first = *adding.peek()?;
    adding.all(|m| !is_on(session, m.id)).then_some(first)
}

/// Whether the open project uses the module `id`.
pub fn is_on(session: &Session, id: &str) -> bool {
    session.modules.as_ref().is_none_or(|on| on.iter().any(|m| m == id))
}

/// The module that adds `name` when the open project has it turned off.
pub fn component_off(session: &Session, name: &str) -> Option<&'static Module> {
    of_component(name).filter(|m| !is_on(session, m.id))
}

/// The module that adds the node kind `kind` when the open project has it turned off (every one
/// that adds it, when several do).
pub fn node_off(session: &Session, kind: &str) -> Option<&'static Module> {
    all_off(session, |m| adds_node(m, kind))
}

/// The module that adds the node kind `kind` of `catalog`'s domain when the open project has it
/// turned off: the module that registered it, or (for visual scripts) one its manifest lists.
pub fn node_off_in(session: &Session, catalog: &bayleaf_graph::Catalog, kind: &str) -> Option<&'static Module> {
    match catalog.owner(kind) {
        Some(owner) => module(owner).filter(|m| !is_on(session, m.id)),
        None if catalog.domain == bayleaf_script::visual::CATALOG.domain => node_off(session, kind),
        None => None,
    }
}

/// Why something `what` names cannot be used: its module is off.
pub fn off_message(what: &str, module: &Module) -> String {
    format!("{what} needs the {} module, which this project has turned off; turn it on in Window > Modules", module.name)
}

/// Refuses a command whose module the project has turned off.
pub(crate) fn command_allowed(session: &Session, id: &str) -> Result<(), crate::Message> {
    match all_off(session, |m| m.commands.contains(&id)) {
        Some(module) => {
            Err(crate::msg!("This command needs the {module} module, which this project has turned off; turn it on in Window > Modules", module = module.name))
        }
        None => Ok(()),
    }
}

/// The modules the project in `dir` lists; `None` for every module (no project, an unreadable
/// file, or a file without the list).
pub(crate) fn listed_in(dir: Option<&std::path::Path>) -> Option<Vec<String>> {
    ProjectFile::read(&project_cmds::project_file_in(dir?)?).ok()?.modules
}

/// Checks a list of modules for a project: each known, none twice, and each one's needs on.
pub(crate) fn check_list(on: &[String]) -> Result<(), String> {
    check(MODULES, on)
}

/// `on` with what its modules need added, among `known`, and the ids that were added (in `known`'s order).
/// Unknown ids are left for [`check`] to refuse.
fn with_needs(known: &[Module], on: &[String]) -> (Vec<String>, Vec<String>) {
    let mut all: Vec<String> = on.to_vec();
    let mut added = Vec::new();
    let mut i = 0;
    while i < all.len() {
        if let Some(module) = known.iter().find(|m| m.id == all[i]) {
            for need in module.needs {
                if !all.iter().any(|m| m == need) {
                    all.push((*need).to_owned());
                    added.push((*need).to_owned());
                }
            }
        }
        i += 1;
    }
    added.sort_by_key(|id| known.iter().position(|m| m.id == id));
    (all, added)
}

/// Checks a list of modules to turn on, among `known`: each known, none twice, and each one's needs on.
fn check(known: &[Module], on: &[String]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for id in on {
        let Some(module) = known.iter().find(|m| m.id == id) else {
            let ids: Vec<&str> = known.iter().map(|m| m.id).collect();
            return Err(format!("there is no module {id:?}; the modules are {}", ids.join(", ")));
        };
        if !seen.insert(id.as_str()) {
            return Err(format!("{id} is listed twice"));
        }
        if let Some(missing) = module.needs.iter().find(|need| !on.iter().any(|m| m == *need)) {
            return Err(format!("{} needs {missing}: turn both on, or turn {} off too", module.id, module.id));
        }
    }
    Ok(())
}

/// How many objects of the open scene use each module's components, by module id.
fn objects_using(session: &Session) -> Vec<(&'static str, usize, Vec<&'static str>)> {
    let scene = session.scene();
    let objects: Vec<_> = scene.world_matrices().into_iter().map(|(id, _)| id).collect();
    MODULES
        .iter()
        .map(|module| {
            let mut count = 0;
            let mut labels: Vec<&'static str> = Vec::new();
            for &id in &objects {
                let mut uses = false;
                for (name, label) in scene.component_kinds(id) {
                    if module.components.contains(&name) {
                        uses = true;
                        if !labels.contains(&label) {
                            labels.push(label);
                        }
                    }
                }
                count += usize::from(uses);
            }
            (module.id, count, labels)
        })
        .collect()
}

/// How many objects of the open scene use the components of the module `id`.
pub fn objects_using_module(session: &Session, id: &str) -> usize {
    let Some(module) = module(id) else { return 0 };
    let scene = session.scene();
    scene.world_matrices().into_iter().filter(|(object, _)| scene.component_kinds(*object).iter().any(|(name, _)| module.components.contains(name))).count()
}

/// What the open scene keeps of modules the project has turned off, one line each; empty when nothing.
pub fn problems(session: &Session) -> Vec<crate::Message> {
    objects_using(session)
        .into_iter()
        .filter(|(id, count, _)| *count > 0 && !is_on(session, id))
        .filter_map(|(id, count, labels)| {
            let module = module(id)?;
            Some(crate::msg!(count = count;
                "1 object uses {components} of the {module} module, which this project has turned off: kept as written, they do nothing until it is on again (Window > Modules).",
                "{n} objects use {components} of the {module} module, which this project has turned off: kept as written, they do nothing until it is on again (Window > Modules).",
                components = labels.join(", "),
                module = module.name
            ))
        })
        .collect()
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "project.modules",
            label: "Project Modules",
            menu: "",
            shortcut: "",
            params: "none; returns {project, modules: [{id, name, description, area, needs, neededBy, on, built, components, nodes, commands, objects}], problems, starts}: every module, whether the open project uses it (on; every module outside a project or in a project file without a module list), whether this build has it, what it adds (component keys, visual script node kinds, command ids) and how many objects of the open scene use its components; problems says what the scene keeps of modules that are off; area is the part of a game it belongs to (3d, 2d, world, gameplay or sound); starts are the starting points project.new takes ({id, name, description, modules, sample: whether it offers a sample})",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: list,
        },
        CommandSpec {
            id: "project.modules.set",
            label: "Change Project Modules",
            menu: "",
            shortcut: "",
            params: "{modules: [id]}: the modules the project uses, written to the project file. A module comes with the modules it needs, listed as added. Refuses unknown ids. Data that uses a module turned off is kept as written and reported by project.modules",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| {
                if s.is_playing() {
                    Err(crate::msg!("stop play mode first"))
                } else if s.project_dir().is_none() {
                    Err(crate::msg!("open a project first; scenes outside a project use every module"))
                } else {
                    Ok(())
                }
            },
            run: set,
        },
    ]
}

fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = crate::parse(params)?;
    let using = objects_using(session);
    let modules: Vec<Value> = MODULES
        .iter()
        .map(|m| {
            let needed_by: Vec<&str> = MODULES.iter().filter(|other| other.needs.contains(&m.id)).map(|other| other.id).collect();
            let objects = using.iter().find(|(id, ..)| *id == m.id).map_or(0, |(_, count, _)| *count);
            json!({
                "id": m.id,
                "name": m.name,
                "description": m.description,
                "area": m.area.id(),
                "needs": m.needs,
                "neededBy": needed_by,
                "on": is_on(session, m.id),
                "built": m.built,
                "components": m.components,
                "nodes": nodes_of(m),
                "commands": m.commands,
                "objects": objects,
            })
        })
        .collect();
    let starts: Vec<Value> = STARTS
        .iter()
        .map(|s| json!({ "id": s.id, "name": s.name, "description": s.description, "modules": s.modules, "sample": s.sample.is_some() }))
        .collect();
    Ok(
        json!({ "project": session.project_dir().is_some(), "modules": modules, "problems": problems(session).iter().map(ToString::to_string).collect::<Vec<_>>(), "starts": starts }),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    modules: Vec<String>,
}

fn set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = crate::parse(params)?;
    // A module comes with what it needs, so one can be turned on at any time.
    let (modules, added) = with_needs(MODULES, &p.modules);
    check_list(&modules).map_err(CommandError::BadParams)?;
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let file = project_cmds::project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    let path = session.allowed(&file, Access::Write)?;
    let mut project = ProjectFile::read(&path)?;
    // In the manifest's order, so the file does not change with the order they were given in.
    let on: Vec<String> = MODULES.iter().filter(|m| modules.iter().any(|id| id == m.id)).map(|m| m.id.to_owned()).collect();
    project.modules = Some(on.clone());
    project.version = PROJECT_VERSION;
    project.write(&path)?;
    session.modules = Some(on.clone());
    // A plugin needs modules on: whether each runs may have changed.
    crate::plugins::load(session);
    Ok(json!({ "modules": on, "added": added, "problems": problems(session).iter().map(ToString::to_string).collect::<Vec<_>>() }))
}

#[cfg(test)]
mod tests {
    use super::{Module, check, with_needs};

    #[test]
    fn a_module_is_refused_without_the_modules_it_needs() {
        let base =
            Module { id: "base", name: "", description: "", area: super::Area::World, needs: &[], components: &[], nodes: &[], commands: &[], built: true };
        let known = [base, Module { id: "top", needs: &["base"], ..base }];
        let ids = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(check(&known, &ids(&["top", "base"])).is_ok());
        assert!(check(&known, &ids(&["base"])).is_ok(), "a module others need may be on alone");
        assert!(check(&known, &ids(&["top"])).is_err_and(|e| e.contains("base")), "the refusal names what is missing");
        assert!(check(&known, &ids(&["base", "base"])).is_err());
        assert!(check(&known, &ids(&["other"])).is_err());
    }

    #[test]
    fn a_module_turned_on_brings_what_it_needs_and_what_that_needs() {
        let base =
            Module { id: "base", name: "", description: "", area: super::Area::World, needs: &[], components: &[], nodes: &[], commands: &[], built: true };
        let known = [base, Module { id: "middle", needs: &["base"], ..base }, Module { id: "top", needs: &["middle"], ..base }];
        let (on, added) = with_needs(&known, &["top".to_owned()]);
        assert!(check(&known, &on).is_ok(), "{on:?}");
        assert_eq!(added, ["base", "middle"]);
        assert!(with_needs(&known, &["base".to_owned()]).1.is_empty(), "nothing is added to a module that needs nothing");
    }
}
