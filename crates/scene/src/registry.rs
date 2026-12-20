//! Type-erased access to scene components by name, as JSON values.
//!
//! Besides the engine's own components, a scene keeps the components plugins add (`docs/plugins.md`),
//! by keys of three or more dotted parts: the plugin's id, then the component's name
//! (`example.spinner.spin`). A plugin built into the program registers its components' types
//! ([`register_native`]) and they are stored as such; any other plugin's component is kept as
//! written, as a JSON value ([`PluginComponents`]), whether or not the plugin is there, so a
//! scene never loses one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, RwLock};

use bayleaf_ecs::{Entity, World};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::spline::{BendAlongSpline, FollowSpline, Spline, SpreadAlongSpline};
use crate::terrain::{Scatter, Terrain};

use crate::components::{
    AudioSource, BakedLightArea, BehaviourTree, Camera, CharacterBody, CharacterBody2d, Collider, Collider2d, Decal, DirectionalLight, EffectsArea,
    Environment, FollowJoint, GameRules, InputMap, Interface, Joint, Joint2d, KeyframeAnimation, Layer, Light2d, Mesh, ModelAnimation, Name, NavigationAgent,
    NavigationArea, NavigationLink, NavigationObstacle, ParticleEmitter, PlayerControl, PlayerStart, PointLight, Prefab, RigidBody, RigidBody2d,
    SceneComponent, Scripts, SpotLight, Sprite, SpriteAnimation, StreamedArea, Tags, TileMap, Transform,
};

/// One component type known to the scene.
#[derive(Clone, Copy)]
pub struct ComponentKind {
    pub name: &'static str,
    pub label: &'static str,
    pub removable: bool,
    /// False for components the generic Add Component list leaves out.
    pub listed: bool,
    /// Where Add Component lists it: folders, then its name (`Light/Point Light`); empty for the top.
    pub menu: &'static str,
    has: fn(&World, Entity) -> bool,
    get: fn(&World, Entity) -> Option<Value>,
    set: fn(&mut World, Entity, Value) -> Result<(), String>,
    add_default: fn(&mut World, Entity) -> Result<(), String>,
    default: fn() -> Value,
    remove: fn(&mut World, Entity) -> bool,
    options: fn(&str) -> &'static [&'static str],
}

impl ComponentKind {
    pub fn of<T: SceneComponent>() -> Self {
        Self {
            name: T::NAME,
            label: T::LABEL,
            removable: T::REMOVABLE,
            listed: T::LISTED,
            menu: T::MENU,
            has: has::<T>,
            get: get::<T>,
            set: set::<T>,
            add_default: add_default::<T>,
            default: default_value::<T>,
            remove: remove::<T>,
            options: T::options,
        }
    }

    /// A component of a plugin built into the program (`docs/plugins.md`): a plain value type,
    /// stored in the ECS as itself, read and written as JSON by serde, under the key `name` (the
    /// plugin's id and the component's name, `example.spinner.spin`).
    pub fn of_value<T: Serialize + DeserializeOwned + Default + bayleaf_ecs::Component>(name: &'static str, label: &'static str, menu: &'static str) -> Self {
        Self {
            name,
            label,
            removable: true,
            listed: true,
            menu,
            has: has_value::<T>,
            get: get_value::<T>,
            set: set_value::<T>,
            add_default: add_default_value::<T>,
            default: default_of::<T>,
            remove: remove_value::<T>,
            options: |_| &[],
        }
    }

    /// The value `entity` holds of this component, if it has one.
    pub fn read(&self, world: &World, entity: Entity) -> Option<Value> {
        (self.get)(world, entity)
    }

    /// Writes `value` (checked as a value from a file is) as this component of `entity`, adding it
    /// when the entity has none; for a plugin built into the program, which changes components in
    /// place ([`crate::Scene::world_mut`]).
    pub fn write(&self, world: &mut World, entity: Entity, value: Value) -> Result<(), String> {
        (self.set)(world, entity, value)
    }

    /// Allowed values of a text field, empty when any text is allowed.
    pub fn options(&self, field: &str) -> &'static [&'static str] {
        (self.options)(field)
    }

    /// The value a new component of this type starts with.
    pub fn default_value(&self) -> Value {
        (self.default)()
    }

    pub(crate) fn has(&self, world: &World, entity: Entity) -> bool {
        (self.has)(world, entity)
    }

    pub(crate) fn get(&self, world: &World, entity: Entity) -> Option<Value> {
        (self.get)(world, entity)
    }

    pub(crate) fn set(&self, world: &mut World, entity: Entity, value: Value) -> Result<(), String> {
        (self.set)(world, entity, value)
    }

    pub(crate) fn add_default(&self, world: &mut World, entity: Entity) -> Result<(), String> {
        (self.add_default)(world, entity)
    }

    pub(crate) fn remove(&self, world: &mut World, entity: Entity) -> bool {
        (self.remove)(world, entity)
    }
}

