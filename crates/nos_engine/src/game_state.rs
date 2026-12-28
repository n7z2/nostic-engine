//! Game code written as plain Bevy: a game's own components on the level's objects
//! and its own resources, kept by the engine the way it keeps its own.
//!
//! ```ignore
//! #[derive(Component, Reflect, Default)]
//! #[reflect(Component, Default)]
//! pub struct Hatch { pub open: bool, pub angle: f32 }
//!
//! app.register_game_component::<Hatch>()
//!     .init_game_resource::<Score>()
//!     .add_systems(Update, open_hatches.in_set(PlaySet::Actors));
//! ```
//!
//! A game component is saved with the level (its object's `game_components`, each
//! written by Bevy's reflection, `TypedReflectSerializer`), read into the component as
//! the level opens, and put back by Stop as play found it: values changed, components
//! added or taken off while playing. A level naming a component this program doesn't
//! have keeps its text, so saving loses nothing. A game resource is put back by Stop
//! too. What game code spawns while playing goes on Stop when it's spawned with
//! `StateScoped(EngineMode::Playing)` (Bevy's own). Unreal: an actor component's
//! `UPROPERTY` values saved with the map, and Play In Editor playing a copy of the
//! world; Unity: a `MonoBehaviour`'s serialized fields and Play Mode's reset.
//!
//! The level's files are read and written where no `World` is at hand
//! ([`crate::level::object_data`] has only the entity), so the types game components
//! are made of are kept here for the whole program, beside the app's own
//! `AppTypeRegistry` (where they're registered too, for tools).

use std::{
    any::TypeId,
    collections::BTreeMap,
    sync::{LazyLock, RwLock},
};

use bevy::{
    ecs::{component::Mutable, world::EntityRef},
    prelude::*,
    state::state::{StateTransition, StateTransitionSteps},
    reflect::{
        serde::{TypedReflectDeserializer, TypedReflectSerializer},
        ApplyError, DynamicStruct, GetTypeRegistration, NamedField, ReflectKind, ReflectMut, ReflectRef, StructInfo, TypeInfo, TypeRegistry, Typed, UnnamedField,
        VariantInfo,
    },
};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, Visitor};

use crate::EngineMode;

pub mod asset_paths;
pub mod field_info;
pub mod object_names;

pub use asset_paths::for_each_asset_path;
pub use field_info::{field_info, AssetKind, DataOf, EditableWhen, OnlyWith, ShownAs, ShownWhen, Unit};
pub use object_names::{missing_object, missing_object_name, rename_objects, ObjectNames};
use object_names::{ReadNames, WriteNames};

/// The game's own components and resources, kept by the engine.
pub trait GameStateAppExt {
    /// Makes `T` one of the game's components: saved with the level's objects that
    /// have it, read back as the level opens, and put back by Stop as play found it
    /// (its values, and whether the object has it at all). Registers `T` with Bevy's
    /// type registry, as `register_type` does; the types only a `BTreeMap` in it holds
    /// (its keys and values, which Bevy 0.16 doesn't register with it) are taken from
    /// the app's registry, so a game registers its own of them there with
    /// `register_type` (a warning as the app starts names any missing). `T` derives `Component`, `Reflect` and
    /// `Default` (and is mutable, as Properties changes it); fields marked
    /// `#[reflect(ignore)]` aren't saved and are their
    /// default again after Stop (what's only for play). The level's objects' are kept
    /// before any `OnEnter(EngineMode::Playing)` system runs and put back after every
    /// `OnExit(EngineMode::Playing)` one. Unreal: a `UActorComponent`
    /// class with `UPROPERTY(EditAnywhere)` fields; Unity: a `MonoBehaviour`'s
    /// serialized fields.
    fn register_game_component<T>(&mut self) -> &mut Self
    where
        T: Component<Mutability = Mutable> + Reflect + FromReflect + GetTypeRegistration + Typed + Default;

    /// Adds the game's resource `T` as `init_resource` does, which Stop puts back as
    /// play found it (removed if play began without it), so each Play starts the same.
    /// It's kept before any `OnEnter(EngineMode::Playing)` system runs and put back
    /// after every `OnExit(EngineMode::Playing)` one, so what a game's own do to it is
    /// undone too.
    /// Registers `T` with Bevy's type registry. Unreal: a game mode's or game state's
    /// values, made anew for each Play In Editor; Unity: a static reset on entering
    /// Play Mode.
    fn init_game_resource<T>(&mut self) -> &mut Self
    where
        T: Resource + FromReflect + GetTypeRegistration + Typed + Default;
}

impl GameStateAppExt for App {
    fn register_game_component<T>(&mut self) -> &mut Self
    where
        T: Component<Mutability = Mutable> + Reflect + FromReflect + GetTypeRegistration + Typed + Default,
    {
        self.register_type::<T>();
        let mut types = GAME_TYPES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        types.registry.register::<T>();
        // What Bevy 0.16 doesn't register with it, a `BTreeMap`'s keys and values, from
        // the app's own types: now, and again as the app starts, once the game has
        // registered all of its own (said there where one is still missing).
        let app_types = self.world().resource::<AppTypeRegistry>().clone();
        take_registrations(&mut types.registry, &app_types.read(), T::type_info());
        self.add_systems(PreStartup, |app_types: Res<AppTypeRegistry>| {
            let mut types = GAME_TYPES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
            let name = T::type_info().type_path_table().short_path();
            for missing in take_registrations(&mut types.registry, &app_types.read(), T::type_info()) {
                warn!("{name} holds {missing}, which isn't registered: levels can't read {name} until the game adds `app.register_type::<{missing}>()` (Bevy 0.16 doesn't register a BTreeMap's keys and values)");
            }
        });
        if !types.components.iter().any(|known| known.type_id == TypeId::of::<T>()) {
            let name = T::type_info().type_path_table().short_path();
            if types.components.iter().any(|known| known.name == name) {
                warn!("The game has two components called {name}: levels keep the first one's values");
            }
            types.components.push(GameComponentType {
                type_id: TypeId::of::<T>(),
                name,
                default: || Box::new(T::default()),
                has: |entity| entity.contains::<T>(),
                save: save_component::<T>,
                load: load_component::<T>,
                insert: |entity, value| {
                    if let Ok(value) = value.downcast::<T>() {
                        entity.insert(*value);
                    }
                },
                apply: |entity, value| match entity.get_mut::<T>() {
                    Some(mut now) => drop(apply_whole(now.as_partial_reflect_mut(), value.as_partial_reflect())),
                    None => {
                        if let Ok(value) = value.downcast::<T>() {
                            entity.insert(*value);
                        }
                    }
                },
                remove: |entity| {
                    entity.remove::<T>();
                },
                entities: |entity, map| {
                    let Some(mut component) = entity.get_mut::<T>() else { return };
                    let mut changed = false;
                    object_names::for_each_entity(component.bypass_change_detection().as_partial_reflect_mut(), &mut |held| {
                        if let Some(new) = map(*held) {
                            *held = new;
                            changed = true;
                        }
                    });
                    if changed {
                        component.set_changed();
                    }
                },
            });
        }
        self
    }

    fn init_game_resource<T>(&mut self) -> &mut Self
    where
        T: Resource + FromReflect + GetTypeRegistration + Typed + Default,
    {
        self.world_mut().get_resource_or_init::<GameResources>().0.push((keep_resource::<T>, put_back_resource::<T>));
        self.register_type::<T>().init_resource::<T>()
    }
}

/// How to keep each game resource as play starts and put it back as it stops.
#[derive(Resource, Default)]
struct GameResources(Vec<(fn(&mut World), fn(&mut World))>);

