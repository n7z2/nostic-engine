//! Components: what an object holds besides its own kind, each with its own place
//! from it (Unreal's scene components added to an actor with + Add, its own kind
//! being the root component): a model, a light, a sound, particles or a collision
//! volume with its own collision filter.
//!
//! An object's components are saved with it ([`LevelObjectData::components`]) and kept
//! on it as [`ObjectComponents`]; each is built as a child of it marked
//! [`ObjectComponent`], made of what its kind needs (the same as an object of that
//! kind), so lights, sounds and models work as they do on their own. What a
//! component's meshes are is the object's: they're solid with its collision filter,
//! and rays, hits and overlaps say the object, as Unreal's say the actor. A
//! component's volume tells its object's class what comes in and goes out
//! (`actor::overlaps`). Game code finds them with `components.find`.
//!
//! A component can have a class of its own, from a game's code (Unreal: a
//! `UActorComponent` subclass with logic): one written as a component's
//! ([`Actor::COMPONENT`](crate::actor::Actor::COMPONENT), C++ `nos::Component`), run on
//! the component's entity, so one object holds several classes. Game code adds and
//! removes components while playing (`components.add`, `components.remove`).

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::{light_from_kind, LevelAttach, LevelObjectData, ObjectKind, TransformData};
use crate::{
    actor::ActorData,
    anim::{states::ModelStates, AnimatedModel},
    bake::StaticGeometry,
    nav::AffectsNoNavigation,
    render::{LightMobility, NosPointLight},
    sound::SoundSource,
    volume::CollisionVolume,
};

/// A component of an object as levels and prefabs save it. Unreal: a scene component
/// in an actor's Components list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectComponentData {
    /// What Properties lists it as and game code finds it by; one of a name per object.
    pub name: String,
    /// Where it is from its object, in the object's own directions and size (Unreal: its
    /// relative location, rotation and scale).
    pub transform: TransformData,
    /// What it is: a [`Model`](ObjectKind::Model), [`PointLight`](ObjectKind::PointLight),
    /// [`SpotLight`](ObjectKind::SpotLight), [`Sound`](ObjectKind::Sound) or
    /// [`Particles`](ObjectKind::Particles), or [`Empty`](ObjectKind::Empty) with a
    /// `volume` ([`ObjectComponentData::can_be`]).
    pub kind: ObjectKind,
    /// A collision volume, for a Collision Volume component (Unreal: a Box, Sphere or
    /// Capsule Collision component).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<CollisionVolume>,
    /// Its own class from the game's code, one written as a component's, and the
    /// fields that differ from the class's (Unreal: a component of a game's
    /// `UActorComponent` class, its properties).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<ActorData>,
    /// What it's on, if not its object itself: another of its object's components by
    /// name (`to`; "" for the object itself), at a point of that one's model (a bone,
    /// an empty, a point added in the Model tab; "" for none). Its `transform` is then
    /// from that one, or from that point. Not written when it's on its object (older
    /// levels and prefabs read as before). Unreal: a scene component's `AttachParent`
    /// and `AttachSocketName`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<LevelAttach>,
    /// For an animated model: the Animation States file it plays from the start of play,
    /// as an object's ([`LevelObjectData::animation_states`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub animation_states: String,
    /// Whether the level's navigation mesh is built round it, as an object's
    /// ([`LevelObjectData::affects_navigation`]); not written when on.
    #[serde(default = "super::default_true", skip_serializing_if = "Clone::clone")]
    pub affects_navigation: bool,
    /// The game's own components on it, each as the level writes it, by name, as an
    /// object's ([`LevelObjectData::game_components`]): put on its entity as it's built.
    /// Not written when it has none. Unreal: a component's own properties; Bevy: the
    /// components of a child entity.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub game_components: std::collections::BTreeMap<String, String>,
}

/// What + Add offers, in its order: each kind's name in Properties, and the component it
/// makes. Unreal: the Add Component menu's Common entries.
pub const COMPONENT_KINDS: [&str; 6] = ["Model", "Point Light", "Spot Light", "Sound", "Particles", "Collision Volume"];