fn has<T: SceneComponent>(world: &World, entity: Entity) -> bool {
    world.get::<T>(entity).is_some()
}

fn get<T: SceneComponent>(world: &World, entity: Entity) -> Option<Value> {
    world.get::<T>(entity).and_then(|v| serde_json::to_value(v).ok())
}

fn set<T: SceneComponent>(world: &mut World, entity: Entity, value: Value) -> Result<(), String> {
    let parsed: T = serde_json::from_value(value).map_err(|e| e.to_string())?;
    parsed.validate()?;
    world.insert(entity, parsed).map_err(|e| e.to_string())
}

fn add_default<T: SceneComponent>(world: &mut World, entity: Entity) -> Result<(), String> {
    world.insert(entity, T::default()).map_err(|e| e.to_string())
}

fn default_value<T: SceneComponent>() -> Value {
    serde_json::to_value(T::default()).unwrap_or(Value::Null)
}

fn remove<T: SceneComponent>(world: &mut World, entity: Entity) -> bool {
    matches!(world.remove::<T>(entity), Ok(Some(_)))
}

fn has_value<T: bayleaf_ecs::Component>(world: &World, entity: Entity) -> bool {
    world.get::<T>(entity).is_some()
}

fn get_value<T: Serialize + bayleaf_ecs::Component>(world: &World, entity: Entity) -> Option<Value> {
    world.get::<T>(entity).and_then(|v| serde_json::to_value(v).ok())
}

fn set_value<T: DeserializeOwned + bayleaf_ecs::Component>(world: &mut World, entity: Entity, value: Value) -> Result<(), String> {
    let parsed: T = serde_json::from_value(value).map_err(|e| e.to_string())?;
    world.insert(entity, parsed).map_err(|e| e.to_string())
}

fn add_default_value<T: Default + bayleaf_ecs::Component>(world: &mut World, entity: Entity) -> Result<(), String> {
    world.insert(entity, T::default()).map_err(|e| e.to_string())
}

fn default_of<T: Serialize + Default>() -> Value {
    serde_json::to_value(T::default()).unwrap_or(Value::Null)
}

fn remove_value<T: bayleaf_ecs::Component>(world: &mut World, entity: Entity) -> bool {
    matches!(world.remove::<T>(entity), Ok(Some(_)))
}

/// The components of plugins an object carries that no type registered here stands for, by key,
/// each kept as written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginComponents(pub BTreeMap<String, Value>);

/// Longest key a plugin's component may have.
pub const MAX_PLUGIN_KEY: usize = 128;

/// Whether `name` is a plugin component's key: three or more parts separated by dots (the plugin's
/// author, its name, then the component's), each a lowercase letter followed by letters and digits,
/// at most [`MAX_PLUGIN_KEY`] characters in all. The engine's own components have no dots.
pub fn is_plugin_key(name: &str) -> bool {
    name.len() <= MAX_PLUGIN_KEY && name.split('.').count() >= 3 && name.split('.').all(is_id_part)
}

/// One part of a dotted id: a lowercase ASCII letter, then ASCII letters and digits.
pub fn is_id_part(part: &str) -> bool {
    let mut chars = part.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_alphanumeric())
}

/// `text` as a string that lives as long as the program: each distinct text is kept once. For the
/// few names plugins bring (component keys, labels), which the scene hands out as `&'static str`.
pub fn intern(text: &str) -> &'static str {
    static KEPT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = kept.get(text) {
        return found;
    }
    let leaked: &'static str = Box::leak(text.to_owned().into_boxed_str());
    kept.insert(leaked);
    leaked
}

/// The component types of plugins built into the program, registered once as it starts.
static NATIVE: RwLock<Vec<ComponentKind>> = RwLock::new(Vec::new());

/// Registers the component type of a plugin built into the program ([`ComponentKind::of_value`]),
/// for every scene made from now on; one already registered under its name is replaced. Its key
/// must be a plugin component's key ([`is_plugin_key`]).
pub fn register_native(kind: ComponentKind) -> Result<(), String> {
    if !is_plugin_key(kind.name) {
        return Err(format!("{:?} is not a plugin component's key (author.plugin.component)", kind.name));
    }
    put_native(kind);
    Ok(())
}

/// Registers the component type of a plugin the engine ships as one of its modules under a key it
/// claims, without the plugin's id (`terrain`): a name the scene's own types do not have. Which
/// plugin may claim which key is the engine's to check.
pub fn register_claimed(kind: ComponentKind) -> Result<(), String> {
    if !is_id_part(kind.name) || kind.name.len() > 64 || ComponentRegistry::without_native().find(kind.name).is_some() {
        return Err(format!("{:?} is not a key a plugin may claim: one name, which none of the scene's own components has", kind.name));
    }
    put_native(kind);
    Ok(())
}