/// The game's components on a level's object as play found them, for Stop.
#[derive(Component)]
struct GameComponentsBeforePlay(BTreeMap<String, String>);

/// Keeps what play changes as it starts and puts it back as it stops
/// ([`play_starts_and_stops`]), whether or not the game registered anything, so the
/// level's objects are always remembered at the same moment. Once, by the engine's
/// `ActorPlugin`.
pub(crate) fn build(app: &mut App) {
    app.init_resource::<GameResources>()
        .add_systems(StateTransition, play_starts_and_stops.in_set(StateTransitionSteps::TransitionSchedules))
        .add_systems(PostUpdate, object_names::find_objects_in_level.run_if(any_with_component::<object_names::WaitsForObjects>));
}

/// Keeps the game's components and resources as play starts, and puts them back as it
/// stops. Between Bevy's exit and enter schedules (`StateTransitionSteps::
/// TransitionSchedules`): as play starts, after `OnExit(EngineMode::Editing)` and
/// before every `OnEnter(EngineMode::Playing)` system, so what a game's `OnEnter` does
/// is play's; as it stops, after every `OnExit(EngineMode::Playing)` system (the
/// engine's `StopSet`s and a game's own), so what those do is undone too, and before
/// `OnEnter(EngineMode::Editing)`. The level's objects are remembered here too
/// (`BeforePlay`, which `StopSet::Restore` puts back), before any `OnEnter`.
fn play_starts_and_stops(world: &mut World, mut was: Local<Option<EngineMode>>) {
    let Some(now) = world.get_resource::<State<EngineMode>>().map(|mode| *mode.get()) else { return };
    let before = was.replace(now);
    if before == Some(now) {
        return;
    }
    let resources: Vec<_> = world.resource::<GameResources>().0.clone();
    if now == EngineMode::Playing {
        crate::actor::remember_level_now(world);
        let mut objects = world.query_filtered::<Entity, (crate::level::InLevel, Without<crate::actor::SpawnedInPlay>)>();
        let mut objects: Vec<Entity> = objects.iter(world).collect();
        // Their components' too (Bevy: their children's), but for those made in play.
        let mut parts = world.query_filtered::<Entity, (With<crate::level::ObjectComponent>, Without<crate::actor::SpawnedInPlay>)>();
        objects.extend(parts.iter(world));
        for object in objects {
            let kept = game_components_of(world.entity(object), None);
            world.entity_mut(object).insert(GameComponentsBeforePlay(kept));
        }
        resources.iter().for_each(|(keep, _)| keep(world));
    } else if before == Some(EngineMode::Playing) {
        let mut kept = world.query::<(Entity, &GameComponentsBeforePlay)>();
        let kept: Vec<(Entity, BTreeMap<String, String>)> = kept.iter(world).map(|(object, kept)| (object, kept.0.clone())).collect();
        for (object, components) in kept {
            world.entity_mut(object).remove::<GameComponentsBeforePlay>();
            set_game_components(world, object, &components);
        }
        resources.iter().for_each(|(_, put_back)| put_back(world));
    }
}

/// One of the game's component types, as the level's files read and write it.
struct GameComponentType {
    type_id: TypeId,
    /// What the level calls it: its type's name without its module (`Hatch`).
    name: &'static str,
    default: fn() -> Box<dyn Reflect>,
    has: fn(EntityRef) -> bool,
    save: fn(EntityRef, &TypeRegistry, Option<&ObjectNames>) -> Option<Result<String, String>>,
    load: fn(&str, &TypeRegistry) -> Result<Loaded, String>,
    insert: fn(&mut EntityWorldMut, Box<dyn Reflect>),
    /// Sets the saved fields of the one it has (its `#[reflect(ignore)]` ones kept), or
    /// inserts it.
    apply: fn(&mut EntityWorldMut, Box<dyn Reflect>),
    remove: fn(&mut EntityWorldMut),
    /// Sets each `Entity` of the one it has that the function gives another for.
    entities: fn(&mut EntityWorldMut, &mut dyn FnMut(Entity) -> Option<Entity>),
}

/// A game component read from its text.
struct Loaded {
    value: Box<dyn Reflect>,
    /// The fields the text has that the component no longer does, left out.
    dropped: Vec<String>,
    /// It names an object by its name ([`missing_object`] until it's found).
    names_objects: bool,
}

#[derive(Default)]
struct GameTypes {
    /// Every type the game's components are made of, with Bevy's own for the
    /// numbers and texts in them.
    registry: TypeRegistry,
    components: Vec<GameComponentType>,
}

static GAME_TYPES: LazyLock<RwLock<GameTypes>> =
    LazyLock::new(|| RwLock::new(GameTypes { registry: TypeRegistry::new(), components: Vec::new() }));

/// Adds to `game` the registrations of the types inside `info` (its fields', items',
/// keys', values' and enum variants' fields', all the way in) it hasn't got, from `app`
/// (the app's own registry: Bevy's types and those the game registered). Bevy 0.16
/// registers a type's fields and a list's items with it, but not a `BTreeMap`'s keys and
/// values. Gives the paths of those neither has.
fn take_registrations(game: &mut TypeRegistry, app: &TypeRegistry, info: &'static TypeInfo) -> Vec<&'static str> {
    let mut inside = Vec::new();
    types_inside(info, &mut inside);
    let mut missing = Vec::new();
    for ty in inside {
        if game.contains(ty.type_id()) {
            continue;
        }
        match app.get(ty.type_id()) {
            Some(registration) => drop(game.add_registration(registration.clone())),
            None => missing.push(ty.type_path()),
        }
    }
    missing
}

/// `info` and every type inside it, each once.
fn types_inside(info: &'static TypeInfo, found: &mut Vec<&'static TypeInfo>) {
    if found.iter().any(|seen| seen.type_id() == info.type_id()) {
        return;
    }
    found.push(info);
    let inner: Vec<Option<&'static TypeInfo>> = match info {
        TypeInfo::Struct(fields) => fields.iter().map(NamedField::type_info).collect(),
        TypeInfo::TupleStruct(fields) => fields.iter().map(UnnamedField::type_info).collect(),
        TypeInfo::Tuple(fields) => fields.iter().map(UnnamedField::type_info).collect(),
        TypeInfo::List(list) => vec![list.item_info()],
        TypeInfo::Array(array) => vec![array.item_info()],
        TypeInfo::Map(map) => vec![map.key_info(), map.value_info()],
        // Bevy registers a set's values with it (and its `SetInfo` has none to give).
        TypeInfo::Set(_) => Vec::new(),
        TypeInfo::Enum(variants) => variants
            .iter()
            .flat_map(|variant| match variant {
                VariantInfo::Struct(fields) => fields.iter().map(NamedField::type_info).collect::<Vec<_>>(),
                VariantInfo::Tuple(fields) => fields.iter().map(UnnamedField::type_info).collect(),
                VariantInfo::Unit(_) => Vec::new(),
            })
            .collect(),
        TypeInfo::Opaque(_) => Vec::new(),
    };
    for each in inner.into_iter().flatten() {
        types_inside(each, found);
    }
}

/// What the warning says of a level's object with game components this program doesn't
/// have (they're kept as written): "Door has game components this program doesn't have
/// (Swing): kept as written".
pub const NOT_IN_THIS_PROGRAM: &str = "game components this program doesn't have";