impl ObjectComponentData {
    /// A new component of the kind called `kind` in [`COMPONENT_KINDS`], named `name`,
    /// at its object's middle, as an object of that kind is placed; `None` for another
    /// name. A model has no file until one is chosen.
    pub fn new(kind: &str, name: impl Into<String>) -> Option<Self> {
        let (kind, volume) = match kind {
            "Model" => (ObjectKind::Model { path: String::new(), animated: false, autoplay: None }, None),
            // Dynamic here: [`LevelObjectData::add_component`] bakes it on a Static object.
            "Point Light" | "Spot Light" => {
                let angle = (kind == "Spot Light").then_some(35.0);
                let light = NosPointLight { angle, ..default() };
                (super::light_to_kind(&light, light.intensity), None)
            }
            "Sound" => (ObjectKind::Sound(SoundSource { looping: true, ..default() }), None),
            "Particles" => (ObjectKind::Particles(default()), None),
            "Collision Volume" => (ObjectKind::Empty, Some(CollisionVolume::default())),
            _ => return None,
        };
        let transform = (&Transform::IDENTITY).into();
        let (animation_states, game_components) = (String::new(), default());
        Some(Self { name: name.into(), transform, kind, volume, actor: None, attach: None, animation_states, affects_navigation: true, game_components })
    }

    /// A new component of the game's component class `class`, named `name`, at its
    /// object's middle: only a place, with the class on it. Unreal: a game's
    /// `UActorComponent` class added with Add Component.
    pub fn of_class(class: &str, name: impl Into<String>) -> Self {
        let place = (&Transform::IDENTITY).into();
        let actor = Some(ActorData::new(class));
        let animation_states = String::new();
        let game_components = default();
        Self { name: name.into(), transform: place, kind: ObjectKind::Empty, volume: None, actor, attach: None, animation_states, affects_navigation: true, game_components }
    }

    /// Whether a component can be of `kind`: a model, a light, a sound, particles, or
    /// empty (with a volume, or only a place).
    pub fn can_be(kind: &ObjectKind) -> bool {
        matches!(
            kind,
            ObjectKind::Model { .. } | ObjectKind::PointLight { .. } | ObjectKind::SpotLight { .. } | ObjectKind::Sound(_) | ObjectKind::Particles(_) | ObjectKind::Empty
        )
    }

    /// Which of [`COMPONENT_KINDS`] it is ("Empty" for a place only).
    pub fn kind_name(&self) -> &'static str {
        match (&self.kind, &self.volume) {
            (ObjectKind::Model { .. }, _) => "Model",
            (ObjectKind::PointLight { .. }, _) => "Point Light",
            (ObjectKind::SpotLight { .. }, _) => "Spot Light",
            (ObjectKind::Sound(_), _) => "Sound",
            (ObjectKind::Particles(_), _) => "Particles",
            (_, Some(_)) => "Collision Volume",
            _ => "Empty",
        }
    }

    /// It as an object of its own, with its place from what it's on: what Properties
    /// edits with the sections of an object's ([`Self::take_settings`] takes them back).
    pub fn as_object(&self) -> LevelObjectData {
        let object = LevelObjectData::new(self.name.clone(), Transform::from(&self.transform), self.kind.clone());
        let (animation_states, affects_navigation) = (self.animation_states.clone(), self.affects_navigation);
        let (volume, actor, attach) = (self.volume.clone(), self.actor.clone(), self.attach.clone());
        let game_components = self.game_components.clone();
        LevelObjectData { volume, actor, attach, animation_states, affects_navigation, game_components, ..object }
    }

    /// Takes the name, place, kind, volume, class, what it's on, Animation States,
    /// whether it affects navigation and the game components of `object`
    /// ([`Self::as_object`]).
    pub fn take_settings(&mut self, object: &LevelObjectData) {
        self.name = object.name.clone();
        self.transform = object.transform.clone();
        self.kind = object.kind.clone();
        self.volume = object.volume.clone();
        self.actor = object.actor.clone();
        self.attach = object.attach.clone();
        self.animation_states.clone_from(&object.animation_states);
        self.affects_navigation = object.affects_navigation;
        self.game_components.clone_from(&object.game_components);
    }

    /// The name of the component it's on, if it's on one of its object's ("" for a point
    /// of the object itself is the object).
    pub fn on_component(&self) -> Option<&str> {
        self.attach.as_ref().map(|attach| attach.to.as_str()).filter(|to| !to.is_empty())
    }

    /// Whether `other` is built the same way, so it can be changed in place: the same
    /// name and sort, and for a model the same file.
    fn builds_as(&self, other: &Self) -> bool {
        let same_model = match (&self.kind, &other.kind) {
            (ObjectKind::Model { path, animated, autoplay }, ObjectKind::Model { path: p, animated: a, autoplay: o }) => {
                path == p && animated == a && autoplay == o
            }
            _ => true,
        };
        self.name == other.name && std::mem::discriminant(&self.kind) == std::mem::discriminant(&other.kind) && same_model
    }
}

