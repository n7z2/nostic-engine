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

use super::{light_from_kind, LevelObjectData, ObjectKind, TransformData};
use crate::{
    actor::ActorData,
    anim::AnimatedModel,
    bake::StaticGeometry,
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
        Some(Self { name: name.into(), transform: (&Transform::IDENTITY).into(), kind, volume, actor: None })
    }

    /// A new component of the game's component class `class`, named `name`, at its
    /// object's middle: only a place, with the class on it. Unreal: a game's
    /// `UActorComponent` class added with Add Component.
    pub fn of_class(class: &str, name: impl Into<String>) -> Self {
        let place = (&Transform::IDENTITY).into();
        Self { name: name.into(), transform: place, kind: ObjectKind::Empty, volume: None, actor: Some(ActorData::new(class)) }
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

    /// It as an object of its own, with its place from its object: what Properties edits
    /// with the sections of an object's ([`Self::take_settings`] takes them back).
    pub fn as_object(&self) -> LevelObjectData {
        let object = LevelObjectData::new(self.name.clone(), Transform::from(&self.transform), self.kind.clone());
        LevelObjectData { volume: self.volume.clone(), actor: self.actor.clone(), ..object }
    }

    /// Takes the name, place, kind, volume and class of `object` ([`Self::as_object`]).
    pub fn take_settings(&mut self, object: &LevelObjectData) {
        self.name = object.name.clone();
        self.transform = object.transform.clone();
        self.kind = object.kind.clone();
        self.volume = object.volume.clone();
        self.actor = object.actor.clone();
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

/// The component children of `owner`, in the order they were made (the level's).
pub fn component_entities(world: &World, owner: Entity) -> Vec<Entity> {
    let Some(children) = world.get::<Children>(owner) else { return Vec::new() };
    children.iter().filter(|child| world.get::<ObjectComponent>(*child).is_some()).collect()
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
        for (entity, data) in built.into_iter().zip(wanted) {
            change_component(world, entity, data, owner_is_static);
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