/// The names levels give the game's components ([`GameStateAppExt::register_game_component`]),
/// in the order the game registered them: what an editor offers to add. Unreal:
/// `GetDerivedClasses` of `UActorComponent`, as Add Component lists them; Unity:
/// `TypeCache.GetTypesDerivedFrom<MonoBehaviour>`.
pub fn game_component_names() -> Vec<&'static str> {
    GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner()).components.iter().map(|kind| kind.name).collect()
}

/// The names of the game's components `entity` has, in the order the game registered
/// them: what an object picker taking only objects with one
/// ([`OnlyWith`]) chooses by. Unreal: `AActor::GetComponents`; Bevy: `EntityRef::contains`
/// for each.
pub fn game_component_names_of(entity: EntityRef) -> Vec<&'static str> {
    let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    types.components.iter().filter(|kind| (kind.has)(entity)).map(|kind| kind.name).collect()
}

/// The game component `name` as it starts: its type's `Default`. `None` for one this
/// program doesn't have. Unreal: a component class's default object
/// (`UClass::GetDefaultObject`).
pub fn default_game_component(name: &str) -> Option<Box<dyn Reflect>> {
    let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    types.components.iter().find(|kind| kind.name == name).map(|kind| (kind.default)())
}

/// Reads the game component `name` from its text as a level's object is read: what the
/// text leaves out is the component's default, a field it no longer has is left out.
/// An error for a component this program doesn't have, or text it can't read. Unreal:
/// `FProperty::ImportText_Direct`.
/// An `Entity` field written by its object's name is that name's [`missing_object`],
/// written back by [`write_game_component`] as the name.
pub fn read_game_component(name: &str, text: &str) -> Result<Box<dyn Reflect>, String> {
    let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    let kind = types.components.iter().find(|kind| kind.name == name).ok_or_else(|| format!("this program has no game component {name}"))?;
    (kind.load)(text, &types.registry).map(|loaded| loaded.value)
}

/// A game component's text as a level writes it (Bevy's `TypedReflectSerializer`), for
/// `value` of one of the game's component types, as [`read_game_component`] and
/// [`default_game_component`] give it. Its `Entity` fields as Bevy writes them, for
/// the program's own use (Properties, undo within the open level); a
/// [`missing_object`] as its name. Unreal: `FProperty::ExportText_Direct`.
pub fn write_game_component(value: &dyn PartialReflect) -> Result<String, String> {
    let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    ron::to_string(&TypedReflectSerializer::with_processor(value, &types.registry, &WriteNames(None))).map_err(|why| why.to_string())
}

/// Objects spawned together from code (a prefab's copy: `made`, each with its data): an
/// `Entity` field of one, or of one of its components, naming another of them by name is that one, not an object of
/// the same name elsewhere (the level's, another copy); other names as the level finds
/// them. As `actor::object_ref::link_within` for class fields. Bevy: a scene instance's
/// entities mapped among themselves.
pub(crate) fn find_objects_within(world: &mut World, made: &[(Entity, &crate::level::LevelObjectData)]) {
    for &(entity, data) in made {
        // The object's own, then its components' (each on its own entity).
        let mut own = vec![(entity, &data.game_components)];
        if data.components.iter().any(|component| !component.game_components.is_empty()) {
            let parts = crate::level::components::component_entities(world, entity);
            let named = |name: &str| parts.iter().copied().find(|part| world.get::<crate::level::ObjectComponent>(*part).is_some_and(|c| c.name == name));
            own.extend(data.components.iter().filter_map(|component| Some((named(&component.name)?, &component.game_components))));
        }
        for (entity, texts) in own {
            find_objects_named_within(world, entity, texts, made);
        }
    }
}

/// [`find_objects_within`] for one entity of them, the object or one of its components,
/// with the game components `texts` its data gives it.
fn find_objects_named_within(world: &mut World, entity: Entity, texts: &BTreeMap<String, String>, made: &[(Entity, &crate::level::LevelObjectData)]) {
    if texts.is_empty() {
        return;
    }
    let mut values = Vec::new();
    {
        let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        for kind in &types.components {
            let Some(text) = texts.get(kind.name) else { continue };
            let Ok(Loaded { mut value, names_objects: true, .. }) = (kind.load)(text, &types.registry) else { continue };
            let mut within = false;
            object_names::for_each_entity(value.as_partial_reflect_mut(), &mut |held| {
                let Some(name) = missing_object_name(*held) else { return };
                if let Some(&(own, _)) = made.iter().find(|(_, other)| other.name == name) {
                    *held = own;
                    within = true;
                }
            });
            if within {
                values.push((kind.apply, value));
            }
        }
    }
    if values.is_empty() {
        return;
    }
    let Ok(mut object) = world.get_entity_mut(entity) else { return };
    for (apply, value) in values {
        apply(&mut object, value);
    }
    // The names of objects not among them, as the level has them.
    object_names::find_objects(world, entity);
}

/// Sets each `Entity` of the game components `entity` has that `map` gives another
/// for. Bevy: `MapEntities::map_entities`, with `map` as its `EntityMapper`.
fn map_game_component_entities(world: &mut World, entity: Entity, map: &mut dyn FnMut(Entity) -> Option<Entity>) {
    let Ok(mut entity) = world.get_entity_mut(entity) else { return };
    let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    for kind in &types.components {
        (kind.entities)(&mut entity, map);
    }
}

/// Sets `target` to `value` as Bevy's `try_apply` does, but whole: a list (`Vec`) ends
/// up as long as `value`'s and a map (`HashMap`) or set (`HashSet`) with only `value`'s
/// keys, also inside a struct, a tuple, an array, a list or an enum's variant (an
/// `Option`): Bevy 0.16's `try_apply` only overwrites items and adds more, never takes
/// any away. What `value` hasn't (a struct's `#[reflect(ignore)]` fields, fields it
/// leaves out) is kept; an enum set to another variant is that variant as `value` has
/// it. Unreal: `FProperty::CopyCompleteValue`.
pub fn apply_whole(target: &mut dyn PartialReflect, value: &dyn PartialReflect) -> Result<(), ApplyError> {
    match (target.reflect_kind(), value.reflect_ref()) {
        (ReflectKind::Struct, ReflectRef::Struct(from)) => {
            let ReflectMut::Struct(target) = target.reflect_mut() else { unreachable!("a struct") };
            for (i, field) in from.iter_fields().enumerate() {
                if let Some(own) = from.name_at(i).and_then(|name| target.field_mut(name)) {
                    apply_whole(own, field)?;
                }
            }
            Ok(())
        }
        (ReflectKind::TupleStruct, ReflectRef::TupleStruct(from)) => {
            let ReflectMut::TupleStruct(target) = target.reflect_mut() else { unreachable!("a tuple struct") };
            for (i, field) in from.iter_fields().enumerate() {
                if let Some(own) = target.field_mut(i) {
                    apply_whole(own, field)?;
                }
            }
            Ok(())
        }
        (ReflectKind::Tuple, ReflectRef::Tuple(from)) => {
            let ReflectMut::Tuple(target) = target.reflect_mut() else { unreachable!("a tuple") };
            for (i, field) in from.iter_fields().enumerate() {
                if let Some(own) = target.field_mut(i) {
                    apply_whole(own, field)?;
                }
            }
            Ok(())
        }
        (ReflectKind::Array, ReflectRef::Array(from)) => {
            let ReflectMut::Array(target) = target.reflect_mut() else { unreachable!("an array") };
            for (i, item) in from.iter().enumerate() {
                if let Some(own) = target.get_mut(i) {
                    apply_whole(own, item)?;
                }
            }
            Ok(())
        }
        (ReflectKind::List, ReflectRef::List(from)) => {
            let ReflectMut::List(target) = target.reflect_mut() else { unreachable!("a list") };
            while target.len() > from.len() {
                target.pop();
            }
            for (i, item) in from.iter().enumerate() {
                match target.get_mut(i) {
                    Some(own) => apply_whole(own, item)?,
                    // Of its own type where it can be: a dynamic copy goes into a list
                    // that's itself dynamic as it is (a `Vec3` in it a dynamic struct).
                    None => target.push(item.reflect_clone().map(|clone| clone.into_partial_reflect()).unwrap_or_else(|_| item.to_dynamic())),
                }
            }
            Ok(())
        }
        (ReflectKind::Map, ReflectRef::Map(from)) => {
            let ReflectMut::Map(target) = target.reflect_mut() else { unreachable!("a map") };
            let gone: Vec<Box<dyn PartialReflect>> = target.iter().filter(|(key, _)| from.get(*key).is_none()).map(|(key, _)| key.to_dynamic()).collect();
            for key in gone {
                target.remove(key.as_ref());
            }
            for (key, item) in from.iter() {
                match target.get_mut(key) {
                    Some(own) => apply_whole(own, item)?,
                    None => drop(target.insert_boxed(key.to_dynamic(), item.to_dynamic())),
                }
            }
            Ok(())
        }
        (ReflectKind::Set, ReflectRef::Set(from)) => {
            let ReflectMut::Set(target) = target.reflect_mut() else { unreachable!("a set") };
            let gone: Vec<Box<dyn PartialReflect>> = target.iter().filter(|item| !from.contains(*item)).map(|item| item.to_dynamic()).collect();
            for item in gone {
                target.remove(item.as_ref());
            }
            for item in from.iter() {
                if !target.contains(item) {
                    target.insert_boxed(item.to_dynamic());
                }
            }
            Ok(())
        }
        // The same variant: its fields set whole. Another: as `try_apply` makes it.
        (ReflectKind::Enum, ReflectRef::Enum(from)) => {
            let ReflectMut::Enum(target) = target.reflect_mut() else { unreachable!("an enum") };
            if target.variant_name() != from.variant_name() {
                return target.try_apply(value);
            }
            for (i, field) in from.iter_fields().enumerate() {
                let own = match field.name() {
                    Some(name) => target.field_mut(name),
                    None => target.field_at_mut(i),
                };
                if let Some(own) = own {
                    apply_whole(own, field.value())?;
                }
            }
            Ok(())
        }
        _ => target.try_apply(value),
    }
}