impl LevelObjectData {
    /// Adds a component of the kind called `kind` ([`COMPONENT_KINDS`]) at its middle,
    /// named apart from its others ([`free_component_name`]); gives its name, or `None`
    /// for no such kind. A light takes the object's mobility: Baked on a Static object,
    /// else Dynamic (Unreal: a component added to an actor takes its root's mobility).
    pub fn add_component(&mut self, kind: &str) -> Option<String> {
        let name = free_component_name(kind, &self.components);
        let mut component = ObjectComponentData::new(kind, name.clone())?;
        if let (true, ObjectKind::PointLight { mode, .. } | ObjectKind::SpotLight { mode, .. }) = (self.static_geometry, &mut component.kind) {
            *mode = LightMobility::Baked;
        }
        self.components.push(component);
        Some(name)
    }

    /// Adds a component of the game's component class `class` at its middle, named
    /// after the class apart from its others; gives its name. Unreal: Add Component
    /// with a game's own component class.
    pub fn add_component_of_class(&mut self, class: &str) -> String {
        let name = free_component_name(class, &self.components);
        self.components.push(ObjectComponentData::of_class(class, name.clone()));
        name
    }

    /// Its own game components and each of its components', each by name as the level
    /// writes them: for what reads or changes all of an object's (a file moved, objects
    /// renamed with their copies). Unreal: `AActor::ForEachComponent`, each component's
    /// properties; Bevy: an entity's components and its children's.
    pub fn game_component_maps_mut(&mut self) -> Vec<&mut std::collections::BTreeMap<String, String>> {
        let mut maps = vec![&mut self.game_components];
        maps.extend(self.components.iter_mut().map(|component| &mut component.game_components));
        maps
    }
}

/// How a component light set to `set` lights on its object: as set on a Static object;
/// on one that moves, Dynamic, as what's baked would stay where it was (Unreal: a
/// component can't be less movable than what it's attached to).
pub fn component_light_mobility(set: LightMobility, owner_is_static: bool) -> LightMobility {
    if owner_is_static { set } else { LightMobility::Dynamic }
}

/// The light a light component of `kind` gives on its object ([`component_light_mobility`]).
fn component_light(kind: &ObjectKind, owner_is_static: bool) -> Option<NosPointLight> {
    light_from_kind(kind).map(|light| NosPointLight { mode: component_light_mobility(light.mode, owner_is_static), ..light })
}

/// A name for a new component of `kind` that none of `taken` has: the kind's name, then
/// "Point Light 2", "Point Light 3"... (Unreal: `PointLight1`).
pub fn free_component_name(kind: &str, taken: &[ObjectComponentData]) -> String {
    free_name(kind, &taken.iter().map(|c| c.name.as_str()).collect::<Vec<_>>())
}

/// `wanted` if none of `taken` is called so, else "wanted 2", "wanted 3"...
pub(crate) fn free_name(kind: &str, taken: &[&str]) -> String {
    let free = |name: &str| !taken.contains(&name);
    if free(kind) {
        return kind.to_owned();
    }
    (2..).map(|n| format!("{kind} {n}")).find(|name| free(name)).expect("a free name")
}

/// An object's components as the level has them ([`LevelObjectData::components`]): what
/// it's saved with. Its [`ObjectComponent`] children are built from it.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct ObjectComponents(pub Vec<ObjectComponentData>);

/// A child of an object that's one of its components: its name and kind. Unreal: a
/// `USceneComponent` attached to the actor's root component.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct ObjectComponent {
    pub name: String,
    pub kind: ObjectKind,
}

/// The kind of a component or an object: `component`'s if there's one, else `object`'s.
pub fn kind_of<'a>(object: Option<&'a super::LevelObject>, component: Option<&'a ObjectComponent>) -> Option<&'a ObjectKind> {
    component.map(|c| &c.kind).or(object.map(|o| &o.0))
}