fn put_native(kind: ComponentKind) {
    let mut native = NATIVE.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    native.retain(|k| k.name != kind.name);
    native.push(kind);
}

/// Takes away the component type of a plugin built into the program registered under `name`, for
/// every scene made from now on: a plugin registered again under other keys leaves none behind.
pub fn unregister_native(name: &str) {
    NATIVE.write().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|k| k.name != name);
}

/// Every component type the scene can store, in inspector order.
#[derive(Clone)]
pub struct ComponentRegistry {
    kinds: Vec<ComponentKind>,
}

impl ComponentRegistry {
    /// The scene's own types, then those of plugins built into the program.
    pub fn builtin() -> Self {
        let mut all = Self::without_native();
        all.kinds.extend(NATIVE.read().map(|native| native.clone()).unwrap_or_default());
        all
    }

    /// The scene's own types alone, without plugins'.
    pub fn without_native() -> Self {
        Self {
            kinds: vec![
                ComponentKind::of::<Name>(),
                ComponentKind::of::<Transform>(),
                ComponentKind::of::<Layer>(),
                ComponentKind::of::<crate::components::Active>(),
                ComponentKind::of::<Mesh>(),
                ComponentKind::of::<Sprite>(),
                ComponentKind::of::<TileMap>(),
                ComponentKind::of::<SpriteAnimation>(),
                ComponentKind::of::<crate::components::TextLabel>(),
                ComponentKind::of::<Camera>(),
                ComponentKind::of::<crate::components::CameraPicture>(),
                ComponentKind::of::<DirectionalLight>(),
                ComponentKind::of::<PointLight>(),
                ComponentKind::of::<SpotLight>(),
                ComponentKind::of::<Light2d>(),
                ComponentKind::of::<crate::components::ShadowCaster2d>(),
                ComponentKind::of::<Environment>(),
                ComponentKind::of::<EffectsArea>(),
                ComponentKind::of::<BakedLightArea>(),
                ComponentKind::of::<Decal>(),
                ComponentKind::of::<crate::components::ReflectionVolume>(),
                ComponentKind::of::<crate::components::FlatMirror>(),
                ComponentKind::of::<RigidBody>(),
                ComponentKind::of::<Collider>(),
                ComponentKind::of::<CharacterBody>(),
                ComponentKind::of::<Joint>(),
                ComponentKind::of::<RigidBody2d>(),
                ComponentKind::of::<Collider2d>(),
                ComponentKind::of::<CharacterBody2d>(),
                ComponentKind::of::<Joint2d>(),
                ComponentKind::of::<ModelAnimation>(),
                ComponentKind::of::<KeyframeAnimation>(),
                ComponentKind::of::<crate::components::CutscenePlayer>(),
                ComponentKind::of::<crate::components::FrameTarget>(),
                ComponentKind::of::<FollowJoint>(),
                ComponentKind::of::<crate::components::InverseKinematics>(),
                ComponentKind::of::<crate::components::SkeletonBodies>(),
                ComponentKind::of::<crate::components::BoneBody>(),
                ComponentKind::of::<AudioSource>(),
                ComponentKind::of::<crate::components::SoundArea>(),
                ComponentKind::of::<ParticleEmitter>(),
                ComponentKind::of::<Interface>(),
                ComponentKind::of::<StreamedArea>(),
                ComponentKind::of::<NavigationArea>(),
                ComponentKind::of::<NavigationAgent>(),
                ComponentKind::of::<NavigationLink>(),
                ComponentKind::of::<NavigationObstacle>(),
                ComponentKind::of::<Terrain>(),
                ComponentKind::of::<Scatter>(),
                ComponentKind::of::<Spline>(),
                ComponentKind::of::<FollowSpline>(),
                ComponentKind::of::<SpreadAlongSpline>(),
                ComponentKind::of::<BendAlongSpline>(),
                ComponentKind::of::<PlayerControl>(),
                ComponentKind::of::<GameRules>(),
                ComponentKind::of::<PlayerStart>(),
                ComponentKind::of::<BehaviourTree>(),
                ComponentKind::of::<crate::components::SavedObject>(),
                ComponentKind::of::<InputMap>(),
                ComponentKind::of::<Scripts>(),
                ComponentKind::of::<Tags>(),
                ComponentKind::of::<Prefab>(),
            ],
        }
    }

    pub fn kinds(&self) -> &[ComponentKind] {
        &self.kinds
    }

    pub fn find(&self, name: &str) -> Option<&ComponentKind> {
        self.kinds.iter().find(|k| k.name == name)
    }
}