/// The game components a level named that this program doesn't have, by name, as the
/// level wrote them: written back as they were, so saving loses none.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(crate) struct UnknownGameComponents(BTreeMap<String, String>);

/// The game components `entity` has, each as the level writes it, by name; with those
/// of the level this program doesn't have, as they were read. Their `Entity` fields by
/// their objects' `names`, or without them as Bevy writes an `Entity`. For
/// [`crate::level::object_data`].
pub(crate) fn game_components_of(entity: EntityRef, names: Option<&ObjectNames>) -> BTreeMap<String, String> {
    let mut saved = entity.get::<UnknownGameComponents>().map(|unknown| unknown.0.clone()).unwrap_or_default();
    let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    for kind in &types.components {
        match (kind.save)(entity, &types.registry, names) {
            Some(Ok(text)) => {
                saved.insert(kind.name.to_owned(), text);
            }
            Some(Err(why)) => bevy::log::warn_once!("{} on {} can't be saved with the level: {why}", kind.name, entity.id()),
            None => {}
        }
    }
    saved
}

/// The game components `texts` (by name, as a level keeps them) with their `Entity`
/// fields written by their objects' `names`, as [`game_components_of`] writes an
/// entity's: for those a level's object keeps on its components, which aren't read from
/// their entities. One this program doesn't have, or can't read, stays as it is.
pub(crate) fn named_game_components(texts: &BTreeMap<String, String>, names: &ObjectNames) -> BTreeMap<String, String> {
    let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    let named = |name: &str, text: &str| {
        let kind = types.components.iter().find(|kind| kind.name == name)?;
        let loaded = (kind.load)(text, &types.registry).ok()?;
        let names = WriteNames(Some(names));
        ron::to_string(&TypedReflectSerializer::with_processor(loaded.value.as_partial_reflect(), &types.registry, &names)).ok()
    };
    texts.iter().map(|(name, text)| (name.clone(), named(name, text).unwrap_or_else(|| text.clone()))).collect()
}

/// Gives `entity` the game components `saved` has, read from their text, and takes
/// off those it doesn't; those it has are made anew, their `#[reflect(ignore)]` fields
/// their default. For [`crate::level::spawn_object`] and Stop.
pub(crate) fn set_game_components(world: &mut World, entity: Entity, saved: &BTreeMap<String, String>) {
    put_game_components(world, entity, saved, false);
}

/// [`set_game_components`], but those `entity` has keep their `#[reflect(ignore)]`
/// fields, only the saved ones set: an object changed in Properties or by undo, while
/// playing too (a swing's place shut stays). For [`crate::level::apply_object`].
pub(crate) fn change_game_components(world: &mut World, entity: Entity, saved: &BTreeMap<String, String>) {
    put_game_components(world, entity, saved, true);
}

fn put_game_components(world: &mut World, entity: Entity, saved: &BTreeMap<String, String>, in_place: bool) {
    let Ok(mut entity) = world.get_entity_mut(entity) else { return };
    let name = name_of(&entity);
    // Read with the types locked, put on the entity after: what that sets off may read
    // the level's objects again.
    let mut unknown = saved.clone();
    let mut changes = Vec::new();
    let mut names_objects = false;
    {
        let types = GAME_TYPES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        for kind in &types.components {
            let Some(text) = unknown.remove(kind.name) else {
                changes.push(Change::Remove(kind.remove));
                continue;
            };
            match (kind.load)(&text, &types.registry) {
                Ok(Loaded { value, dropped, names_objects: names }) => {
                    if !dropped.is_empty() {
                        warn!("{} on {name} no longer has {}: the rest of it is kept", kind.name, dropped.join(", "));
                    }
                    names_objects |= names;
                    changes.push(Change::Insert(if in_place { kind.apply } else { kind.insert }, value));
                }
                Err(why) => {
                    error!("{} on {name} can't be read: {why}; kept as it was written", kind.name);
                    unknown.insert(kind.name.to_owned(), text);
                }
            }
        }
        let not_here: Vec<&str> =
            unknown.keys().map(String::as_str).filter(|unknown| !types.components.iter().any(|kind| kind.name == *unknown)).collect();
        let known_before = entity.get::<UnknownGameComponents>().is_some_and(|before| before.0 == unknown);
        if !not_here.is_empty() && !known_before {
            warn!("{name} has {NOT_IN_THIS_PROGRAM} ({}): kept as written", not_here.join(", "));
        }
    }
    for change in changes {
        match change {
            Change::Remove(remove) => remove(&mut entity),
            Change::Insert(insert, value) => insert(&mut entity, value),
        }
    }
    if unknown.is_empty() {
        entity.remove::<UnknownGameComponents>();
    } else {
        entity.insert(UnknownGameComponents(unknown));
    }
    // The objects its `Entity` fields name by name, those there are now; it waits for
    // the others (`object_names::object_came`).
    let id = entity.id();
    if names_objects {
        object_names::find_objects(world, id);
    } else if entity.contains::<object_names::WaitsForObjects>() {
        entity.remove::<object_names::WaitsForObjects>();
    }
}

/// What [`set_game_components`] does to an entity once the text is read.
enum Change {
    Remove(fn(&mut EntityWorldMut)),
    Insert(fn(&mut EntityWorldMut, Box<dyn Reflect>), Box<dyn Reflect>),
}