/// The components of `owner`, those on others of them too, in the order of its list
/// (the level's, Properties'), then those added while playing as they were made.
pub fn component_entities(world: &World, owner: Entity) -> Vec<Entity> {
    let on = |of: Entity| -> Vec<Entity> {
        let children = world.get::<Children>(of).into_iter().flatten().copied();
        children.filter(|child| world.get::<ObjectComponent>(*child).is_some()).collect()
    };
    let mut found = on(owner);
    let mut next = 0;
    while let Some(&at) = found.get(next) {
        found.extend(on(at));
        next += 1;
    }
    if let Some(listed) = world.get::<ObjectComponents>(owner).filter(|_| found.len() > 1) {
        let name = |e: Entity| world.get::<ObjectComponent>(e).map(|c| c.name.as_str());
        let place = |e: &Entity| listed.0.iter().position(|c| Some(c.name.as_str()) == name(*e)).unwrap_or(usize::MAX);
        found.sort_by_key(place);
    }
    found
}

/// The object `component` is a component of, past the components it's on; `None` for
/// what isn't one. Unreal: `UActorComponent::GetOwner`.
pub fn owner_of(world: &World, component: Entity) -> Option<Entity> {
    world.get::<ObjectComponent>(component)?;
    owner_by(component, |e| world.get::<ChildOf>(e).map(ChildOf::parent), |e| world.get::<ObjectComponent>(e).is_some())
}

/// [`owner_of`] by what `parent` and `is_component` say of each (for systems): the
/// first of `at` and what it's on that isn't a component.
pub fn owner_by(mut at: Entity, parent: impl Fn(Entity) -> Option<Entity>, is_component: impl Fn(Entity) -> bool) -> Option<Entity> {
    while is_component(at) {
        at = parent(at)?;
    }
    Some(at)
}

/// Gives `owner` the components `wanted`: those built the same way as it has are changed
/// in place (their place, light, sound, particles and volume), so loaded models stay;
/// else all are built anew. Nothing is kept on it if there are none.
pub(crate) fn set_components(world: &mut World, owner: Entity, wanted: &[ObjectComponentData]) {
    // Those game code added while playing aren't the level's: gone on Stop.
    let mut built = component_entities(world, owner);
    built.retain(|e| !crate::actor::spawned_in_play(world, *e));
    let now = world.get::<ObjectComponents>(owner).map(|c| c.0.clone()).unwrap_or_default();
    let in_place = built.len() == wanted.len() && now.len() == wanted.len() && now.iter().zip(wanted).all(|(a, b)| a.builds_as(b));
    let owner_is_static = world.get::<StaticGeometry>(owner).is_some();
    if in_place {
        for ((entity, data), was) in built.into_iter().zip(wanted).zip(&now) {
            change_component(world, entity, data, owner_is_static);
            // As an object's: those it has keep what's only for play.
            if was.game_components != data.game_components {
                crate::game_state::change_game_components(world, entity, &data.game_components);
            }
        }
    } else {
        for entity in built {
            if let Ok(entity) = world.get_entity_mut(entity) {
                entity.despawn();
            }
        }
        for data in wanted {
            spawn_component(world, owner, data, owner_is_static);
        }
    }
    let mut entity = world.entity_mut(owner);
    if wanted.is_empty() {
        entity.remove::<ObjectComponents>();
    } else if entity.get::<ObjectComponents>().is_none_or(|c| c.0 != wanted) {
        entity.insert(ObjectComponents(wanted.to_vec()));
    }
    attach_components(world, owner, wanted);
}

/// Puts each of `owner`'s components of the level on what its data says
/// ([`ObjectComponentData::attach`]): another of them, at a point of its model or not,
/// or the object itself. One on a component it hasn't got, or on one that's on it (a
/// loop), stays on the object, and the log says so.
fn attach_components(world: &mut World, owner: Entity, wanted: &[ObjectComponentData]) {
    let mut built = component_entities(world, owner);
    built.retain(|e| !crate::actor::spawned_in_play(world, *e));
    let named = |world: &World, name: &str| built.iter().copied().find(|e| world.get::<ObjectComponent>(*e).is_some_and(|c| c.name == name));
    for data in wanted {
        let Some(child) = named(world, &data.name) else { continue };
        let (to, point) = data.attach.as_ref().map_or(("", ""), |attach| (attach.to.as_str(), attach.point.as_str()));
        let parent = if to.is_empty() { Some(owner) } else { named(world, to) };
        let offset = Transform::from(&data.transform);
        let result = match parent {
            Some(parent) => crate::actor::attach_component(world, child, parent, point, offset, crate::actor::AttachRules::SNAP, false),
            None => Err(Some(format!("it's on \"{to}\", which its object hasn't got"))),
        };
        if let Err(why) = result {
            let object = world.get::<Name>(owner).map_or_else(String::new, |n| n.as_str().to_owned());
            warn!("The component \"{}\" of \"{object}\" stays on its object: {}", data.name, why.unwrap_or_else(|| "it can't be put there".into()));
            let _ = crate::actor::attach_component(world, child, owner, "", offset, crate::actor::AttachRules::SNAP, false);
        }
    }
}

/// Builds one component of `owner`.
pub(crate) fn spawn_component(world: &mut World, owner: Entity, data: &ObjectComponentData, owner_is_static: bool) -> Entity {
    let marker = ObjectComponent { name: data.name.clone(), kind: data.kind.clone() };
    let id = world.spawn((Name::new(data.name.clone()), Transform::from(&data.transform), Visibility::default(), marker, ChildOf(owner))).id();
    match &data.kind {
        // None yet: one is chosen in Properties.
        ObjectKind::Model { path, .. } if path.is_empty() => {}
        ObjectKind::Model { path, animated, autoplay } => {
            let server = world.resource::<AssetServer>().clone();
            if *animated {
                world.entity_mut(id).insert(AnimatedModel { gltf: server.load(path.clone()), autoplay: autoplay.clone() });
                if !data.animation_states.is_empty() {
                    world.entity_mut(id).insert(ModelStates(data.animation_states.clone()));
                }
            } else {
                world.entity_mut(id).insert(SceneRoot(server.load(GltfAssetLabel::Scene(0).from_asset(path.clone()))));
            }
        }
        kind @ (ObjectKind::PointLight { .. } | ObjectKind::SpotLight { .. }) => {
            world.entity_mut(id).insert(component_light(kind, owner_is_static).unwrap_or_default());
        }
        ObjectKind::Sound(source) => drop(world.entity_mut(id).insert(source.clone())),
        // `particles` looks at its kind.
        ObjectKind::Particles(_) | ObjectKind::Empty => {}
        other => warn!("A component can't be a {other:?}: \"{}\" is only a place", data.name),
    }
    if let Some(volume) = &data.volume {
        world.entity_mut(id).insert(volume.clone());
    }
    if let Some(actor) = &data.actor {
        world.entity_mut(id).insert(actor.clone());
    }
    if !data.affects_navigation {
        world.entity_mut(id).insert(AffectsNoNavigation);
    }
    if !data.game_components.is_empty() {
        crate::game_state::set_game_components(world, id, &data.game_components);
    }
    id
}