fn name_of(entity: &EntityWorldMut) -> String {
    entity.get::<Name>().map_or_else(|| entity.id().to_string(), |name| name.as_str().to_owned())
}

fn save_component<T: Component + Reflect>(entity: EntityRef, registry: &TypeRegistry, names: Option<&ObjectNames>) -> Option<Result<String, String>> {
    let component = entity.get::<T>()?;
    let names = WriteNames(names);
    let writer = TypedReflectSerializer::with_processor(component.as_partial_reflect(), registry, &names);
    Some(ron::to_string(&writer).map_err(|why| why.to_string()))
}

/// Reads `T` from `text`: what the text leaves out is `T`'s default. Gives the names of
/// fields the text has that `T` no longer does, left out (as a class's fields are after
/// a reload, `ActorClass::fit`). An `Entity` written by name is its [`missing_object`].
fn load_component<T>(text: &str, registry: &TypeRegistry) -> Result<Loaded, String>
where
    T: Component + Reflect + Typed + Default,
{
    let mut value = T::default();
    let mut reader = ron::Deserializer::from_str(text).map_err(|why| why.to_string())?;
    let mut names = ReadNames::default();
    let dropped = match T::type_info() {
        TypeInfo::Struct(info) => {
            let (fields, dropped) = StructSeed { info, registry, names: &mut names }.deserialize(&mut reader).map_err(|why| why.to_string())?;
            apply_whole(&mut value, &fields).map_err(|why| why.to_string())?;
            dropped
        }
        _ => {
            let registration = registry.get(TypeId::of::<T>()).ok_or_else(|| format!("{} isn't registered", T::type_info().type_path()))?;
            let read = TypedReflectDeserializer::with_processor(registration, registry, &mut names).deserialize(&mut reader).map_err(|why| why.to_string())?;
            apply_whole(&mut value, read.as_ref()).map_err(|why| why.to_string())?;
            Vec::new()
        }
    };
    reader.end().map_err(|why| why.to_string())?;
    Ok(Loaded { value: Box::new(value), dropped, names_objects: names.missing })
}

/// Reads a struct's fields as Bevy's reflection does (`TypedReflectDeserializer`),
/// but steps over a field the struct no longer has instead of failing, giving its name.
struct StructSeed<'a> {
    info: &'static StructInfo,
    registry: &'a TypeRegistry,
    names: &'a mut ReadNames,
}

impl<'de> DeserializeSeed<'de> for StructSeed<'_> {
    type Value = (DynamicStruct, Vec<String>);

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        let name = self.info.type_path_table().ident().unwrap_or_default();
        deserializer.deserialize_struct(name, self.info.field_names(), self)
    }
}

impl<'de> Visitor<'de> for StructSeed<'_> {
    type Value = (DynamicStruct, Vec<String>);

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "the fields of {}", self.info.type_path())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = DynamicStruct::default();
        let mut dropped = Vec::new();
        while let Some(FieldName(name)) = map.next_key()? {
            let Some(field) = self.info.field(&name) else {
                map.next_value::<IgnoredAny>()?;
                dropped.push(name);
                continue;
            };
            let Some(registration) = self.registry.get(field.type_id()) else {
                return Err(serde::de::Error::custom(format!("{} isn't registered (`register_type`)", field.type_path())));
            };
            let value = map.next_value_seed(TypedReflectDeserializer::with_processor(registration, self.registry, &mut *self.names))?;
            fields.insert_boxed(&name, value);
        }
        Ok((fields, dropped))
    }
}

/// A field's name, read as an identifier (`open: true`), as serde's derive reads one.
struct FieldName(String);

impl<'de> serde::Deserialize<'de> for FieldName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Name;
        impl Visitor<'_> for Name {
            type Value = FieldName;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a field's name")
            }
            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<FieldName, E> {
                Ok(FieldName(name.to_owned()))
            }
        }
        deserializer.deserialize_identifier(Name)
    }
}

/// A game resource as play found it, for Stop.
#[derive(Resource)]
struct AsPlayFoundIt<T>(Option<T>);

fn keep_resource<T: Resource + FromReflect>(world: &mut World) {
    let kept = world.get_resource::<T>().and_then(|resource| T::from_reflect(resource.as_partial_reflect()));
    world.insert_resource(AsPlayFoundIt(kept));
}