/// Changes a component built as `data` is ([`ObjectComponentData::builds_as`]) to it.
fn change_component(world: &mut World, id: Entity, data: &ObjectComponentData, owner_is_static: bool) {
    let mut entity = world.entity_mut(id);
    let place = Transform::from(&data.transform);
    if entity.get::<Transform>() != Some(&place) {
        entity.insert(place);
    }
    if entity.get::<ObjectComponent>().is_some_and(|c| c.kind != data.kind) {
        entity.insert(ObjectComponent { name: data.name.clone(), kind: data.kind.clone() });
    }
    if let Some(light) = component_light(&data.kind, owner_is_static) {
        if entity.get::<NosPointLight>() != Some(&light) {
            entity.insert(light);
        }
    }
    if let ObjectKind::Sound(source) = &data.kind {
        if entity.get::<SoundSource>() != Some(source) {
            entity.insert(source.clone());
        }
    }
    match &data.volume {
        Some(volume) if entity.get::<CollisionVolume>() != Some(volume) => drop(entity.insert(volume.clone())),
        Some(_) => {}
        None => drop(entity.remove::<CollisionVolume>()),
    }
    // Its class's settings, as the level has them (what runs is made from them as play starts).
    match &data.actor {
        Some(actor) if entity.get::<ActorData>() != Some(actor) => drop(entity.insert(actor.clone())),
        Some(_) => {}
        None => drop(entity.remove::<ActorData>()),
    }
    let states = (entity.contains::<AnimatedModel>() && !data.animation_states.is_empty()).then(|| ModelStates(data.animation_states.clone()));
    match states {
        Some(states) if entity.get::<ModelStates>() != Some(&states) => drop(entity.insert(states)),
        Some(_) => {}
        None => drop(entity.remove::<ModelStates>()),
    }
    match (data.affects_navigation, entity.contains::<AffectsNoNavigation>()) {
        (true, true) => drop(entity.remove::<AffectsNoNavigation>()),
        (false, false) => drop(entity.insert(AffectsNoNavigation)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{object_data, spawn_object, Level, LevelObject},
        prefab::Prefab,
        render::NosPointLight,
    };

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, AssetPlugin::default())).init_asset::<Mesh>().init_asset::<Image>().init_asset::<crate::render::NosMaterial>().init_asset::<Scene>();
        app
    }

    fn fridge() -> LevelObjectData {
        let mut fridge = LevelObjectData::new("Fridge", Transform::from_xyz(1.0, 0.0, 2.0), ObjectKind::Empty);
        let mut hum = ObjectComponentData::new("Sound", "Hum").unwrap();
        hum.transform = (&Transform::from_xyz(0.0, 0.9, 0.2)).into();
        let mut light = ObjectComponentData::new("Point Light", "Inside").unwrap();
        light.transform = (&Transform::from_xyz(0.0, 1.0, 0.0)).into();
        fridge.components = vec![hum, light, ObjectComponentData::new("Collision Volume", "Near").unwrap()];
        fridge
    }

    #[test]
    fn components_are_children_of_their_object_where_they_are_put() {
        let mut app = app();
        let data = fridge();
        let object = spawn_object(app.world_mut(), &data);
        app.update();
        let world = app.world();
        let parts = component_entities(world, object);
        assert_eq!(parts.len(), 3);
        let names: Vec<&str> = parts.iter().map(|e| world.get::<Name>(*e).unwrap().as_str()).collect();
        assert_eq!(names, ["Hum", "Inside", "Near"]);
        assert!(world.get::<SoundSource>(parts[0]).is_some_and(|s| s.looping));
        assert_eq!(world.get::<Transform>(parts[0]).unwrap().translation, Vec3::new(0.0, 0.9, 0.2), "its place from the object");
        let at = world.get::<GlobalTransform>(parts[1]).unwrap().translation();
        assert_eq!(at, Vec3::new(1.0, 1.0, 2.0), "and in the world");
        assert!(world.get::<NosPointLight>(parts[1]).is_some());
        assert!(world.get::<CollisionVolume>(parts[2]).is_some());
        assert!(parts.iter().all(|e| world.get::<LevelObject>(*e).is_none()), "no objects of their own");
        assert_eq!(object_data(world.entity(object)).unwrap(), data, "saved as they were");
    }

    /// A light added takes its object's mobility; one baked on an object that moves
    /// lights as Dynamic, and as set again once the object is Static.
    #[test]
    fn component_lights_are_never_baked_on_an_object_that_moves() {
        let mut app = app();
        let mode = |data: &ObjectComponentData| match data.kind {
            ObjectKind::PointLight { mode, .. } | ObjectKind::SpotLight { mode, .. } => mode,
            _ => panic!("{:?}", data.kind),
        };
        let mut moving = LevelObjectData::new("Cart", Transform::IDENTITY, ObjectKind::Empty);
        assert_eq!(moving.add_component("Spot Light").as_deref(), Some("Spot Light"));
        assert_eq!(mode(&moving.components[0]), LightMobility::Dynamic, "on a Movable object");
        let mut lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty).with_static();
        lamp.add_component("Point Light");
        assert_eq!(lamp.add_component("Point Light").as_deref(), Some("Point Light 2"), "named apart");
        assert_eq!(lamp.add_component("Sky"), None, "no such kind");
        assert_eq!(lamp.components.iter().map(mode).collect::<Vec<_>>(), [LightMobility::Baked; 2], "on a Static object");

        let object = spawn_object(app.world_mut(), &lamp);
        let lit = |app: &App| component_entities(app.world(), object).iter().map(|e| app.world().get::<NosPointLight>(*e).unwrap().mode).collect::<Vec<_>>();
        assert_eq!(lit(&app), [LightMobility::Baked; 2]);
        // Made Movable: Dynamic, though still set to Baked; Static again: Baked.
        lamp.static_geometry = false;
        assert!(crate::level::apply_object(app.world_mut(), object, &lamp));
        assert_eq!(lit(&app), [LightMobility::Dynamic; 2]);
        assert_eq!(object_data(app.world().entity(object)).unwrap().components, lamp.components, "kept as set");
        if let ObjectKind::PointLight { mode, .. } = &mut lamp.components[1].kind {
            *mode = LightMobility::Both;
        }
        lamp.static_geometry = true;
        assert!(crate::level::apply_object(app.world_mut(), object, &lamp));
        assert_eq!(lit(&app), [LightMobility::Baked, LightMobility::Both]);
        assert_eq!(component_light_mobility(LightMobility::Both, false), LightMobility::Dynamic);
    }

    #[test]
    fn changed_components_change_in_place_and_others_are_built_anew() {
        let mut app = app();
        let mut data = fridge();
        let object = spawn_object(app.world_mut(), &data);
        let before = component_entities(app.world(), object);

        // Brighter and moved: the same entities.
        if let ObjectKind::PointLight { intensity, .. } = &mut data.components[1].kind {
            *intensity = 3.0;
        }
        data.components[0].transform.translation = [0.0, 1.5, 0.0];
        data.components[2].volume = None;
        assert!(crate::level::apply_object(app.world_mut(), object, &data));
        let world = app.world();
        assert_eq!(component_entities(world, object), before);
        assert_eq!(world.get::<NosPointLight>(before[1]).unwrap().intensity, 3.0);
        assert_eq!(world.get::<Transform>(before[0]).unwrap().translation.y, 1.5);
        assert!(world.get::<CollisionVolume>(before[2]).is_none());
        assert_eq!(object_data(world.entity(object)).unwrap(), data);

        // Set not to affect navigation, and back: in place too, and kept.
        data.components[0].affects_navigation = false;
        assert!(crate::level::apply_object(app.world_mut(), object, &data));
        assert!(app.world().get::<AffectsNoNavigation>(before[0]).is_some());
        assert!(!object_data(app.world().entity(object)).unwrap().components[0].affects_navigation);
        assert!(!data.components[0].as_object().affects_navigation, "Properties edits it as an object's");
        let text = ron::to_string(&data.components[0]).unwrap();
        assert!(text.contains("affects_navigation:false") && !ron::to_string(&data.components[1]).unwrap().contains("affects_navigation"));
        let spawned = spawn_object(app.world_mut(), &data);
        assert!(app.world().get::<AffectsNoNavigation>(component_entities(app.world(), spawned)[0]).is_some(), "built so");
        app.world_mut().despawn(spawned);
        data.components[0].affects_navigation = true;
        assert!(crate::level::apply_object(app.world_mut(), object, &data));
        assert!(app.world().get::<AffectsNoNavigation>(before[0]).is_none());

        // Renamed and one taken away: built anew, in the list's order.
        data.components.remove(0);
        data.components[0].name = "Bulb".into();
        assert!(crate::level::apply_object(app.world_mut(), object, &data));
        let world = app.world();
        let after = component_entities(world, object);
        assert_eq!(after.len(), 2);
        assert!(before.iter().all(|e| world.get_entity(*e).is_err()), "the old ones gone");
        assert_eq!(world.get::<Name>(after[0]).unwrap().as_str(), "Bulb");

        // None left: nothing kept.
        data.components.clear();
        assert!(crate::level::apply_object(app.world_mut(), object, &data));
        assert!(component_entities(app.world(), object).is_empty());
        assert!(app.world().get::<ObjectComponents>(object).is_none());
    }

    #[test]
    fn levels_and_prefabs_keep_components_and_older_ones_read_as_before() {
        let older = r#"(name: "Old", transform: (translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)), kind: Empty)"#;
        let old: LevelObjectData = ron::from_str(older).unwrap();
        assert!(old.components.is_empty());
        let written = ron::to_string(&old).unwrap();
        assert!(!written.contains("components"), "not written when there are none: {written}");

        let level = Level { name: "Kitchen".into(), environment: default(), world: default(), game: default(), folders: Vec::new(), objects: vec![fridge()] };
        let text = ron::to_string(&level).unwrap();
        assert!(text.contains("components") && text.contains("Hum"));
        let back: Level = ron::from_str(&text).unwrap();
        assert_eq!(back.objects[0].components, fridge().components);

        let prefab = Prefab::new(vec![fridge()]);
        let placed = prefab.objects_at(Transform::from_xyz(5.0, 0.0, 0.0));
        assert_eq!(placed[0].components, fridge().components, "a prefab's objects keep theirs, placed with them");
    }

    /// One on another moves with it, its place from that one; two on each other: the
    /// second stays on the object. Written only for one that's on another.
    #[test]
    fn a_component_on_another_moves_with_it_and_a_loop_is_refused() {
        let mut app = app();
        let mut data = fridge();
        data.components[0].attach = Some(LevelAttach::to("Inside"));
        let mut d = ObjectComponentData::new("Sound", "D").unwrap();
        d.attach = Some(LevelAttach::to("E"));
        let mut e = ObjectComponentData::new("Sound", "E").unwrap();
        e.attach = Some(LevelAttach::to("D"));
        data.components.extend([d, e]);
        let object = spawn_object(app.world_mut(), &data);
        app.update();
        let world = app.world();
        let parts = component_entities(world, object);
        let names: Vec<&str> = parts.iter().map(|e| world.get::<Name>(*e).unwrap().as_str()).collect();
        assert_eq!(names, ["Hum", "Inside", "Near", "D", "E"], "in the list's order");
        let on = |e: Entity| world.get::<ChildOf>(e).map(ChildOf::parent);
        assert_eq!(parts.iter().map(|e| on(*e)).collect::<Vec<_>>(), [Some(parts[1]), Some(object), Some(object), Some(parts[4]), Some(object)]);
        assert_eq!(owner_of(world, parts[0]), Some(object));
        assert_eq!(owner_of(world, object), None, "an object is no component");
        let at = world.get::<GlobalTransform>(parts[0]).unwrap().translation();
        assert!(at.abs_diff_eq(Vec3::new(1.0, 1.9, 2.2), 1e-5), "the hum from the light: {at}");
        assert_eq!(object_data(world.entity(object)).unwrap(), data, "saved as it was");

        // The light moved: the hum with it, the same entities.
        data.components[1].transform.translation = [0.0, 2.0, 0.0];
        assert!(crate::level::apply_object(app.world_mut(), object, &data));
        app.update();
        assert_eq!(component_entities(app.world(), object), parts);
        let at = app.world().get::<GlobalTransform>(parts[0]).unwrap().translation();
        assert!(at.abs_diff_eq(Vec3::new(1.0, 2.9, 2.2), 1e-5), "{at}");
        // Back on the object: there, and nothing written.
        data.components[0].attach = None;
        assert!(crate::level::apply_object(app.world_mut(), object, &data));
        assert_eq!(app.world().get::<ChildOf>(parts[0]).map(ChildOf::parent), Some(object));
        let text = ron::to_string(&data.components[0]).unwrap();
        assert!(!text.contains("attach"), "{text}");
        let older: ObjectComponentData = ron::from_str(&text).unwrap();
        assert_eq!(older.attach, None);
    }

    #[test]
    fn new_components_are_named_apart_and_only_some_kinds_can_be_one() {
        let taken = fridge().components;
        assert_eq!(free_component_name("Sound", &taken), "Sound");
        let mut more = taken.clone();
        more.push(ObjectComponentData::new("Sound", "Sound").unwrap());
        assert_eq!(free_component_name("Sound", &more), "Sound 2");
        for kind in COMPONENT_KINDS {
            let made = ObjectComponentData::new(kind, kind).unwrap();
            assert_eq!(made.kind_name(), kind);
            assert!(ObjectComponentData::can_be(&made.kind));
        }
        assert!(ObjectComponentData::new("Sky", "Sky").is_none());
        assert!(!ObjectComponentData::can_be(&ObjectKind::Player));
        let mut object = fridge().components[1].as_object();
        object.name = "Bulb".into();
        let mut light = fridge().components[1].clone();
        light.take_settings(&object);
        assert_eq!(light.name, "Bulb");
    }
}