fn put_back_resource<T: Resource + FromReflect>(world: &mut World) {
    let Some(AsPlayFoundIt(kept)) = world.remove_resource::<AsPlayFoundIt<T>>() else { return };
    match kept {
        Some(resource) => world.insert_resource(resource),
        None => {
            world.remove_resource::<T>();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;
    use crate::{
        level::{object_data, spawn_object, LevelObjectData, ObjectKind},
        testing::{stop, test_app},
    };

    /// What a game would write: saved values, and one only for play.
    #[derive(Component, Reflect, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Hatch {
        open: bool,
        angle: f32,
        label: String,
        style: HatchStyle,
        marks: Vec<f32>,
        #[reflect(ignore)]
        swung: f32,
    }

    impl Default for Hatch {
        fn default() -> Self {
            Self { open: false, angle: 90.0, label: String::new(), style: HatchStyle::Swing, marks: vec![1.0, 2.0], swung: 0.0 }
        }
    }

    #[derive(Reflect, Clone, Copy, Debug, PartialEq)]
    enum HatchStyle {
        Swing,
        Slide { metres: f32 },
    }

    /// A marker as game code adds one while playing.
    #[derive(Component, Reflect, Default, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Opening;

    /// One that isn't a struct with named fields.
    #[derive(Component, Reflect, Default, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Charge(f32);

    #[derive(Resource, Reflect, Default, Debug, PartialEq)]
    #[reflect(Resource, Default)]
    struct Score(u32);

    fn game(app: &mut App) {
        app.register_game_component::<Hatch>()
            .register_game_component::<Opening>()
            .register_game_component::<Charge>()
            .init_game_resource::<Score>();
    }

    fn hatch_object(text: &str) -> LevelObjectData {
        let mut data = LevelObjectData::new("Hatch", Transform::IDENTITY, ObjectKind::Empty);
        data.game_components.insert("Hatch".into(), text.into());
        data
    }

    /// A level's object with a game component: the component as the level wrote it,
    /// written back the same, also through the level's own file text (an enum's
    /// variant and a text with quotes in it kept).
    #[test]
    fn a_game_component_is_read_from_the_level_and_written_back() {
        let mut app = test_app(60.0);
        game(&mut app);
        let written = r#"(open: true, angle: 45.0, label: "The \"red\" hatch", style: Slide(metres: 1.5))"#;
        let mut data = hatch_object(written);
        data.game_components.insert("Charge".into(), "(0.25)".into());
        let data: LevelObjectData = ron::from_str(&ron::to_string(&data).unwrap()).unwrap();
        let hatch = spawn_object(app.world_mut(), &data);
        let wanted = Hatch { open: true, angle: 45.0, label: "The \"red\" hatch".into(), style: HatchStyle::Slide { metres: 1.5 }, ..default() };
        assert_eq!(app.world().get::<Hatch>(hatch), Some(&wanted));
        assert_eq!(app.world().get::<Charge>(hatch), Some(&Charge(0.25)));
        // Written back as Bevy's reflection writes it; read again, the same.
        let saved = object_data(app.world().entity(hatch)).unwrap();
        let saved: LevelObjectData = ron::from_str(&ron::to_string(&saved).unwrap()).unwrap();
        let again = spawn_object(app.world_mut(), &saved);
        assert_eq!(app.world().get::<Hatch>(again), Some(&wanted));
        assert_eq!(app.world().get::<Charge>(again), Some(&Charge(0.25)));
        assert_eq!(object_data(app.world().entity(again)).unwrap().game_components, saved.game_components);
    }

    /// A field the level leaves out is the component's default; one the component no
    /// longer has is left out, the rest read; a component this program doesn't have is
    /// kept as written, and so is one that can't be read.
    #[test]
    fn what_a_level_has_that_the_game_doesnt_is_kept_or_left_out() {
        let mut app = test_app(60.0);
        game(&mut app);
        let mut data = hatch_object("(angle: 30.0, hinge: 2.0)");
        data.game_components.insert("NotInThisGame".into(), "(speed: Fast)".into());
        let hatch = spawn_object(app.world_mut(), &data);
        assert_eq!(app.world().get::<Hatch>(hatch), Some(&Hatch { angle: 30.0, ..default() }));
        let saved = object_data(app.world().entity(hatch)).unwrap().game_components;
        assert_eq!(saved["NotInThisGame"], "(speed: Fast)");
        assert!(saved["Hatch"].contains("angle:30.0") || saved["Hatch"].contains("angle: 30.0"), "{saved:?}");
        assert!(!saved["Hatch"].contains("hinge"), "{saved:?}");

        let broken = spawn_object(app.world_mut(), &hatch_object("(angle: \"wide\")"));
        assert_eq!(app.world().get::<Hatch>(broken), None);
        assert_eq!(object_data(app.world().entity(broken)).unwrap().game_components["Hatch"], "(angle: \"wide\")");
    }

    /// What an editor reads and writes a game component with: the game's components by
    /// name, one's default, its text read (left out fields its default) and written as the
    /// level writes it; a component this program doesn't have isn't read.
    #[test]
    fn an_editor_reads_and_writes_game_components_as_levels_do() {
        let mut app = test_app(60.0);
        game(&mut app);
        let names = game_component_names();
        assert!(["Hatch", "Opening", "Charge"].iter().all(|name| names.contains(name)), "{names:?}");
        let usual = default_game_component("Hatch").unwrap();
        assert_eq!(usual.downcast_ref::<Hatch>(), Some(&Hatch::default()));
        let read = read_game_component("Hatch", "(open: true, style: Slide(metres: 2.0))").unwrap();
        let wanted = Hatch { open: true, style: HatchStyle::Slide { metres: 2.0 }, ..default() };
        assert_eq!(read.downcast_ref::<Hatch>(), Some(&wanted));
        let text = write_game_component(read.as_partial_reflect()).unwrap();
        let hatch = spawn_object(app.world_mut(), &hatch_object(&text));
        assert_eq!(app.world().get::<Hatch>(hatch), Some(&wanted));
        assert_eq!(object_data(app.world().entity(hatch)).unwrap().game_components["Hatch"], text, "written as the level writes it");
        assert!(default_game_component("NotInThisGame").is_none());
        assert!(read_game_component("NotInThisGame", "()").is_err());
        assert!(read_game_component("Hatch", "(angle: \"wide\")").is_err());
        // A list shorter than its default's is read as it's written.
        for (text, marks) in [("(marks: [])", vec![]), ("(marks: [3.0])", vec![3.0]), ("(marks: [3.0, 4.0, 5.0])", vec![3.0, 4.0, 5.0])] {
            let read = read_game_component("Hatch", text).unwrap();
            assert_eq!(read.downcast_ref::<Hatch>().unwrap().marks, marks, "{text}");
        }
    }

    /// The names of the game's components an object has, as an object picker taking only
    /// objects with one chooses by; none for an object without any.
    #[test]
    fn the_names_of_an_objects_game_components() {
        let mut app = test_app(60.0);
        game(&mut app);
        let mut data = hatch_object("()");
        data.game_components.insert("Charge".into(), "(0.5)".into());
        let hatch = spawn_object(app.world_mut(), &data);
        let plain = spawn_object(app.world_mut(), &LevelObjectData::new("Plain", Transform::IDENTITY, ObjectKind::Empty));
        assert_eq!(game_component_names_of(app.world().entity(hatch)), ["Hatch", "Charge"], "in the order registered");
        assert!(game_component_names_of(app.world().entity(plain)).is_empty());
        app.world_mut().entity_mut(plain).insert(Opening);
        assert_eq!(game_component_names_of(app.world().entity(plain)), ["Opening"], "one added in code too");
    }

    /// A level object changed as Properties and undo change it (`apply_object`) keeps
    /// what's only for play in the components it has, while playing too; only the saved
    /// fields change.
    #[test]
    fn a_change_to_an_object_keeps_its_components_play_fields() {
        let mut app = test_app(60.0);
        game(&mut app);
        let data = hatch_object("(angle: 60.0, marks: [1.0, 2.0, 3.0])");
        let hatch = spawn_object(app.world_mut(), &data);
        app.world_mut().get_mut::<Hatch>(hatch).unwrap().swung = 20.0;
        let changed = hatch_object("(angle: 30.0, marks: [4.0])");
        crate::level::apply_object(app.world_mut(), hatch, &changed);
        assert_eq!(app.world().get::<Hatch>(hatch), Some(&Hatch { angle: 30.0, marks: vec![4.0], swung: 20.0, ..default() }), "the list shortened");
        crate::level::apply_object(app.world_mut(), hatch, &data);
        assert_eq!(app.world().get::<Hatch>(hatch), Some(&Hatch { angle: 60.0, marks: vec![1.0, 2.0, 3.0], swung: 20.0, ..default() }), "and longer again");
        crate::level::apply_object(app.world_mut(), hatch, &LevelObjectData::new("Hatch", Transform::IDENTITY, ObjectKind::Empty));
        assert_eq!(app.world().get::<Hatch>(hatch), None, "taken off");
    }

    /// A game component on one of an object's components (a light): on that component's
    /// entity as the level is read, saved with it, changed in place (what's only for play
    /// kept), put back by Stop as play found it, and taken off with it gone from the data.
    #[test]
    fn a_game_component_on_an_objects_component_is_kept_as_an_objects() {
        use crate::level::{apply_object, components::component_entities};
        let mut app = test_app(60.0);
        game(&mut app);
        let mut lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
        lamp.add_component("Point Light");
        lamp.components[0].game_components.insert("Hatch".into(), "(angle: 30.0)".into());
        let object = spawn_object(app.world_mut(), &lamp);
        let light = component_entities(app.world(), object)[0];
        assert_eq!(app.world().get::<Hatch>(light), Some(&Hatch { angle: 30.0, ..default() }));
        assert!(app.world().get::<Hatch>(object).is_none(), "not on the object");
        let saved = object_data(app.world().entity(object)).unwrap();
        assert_eq!(saved.components[0].game_components, lamp.components[0].game_components);
        assert!(saved.game_components.is_empty());
        let text = ron::to_string(&saved).unwrap();
        assert!(text.contains("game_components"), "{text}");
        assert_eq!(ron::from_str::<LevelObjectData>(&text).unwrap(), saved, "read back the same");
        let mut plain = LevelObjectData::new("Plain", Transform::IDENTITY, ObjectKind::Empty);
        plain.add_component("Sound");
        assert!(!ron::to_string(&plain).unwrap().contains("game_components"), "not written when it has none");

        // Changed as Properties changes it: the same entity, its play field kept.
        app.world_mut().get_mut::<Hatch>(light).unwrap().swung = 5.0;
        let mut changed = lamp.clone();
        changed.components[0].game_components.insert("Hatch".into(), "(angle: 60.0)".into());
        changed.components[0].game_components.insert("Charge".into(), "(0.5)".into());
        assert!(apply_object(app.world_mut(), object, &changed));
        assert_eq!(component_entities(app.world(), object), [light], "changed in place");
        assert_eq!(app.world().get::<Hatch>(light), Some(&Hatch { angle: 60.0, swung: 5.0, ..default() }));
        assert_eq!(app.world().get::<Charge>(light), Some(&Charge(0.5)));

        // Play changes it, takes one off and adds another: Stop puts it back.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        app.world_mut().get_mut::<Hatch>(light).unwrap().angle = 10.0;
        app.world_mut().entity_mut(light).remove::<Charge>().insert(Opening);
        app.update();
        stop(&mut app);
        let world = app.world();
        assert_eq!(world.get::<Hatch>(light), Some(&Hatch { angle: 60.0, ..default() }), "its play field its default again");
        assert_eq!(world.get::<Charge>(light), Some(&Charge(0.5)));
        assert!(!world.entity(light).contains::<Opening>());

        assert!(apply_object(app.world_mut(), object, &lamp));
        assert!(app.world().get::<Charge>(light).is_none(), "taken off");
    }

    /// A list ends as long as the value set, also in a struct inside a list; what the
    /// value hasn't is kept.
    #[test]
    fn apply_whole_shortens_lists_where_try_apply_wouldnt() {
        #[derive(Reflect, Default, Debug, PartialEq)]
        struct Row {
            cells: Vec<u32>,
        }
        let mut rows = vec![Row { cells: vec![1, 2, 3] }, Row { cells: vec![4] }];
        let value = vec![Row { cells: vec![7] }];
        apply_whole(&mut rows, &value).unwrap();
        assert_eq!(rows, value);
        // Longer again, and into a dynamic list: the items added are of their own type.
        let longer = vec![Row { cells: vec![] }, Row { cells: vec![8, 9] }];
        apply_whole(&mut rows, &longer).unwrap();
        assert_eq!(rows, longer);
        let mut dynamic = bevy::reflect::DynamicList::default();
        apply_whole(&mut dynamic, &longer).unwrap();
        assert!(bevy::reflect::List::get(&dynamic, 1).and_then(|item| item.try_downcast_ref::<Row>()) == Some(&longer[1]), "{dynamic:?}");
        let mut hatch = Hatch { swung: 5.0, ..default() };
        apply_whole(&mut hatch, &Hatch { marks: vec![], ..default() }).unwrap();
        assert_eq!(hatch, Hatch { marks: vec![], swung: 5.0, ..default() }, "ignored fields kept");
    }

    /// A list inside an enum's variant (an `Option`) or a tuple, and a map or set, end
    /// as the value set: shorter, without the keys it hasn't; another variant is that one.
    #[test]
    fn apply_whole_sets_enums_tuples_maps_and_sets_whole() {
        #[derive(Reflect, Debug, PartialEq)]
        enum Shape {
            Dots(Vec<u32>),
            Path { points: Vec<u32>, closed: bool },
        }
        let mut shape = Shape::Path { points: vec![1, 2, 3], closed: true };
        apply_whole(&mut shape, &Shape::Path { points: vec![4], closed: false }).unwrap();
        assert_eq!(shape, Shape::Path { points: vec![4], closed: false });
        apply_whole(&mut shape, &Shape::Dots(vec![5, 6])).unwrap();
        assert_eq!(shape, Shape::Dots(vec![5, 6]), "another variant");
        apply_whole(&mut shape, &Shape::Dots(vec![])).unwrap();
        assert_eq!(shape, Shape::Dots(vec![]));

        let mut maybe = Some(vec![1.0_f32, 2.0]);
        apply_whole(&mut maybe, &Some(vec![3.0_f32])).unwrap();
        assert_eq!(maybe, Some(vec![3.0]));
        apply_whole(&mut maybe, &None::<Vec<f32>>).unwrap();
        assert_eq!(maybe, None);

        let mut pair = (vec![1_u8, 2], [vec![3_u8, 4]]);
        apply_whole(&mut pair, &(vec![9_u8], [Vec::<u8>::new()])).unwrap();
        assert_eq!(pair, (vec![9], [vec![]]));

        let mut map: std::collections::HashMap<String, Vec<u8>> = [("a".into(), vec![1, 2]), ("b".into(), vec![3])].into_iter().collect();
        let to: std::collections::HashMap<String, Vec<u8>> = [("a".into(), vec![7]), ("c".into(), vec![])].into_iter().collect();
        apply_whole(&mut map, &to).unwrap();
        assert_eq!(map, to, "b taken away, a shortened, c added");

        let mut set: std::collections::HashSet<u32> = [1, 2, 3].into_iter().collect();
        let to: std::collections::HashSet<u32> = [2, 4].into_iter().collect();
        apply_whole(&mut set, &to).unwrap();
        assert_eq!(set, to);
    }

    /// Lists of vectors, colours and enums end as long as the value set, shorter or
    /// longer, an enum item another variant where the value's is; also from a dynamic
    /// value (as pasted text is read), the items added of their own type.
    #[test]
    fn apply_whole_sets_lists_of_vectors_colours_and_enums() {
        #[derive(Reflect, Debug, PartialEq, Clone)]
        enum Step {
            On,
            Dim { share: f32 },
        }
        #[derive(Reflect, Debug, PartialEq, Clone, Default)]
        struct Steps {
            at: Vec<Vec3>,
            tints: Vec<Color>,
            steps: Vec<Step>,
        }
        let mut steps = Steps { at: vec![Vec3::X, Vec3::Y], tints: vec![Color::WHITE, Color::BLACK], steps: vec![Step::On, Step::On, Step::On] };
        let shorter = Steps { at: vec![Vec3::Z], tints: vec![Color::srgb(1.0, 0.0, 0.0)], steps: vec![Step::Dim { share: 0.5 }] };
        apply_whole(&mut steps, &shorter).unwrap();
        assert_eq!(steps, shorter);
        let longer = Steps { at: vec![Vec3::ONE; 3], tints: vec![LinearRgba::RED.into(); 2], steps: vec![Step::On, Step::Dim { share: 0.25 }] };
        apply_whole(&mut steps, &longer).unwrap();
        assert_eq!(steps, longer);
        let mut again = shorter.clone();
        apply_whole(&mut again, longer.to_dynamic().as_ref()).unwrap();
        assert_eq!(again, longer, "from a dynamic value");
    }

    /// A `BTreeMap` of vectors or enums ends with only the value's keys, each value set
    /// whole (an enum another variant), also from a dynamic value (as a pasted map is
    /// read), the entries added of their own types.
    #[test]
    fn apply_whole_sets_btree_maps_of_vectors_and_enums() {
        #[derive(Reflect, Debug, PartialEq, Clone)]
        enum Step {
            On,
            Dim { share: f32 },
        }
        #[derive(Reflect, Debug, PartialEq, Clone, Default)]
        struct Moods {
            at: BTreeMap<u8, Vec3>,
            moods: BTreeMap<String, Step>,
        }
        let mut moods = Moods { at: BTreeMap::from([(1, Vec3::X), (2, Vec3::Y)]), moods: BTreeMap::from([("Calm".into(), Step::On), ("Dark".into(), Step::On)]) };
        let to = Moods { at: BTreeMap::from([(2, Vec3::Z), (3, Vec3::ONE)]), moods: BTreeMap::from([("Calm".into(), Step::Dim { share: 0.5 })]) };
        apply_whole(&mut moods, &to).unwrap();
        assert_eq!(moods, to, "1 and Dark taken away, 2 and Calm set, 3 added");
        let mut again = Moods::default();
        apply_whole(&mut again, to.to_dynamic().as_ref()).unwrap();
        assert_eq!(again, to, "from a dynamic value");
    }

    /// The types only a `BTreeMap` of a game component holds (which Bevy 0.16 doesn't
    /// register with it) are taken from the app's own registry, so its levels' values are
    /// read; those the app hasn't got either are named.
    #[test]
    fn a_maps_keys_and_values_are_registered_from_the_apps_types() {
        #[derive(Reflect, Debug, PartialEq, Clone, Default)]
        #[reflect(Default)]
        struct Shelf {
            at: Vec3,
        }
        #[derive(Reflect, Debug, PartialEq, Clone, Copy, Eq, PartialOrd, Ord, Default)]
        #[reflect(Default)]
        enum Mood {
            #[default]
            Calm,
        }
        #[derive(Component, Reflect, Debug, PartialEq, Clone, Default)]
        #[reflect(Component, Default)]
        struct Larder {
            shelves: BTreeMap<String, Shelf>,
            moods: BTreeMap<Mood, u8>,
        }
        let (mut game, mut app) = (TypeRegistry::new(), TypeRegistry::new());
        game.register::<Larder>();
        let mut missing = take_registrations(&mut game, &app, Larder::type_info());
        missing.sort();
        assert!(missing.iter().any(|path| path.ends_with("Shelf")) && missing.iter().any(|path| path.ends_with("Mood")), "{missing:?}");
        app.register::<Shelf>();
        app.register::<Mood>();
        assert_eq!(take_registrations(&mut game, &app, Larder::type_info()), Vec::<&str>::new());
        assert!(game.contains(TypeId::of::<Shelf>()) && game.contains(TypeId::of::<Vec3>()) && game.contains(TypeId::of::<Mood>()));

        let mut bevy = App::new();
        bevy.register_type::<Shelf>().register_type::<Mood>().register_game_component::<Larder>();
        let larder = Larder { shelves: BTreeMap::from([("Top".into(), Shelf { at: Vec3::Y })]), moods: BTreeMap::from([(Mood::Calm, 2)]) };
        let text = write_game_component(larder.as_partial_reflect()).unwrap();
        let read = read_game_component("Larder", &text).unwrap();
        assert_eq!(read.downcast_ref::<Larder>(), Some(&larder), "{text}");
    }

    /// An object without game components writes none (an older level's file reads and
    /// writes as before).
    #[test]
    fn an_object_without_game_components_writes_none() {
        let data = LevelObjectData::new("Plain", Transform::IDENTITY, ObjectKind::Empty);
        assert!(!ron::to_string(&data).unwrap().contains("game_components"));
        let old = ron::to_string(&data).unwrap();
        let read: LevelObjectData = ron::from_str(&old).unwrap();
        assert!(read.game_components.is_empty());
    }

    /// Stop puts back what play changed of game components: a value changed, one only
    /// for play (`#[reflect(ignore)]`), a component added and one taken off, on the
    /// level's objects; and a game resource. What game code spawned with
    /// `StateScoped(EngineMode::Playing)` goes.
    #[test]
    fn stop_puts_game_components_and_resources_back_as_play_found_them() {
        let mut app = test_app(60.0);
        game(&mut app);
        let hatch = spawn_object(app.world_mut(), &hatch_object("(angle: 60.0)"));
        let marked = spawn_object(app.world_mut(), &LevelObjectData::new("Marked", Transform::IDENTITY, ObjectKind::Empty));
        app.world_mut().entity_mut(marked).insert(Opening);
        app.world_mut().resource_mut::<Score>().0 = 3;
        app.update();

        {
            let mut playing = app.world_mut().get_mut::<Hatch>(hatch).unwrap();
            playing.open = true;
            playing.swung = 20.0;
        }
        app.world_mut().entity_mut(hatch).insert(Opening);
        app.world_mut().entity_mut(marked).remove::<Opening>();
        app.world_mut().resource_mut::<Score>().0 = 10;
        let spawned = app.world_mut().spawn(StateScoped(EngineMode::Playing)).id();
        app.update();

        stop(&mut app);
        let world = app.world();
        assert_eq!(world.get::<Hatch>(hatch), Some(&Hatch { angle: 60.0, ..default() }));
        assert!(!world.entity(hatch).contains::<Opening>());
        assert!(world.entity(marked).contains::<Opening>());
        assert_eq!(world.resource::<Score>().0, 3);
        assert!(world.get_entity(spawned).is_err());
    }

    /// What a game's own `OnEnter(EngineMode::Playing)` and `OnExit(EngineMode::Playing)`
    /// systems do to its components and resources is play's: Stop undoes it, back to the
    /// values set while editing.
    #[test]
    fn what_a_games_on_enter_and_on_exit_do_is_undone_by_stop() {
        let mut app = test_app(60.0);
        game(&mut app);
        let set = |angle: f32, score: u32| {
            move |mut hatches: Query<&mut Hatch>, mut kept: ResMut<Score>| {
                hatches.iter_mut().for_each(|mut hatch| hatch.angle = angle);
                kept.0 = score;
            }
        };
        app.add_systems(OnEnter(EngineMode::Playing), set(10.0, 100)).add_systems(OnExit(EngineMode::Playing), set(20.0, 200));
        let hatch = spawn_object(app.world_mut(), &hatch_object("(angle: 60.0)"));
        stop(&mut app);
        // Set while editing.
        app.world_mut().get_mut::<Hatch>(hatch).unwrap().angle = 45.0;
        app.world_mut().resource_mut::<Score>().0 = 7;

        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert_eq!((app.world().get::<Hatch>(hatch).unwrap().angle, app.world().resource::<Score>().0), (10.0, 100), "OnEnter ran");
        app.update();
        stop(&mut app);
        assert_eq!(app.world().get::<Hatch>(hatch), Some(&Hatch { angle: 45.0, ..default() }));
        assert_eq!(app.world().resource::<Score>().0, 7);
    }

    /// With no game components or resources registered, the level's objects are still
    /// remembered for Stop before any `OnEnter(EngineMode::Playing)` system: what one
    /// does to an object's place is undone, as with them.
    #[test]
    fn the_level_is_remembered_before_on_enter_without_game_registrations() {
        let mut app = test_app(60.0);
        app.add_systems(OnEnter(EngineMode::Playing), |mut places: Query<&mut Transform, With<crate::level::LevelObject>>| {
            places.iter_mut().for_each(|mut place| place.translation.y = 9.0);
        });
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Crate", Transform::IDENTITY, ObjectKind::Empty));
        stop(&mut app);
        app.world_mut().get_mut::<Transform>(object).unwrap().translation = Vec3::new(1.0, 2.0, 3.0);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert_eq!(app.world().get::<Transform>(object).unwrap().translation.y, 9.0, "OnEnter ran");
        app.update();
        stop(&mut app);
        assert_eq!(app.world().get::<Transform>(object).unwrap().translation, Vec3::new(1.0, 2.0, 3.0));
    }

    /// A game resource that play began without is gone again after Stop.
    #[test]
    fn a_game_resource_made_in_play_goes_on_stop() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin)).insert_state(EngineMode::Editing).init_game_resource::<Score>();
        build(&mut app);
        app.world_mut().remove_resource::<Score>();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        app.world_mut().insert_resource(Score(5));
        stop(&mut app);
        assert!(app.world().get_resource::<Score>().is_none());
    }
}
