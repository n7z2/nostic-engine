//! A game component's `Entity` fields: another object of the level, chosen in
//! Properties, saved in the level by that object's name and read back as the object.
//!
//! ```ignore
//! #[derive(Component, Reflect, Default)]
//! #[reflect(Component, Default)]
//! pub struct Lever {
//!     /// What it opens; none for nothing.
//!     pub opens: Option<Entity>,
//!     /// Lit while it's pulled.
//!     pub lamps: Vec<Entity>,
//! }
//! ```
//!
//! As Bevy's scenes do (`MapEntities`): the value always holds an `Entity`; saving maps
//! each to its object's name ([`ObjectNames`], built once from the level), and reading
//! maps the names back once there are objects of those names. A name the level hasn't
//! got an object of (yet: one spawned later, or renamed so later) is held as
//! [`missing_object`], an entity no object has, saved back as that name, and set to the
//! object when one of that name comes. In memory, where only the object itself is at
//! hand ([`crate::level::object_data`]), an `Entity` is written as Bevy writes it.
//! Unreal: a `TObjectPtr<AActor>` property, saved as the actor's path and fixed up as
//! the map loads; Unity: a serialized `GameObject` field.

use std::{
    any::TypeId,
    collections::BTreeMap,
    sync::{LazyLock, RwLock},
};

use bevy::{
    ecs::entity::EntityHashMap,
    prelude::*,
    reflect::{
        serde::{ReflectDeserializerProcessor, ReflectSerializerProcessor},
        PartialReflect, ReflectMut, TypeRegistration, TypeRegistry,
    },
};
use serde::{de::Visitor, Deserializer, Serializer};

use crate::level::{InLevel, LevelObject};

/// Each of a level's objects' name, by its entity: what a level writes for an `Entity`
/// field naming one. Made once for all the objects saved together ([`Self::of_level`]).
/// Bevy: the `EntityHashMap` a scene's entity mapper keeps.
#[derive(Clone, Debug, Default)]
pub struct ObjectNames(EntityHashMap<String>);

impl ObjectNames {
    /// The names of the objects of the open level (those it saves).
    pub fn of_level(world: &mut World) -> Self {
        let mut objects = world.query_filtered::<(Entity, &Name), InLevel>();
        Self(objects.iter(world).map(|(entity, name)| (entity, name.as_str().to_owned())).collect())
    }

    /// The name of the object `entity`, none for one that isn't a level object.
    pub fn name(&self, entity: Entity) -> Option<&str> {
        self.0.get(&entity).map(String::as_str)
    }
}

/// The names [`missing_object`] holds, the n-th one's entity n down from the top.
static MISSING: LazyLock<RwLock<Vec<String>>> = LazyLock::new(|| RwLock::new(Vec::new()));

/// The entity an `Entity` field holds for an object called `name` that the level hasn't
/// got (yet): no object's, the same one each time for that name, saved back as the name,
/// and set to the object once one of that name comes (it's spawned, or another is
/// renamed so). `Entity::PLACEHOLDER` (none) for "". Unreal: a soft object path not
/// loaded yet (`FSoftObjectPath`); Bevy's scenes: an entity not mapped yet.
pub fn missing_object(name: &str) -> Entity {
    if name.is_empty() {
        return Entity::PLACEHOLDER;
    }
    let mut names = MISSING.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    let at = names.iter().position(|known| known == name).unwrap_or_else(|| {
        names.push(name.to_owned());
        names.len() - 1
    });
    Entity::from_raw(u32::MAX - 1 - at as u32)
}

/// The name [`missing_object`] gave `entity` for, none for any other entity.
pub fn missing_object_name(entity: Entity) -> Option<String> {
    let at = (u32::MAX - 1).checked_sub(entity.index())? as usize;
    let names = MISSING.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    names.get(at).filter(|_| entity == Entity::from_raw(entity.index())).cloned()
}

/// Calls `visit` with each `Entity` of `value` (a game component, or any reflected
/// value): its fields, also inside structs, tuples, lists, arrays, maps' values and enum
/// variants (an `Option`), which it may change. A set's aren't (Bevy's sets can't be
/// changed in place), nor a map's keys. Bevy: `MapEntities::map_entities`.
pub(crate) fn for_each_entity(value: &mut dyn PartialReflect, visit: &mut dyn FnMut(&mut Entity)) {
    if let Some(entity) = value.try_downcast_mut::<Entity>() {
        visit(entity);
        return;
    }
    match value.reflect_mut() {
        ReflectMut::Struct(fields) => (0..fields.field_len()).for_each(|i| {
            if let Some(field) = fields.field_at_mut(i) {
                for_each_entity(field, visit);
            }
        }),
        ReflectMut::TupleStruct(fields) => (0..fields.field_len()).for_each(|i| {
            if let Some(field) = fields.field_mut(i) {
                for_each_entity(field, visit);
            }
        }),
        ReflectMut::Tuple(fields) => (0..fields.field_len()).for_each(|i| {
            if let Some(field) = fields.field_mut(i) {
                for_each_entity(field, visit);
            }
        }),
        ReflectMut::Enum(variant) => {
            // A struct variant's fields by name: Bevy 0.16's `DynamicEnum` finds only a
            // tuple variant's by place.
            for i in 0..variant.field_len() {
                let field = match variant.name_at(i).map(str::to_owned) {
                    Some(name) => variant.field_mut(&name),
                    None => variant.field_at_mut(i),
                };
                if let Some(field) = field {
                    for_each_entity(field, visit);
                }
            }
        }
        ReflectMut::List(items) => (0..items.len()).for_each(|i| {
            if let Some(item) = items.get_mut(i) {
                for_each_entity(item, visit);
            }
        }),
        ReflectMut::Array(items) => (0..items.len()).for_each(|i| {
            if let Some(item) = items.get_mut(i) {
                for_each_entity(item, visit);
            }
        }),
        ReflectMut::Map(items) => (0..items.len()).for_each(|i| {
            if let Some((_, item)) = items.get_at_mut(i) {
                for_each_entity(item, visit);
            }
        }),
        _ => {}
    }
}

/// Makes the game components `components` (by name, as a level writes them) name `to`
/// where they named an object `from` (`renamed` gives `to`, none to leave it), every
/// name at once: objects copied or placed together get new names, and what one of
/// them names of the others is that one's copy. A component this program doesn't have,
/// or can't read, stays as it is. Gives whether one changed. Unreal: the references
/// among duplicated actors pointed at their copies (`FObjectInstancingGraph`).
pub fn rename_objects(components: &mut BTreeMap<String, String>, renamed: impl Fn(&str) -> Option<String>) -> bool {
    let mut any = false;
    for (name, text) in components.iter_mut() {
        let Ok(mut value) = super::read_game_component(name, text) else { continue };
        let mut changed = false;
        for_each_entity(value.as_partial_reflect_mut(), &mut |entity| {
            if let Some(new) = missing_object_name(*entity).and_then(|old| renamed(&old)) {
                *entity = missing_object(&new);
                changed = true;
            }
        });
        if changed {
            if let Ok(written) = super::write_game_component(value.as_partial_reflect()) {
                *text = written;
                any = true;
            }
        }
    }
    any
}

/// Writes each `Entity` as its object's name, from `0`: "" for one that isn't an object
/// of the level, and a [`missing_object`] as its name. Without names (`None`), as Bevy
/// writes an `Entity`, what only stays in memory; a missing one by its name still, and
/// none as "".
pub(crate) struct WriteNames<'a>(pub Option<&'a ObjectNames>);

impl ReflectSerializerProcessor for WriteNames<'_> {
    fn try_serialize<S: Serializer>(&self, value: &dyn PartialReflect, _: &TypeRegistry, serializer: S) -> Result<Result<S::Ok, S>, S::Error> {
        let Some(&entity) = value.try_downcast_ref::<Entity>() else { return Ok(Err(serializer)) };
        if entity == Entity::PLACEHOLDER {
            return serializer.serialize_str("").map(Ok);
        }
        if let Some(name) = missing_object_name(entity) {
            return serializer.serialize_str(&name).map(Ok);
        }
        match self.0 {
            Some(names) => serializer.serialize_str(names.name(entity).unwrap_or_default()).map(Ok),
            None => Ok(Err(serializer)),
        }
    }
}

/// Reads an `Entity` written by its object's name as a [`missing_object`], found by
/// [`find_objects`] once the object is spawned, or as Bevy writes one. `missing` says
/// whether it read a name.
#[derive(Default)]
pub(crate) struct ReadNames {
    pub missing: bool,
}

impl ReflectDeserializerProcessor for ReadNames {
    fn try_deserialize<'de, D: Deserializer<'de>>(
        &mut self,
        registration: &TypeRegistration,
        _: &TypeRegistry,
        deserializer: D,
    ) -> Result<Result<Box<dyn PartialReflect>, D>, D::Error> {
        if registration.type_id() != TypeId::of::<Entity>() {
            return Ok(Err(deserializer));
        }
        let entity = deserializer.deserialize_any(EntityText)?;
        self.missing |= missing_object_name(entity).is_some();
        Ok(Ok(Box::new(entity)))
    }
}

/// An `Entity` as a name or as Bevy writes it (its bits).
struct EntityText;

impl Visitor<'_> for EntityText {
    type Value = Entity;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("an object's name")
    }

    fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<Entity, E> {
        Ok(missing_object(name))
    }

    fn visit_u64<E: serde::de::Error>(self, bits: u64) -> Result<Entity, E> {
        Entity::try_from_bits(bits).map_err(|why| E::custom(why.to_string()))
    }

    fn visit_i64<E: serde::de::Error>(self, bits: i64) -> Result<Entity, E> {
        self.visit_u64(u64::try_from(bits).map_err(E::custom)?)
    }
}

/// An object whose game components name objects the level hasn't got yet, by name: they
/// hold [`missing_object`] until one of that name comes.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(crate) struct WaitsForObjects(Vec<String>);

/// The object of the level called `name`: the first made, where more are.
fn object_named(world: &mut World, name: &str) -> Option<Entity> {
    let mut objects = world.query_filtered::<(Entity, &Name), With<LevelObject>>();
    objects.iter(world).filter(|(_, own)| own.as_str() == name).map(|(entity, _)| entity).min()
}

/// Sets the [`missing_object`]s the game components of `entity` hold to the objects of
/// those names, and has it wait for those the level hasn't got ([`WaitsForObjects`]).
/// Gives the names still missing.
pub(crate) fn find_objects(world: &mut World, entity: Entity) -> Vec<String> {
    let mut wanted = Vec::new();
    super::map_game_component_entities(world, entity, &mut |held| {
        if let Some(name) = missing_object_name(held) {
            if !wanted.contains(&name) {
                wanted.push(name);
            }
        }
        None
    });
    let found: Vec<(Entity, Entity)> = wanted.iter().filter_map(|name| Some((missing_object(name), object_named(world, name)?))).collect();
    if !found.is_empty() {
        super::map_game_component_entities(world, entity, &mut |held| found.iter().find(|(missing, _)| *missing == held).map(|(_, object)| *object));
    }
    wanted.retain(|name| !found.iter().any(|(missing, _)| *missing == missing_object(name)));
    let Ok(mut object) = world.get_entity_mut(entity) else { return wanted };
    if wanted.is_empty() {
        object.remove::<WaitsForObjects>();
    } else if object.get::<WaitsForObjects>().map(|waits| &waits.0) != Some(&wanted) {
        object.insert(WaitsForObjects(wanted.clone()));
    }
    wanted
}

/// The object `came` was just spawned: what waits for an object of its name has it now.
pub(crate) fn object_came(world: &mut World, came: Entity) {
    let Some(name) = world.get::<Name>(came).map(|name| name.as_str().to_owned()) else { return };
    let mut waiting = world.query::<(Entity, &WaitsForObjects)>();
    let waiting: Vec<Entity> = waiting.iter(world).filter(|(_, waits)| waits.0.contains(&name)).map(|(entity, _)| entity).collect();
    for entity in waiting {
        find_objects(world, entity);
    }
}

/// [`find_objects`] for every object that waits, each frame something it may wait for
/// changed: an object came, or one was renamed. The log says once what's still missing.
#[allow(clippy::type_complexity)]
pub(crate) fn find_objects_in_level(
    world: &mut World,
    waiting: &mut QueryState<Entity, With<WaitsForObjects>>,
    changed: &mut QueryState<(), (With<LevelObject>, Or<(Added<LevelObject>, Changed<Name>)>)>,
    mut told: Local<Vec<(Entity, Vec<String>)>>,
) {
    let waiting: Vec<Entity> = waiting.iter(world).collect();
    told.retain(|(entity, _)| waiting.contains(entity));
    if changed.iter(world).next().is_none() && waiting.iter().all(|e| told.iter().any(|(t, _)| t == e)) {
        return;
    }
    for entity in waiting {
        let missing = find_objects(world, entity);
        if missing.is_empty() || told.iter().any(|(e, said)| *e == entity && *said == missing) {
            continue;
        }
        let name = world.get::<Name>(entity).map_or_else(|| entity.to_string(), |name| name.as_str().to_owned());
        let names = missing.iter().map(|name| format!("\"{name}\"")).collect::<Vec<_>>().join(", ");
        warn!("{name}'s game components name {names}, which the level hasn't got: none until there's one");
        told.retain(|(e, _)| *e != entity);
        told.push((entity, missing));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bevy::reflect::Reflect;

    use super::*;

    #[derive(Reflect)]
    struct Lever {
        opens: Option<Entity>,
        lamps: Vec<Entity>,
        pair: (Entity, u8),
        lock: Lock,
        by: BTreeMap<String, Entity>,
        how: How,
    }

    #[derive(Reflect)]
    struct Lock {
        bolt: Entity,
    }

    #[derive(Reflect)]
    enum How {
        Pulled { from: Entity },
    }

    /// Each `Entity` of a value is visited, in a struct, a list, a tuple, a map's values
    /// and an enum variant, and can be changed.
    #[test]
    fn every_entity_of_a_value_is_visited_and_can_be_changed() {
        let e = Entity::from_raw;
        let mut lever = Lever {
            opens: Some(e(1)),
            lamps: vec![e(2), e(3)],
            pair: (e(4), 9),
            lock: Lock { bolt: e(5) },
            by: BTreeMap::from([("a".into(), e(6))]),
            how: How::Pulled { from: e(7) },
        };
        let mut seen = Vec::new();
        for_each_entity(&mut lever, &mut |entity| {
            seen.push(entity.index());
            *entity = Entity::from_raw(entity.index() + 10);
        });
        assert_eq!(seen, [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!((lever.opens, lever.lamps, lever.pair.0, lever.lock.bolt), (Some(e(11)), vec![e(12), e(13)], e(14), e(15)));
        assert!(matches!(lever.how, How::Pulled { from } if from == e(17)));
    }

    /// What a game would write: a component naming other objects.
    #[derive(Component, Reflect, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Pulley {
        opens: Option<Entity>,
        lamps: Vec<Entity>,
        hook: Entity,
    }

    impl Default for Pulley {
        fn default() -> Self {
            Self { opens: None, lamps: Vec::new(), hook: Entity::PLACEHOLDER }
        }
    }

    /// One with a list of structs, each naming an object and a file.
    #[derive(Component, Reflect, Clone, Debug, PartialEq, Default)]
    #[reflect(Component, Default)]
    struct Winch {
        ropes: Vec<Rope>,
    }

    #[derive(Reflect, Clone, Debug, PartialEq, Default)]
    struct Rope {
        to: Option<Entity>,
        #[reflect(@crate::game_state::AssetKind::Sound)]
        creak: String,
    }

    /// One with a map of structs naming objects and files, and a list of `Option`s of
    /// objects.
    #[derive(Component, Reflect, Clone, Debug, PartialEq, Default)]
    #[reflect(Component, Default)]
    struct Switchboard {
        lines: BTreeMap<String, Line>,
        spares: Vec<Option<Entity>>,
    }

    #[derive(Reflect, Clone, Debug, PartialEq, Default)]
    #[reflect(Default)]
    struct Line {
        to: Option<Entity>,
        #[reflect(@crate::game_state::AssetKind::Sound)]
        ring: String,
    }

    fn game() -> App {
        use crate::game_state::GameStateAppExt;
        let mut app = crate::testing::test_app(60.0);
        // Only a map holds it: registered by the game, as Bevy 0.16 doesn't with the map.
        app.register_type::<Line>();
        app.register_game_component::<Pulley>().register_game_component::<Winch>().register_game_component::<Switchboard>();
        crate::testing::stop(&mut app);
        app
    }

    fn object(name: &str, pulley: Option<&str>) -> crate::level::LevelObjectData {
        let mut data = crate::level::LevelObjectData::new(name, Transform::IDENTITY, crate::level::ObjectKind::Empty);
        if let Some(text) = pulley {
            data.game_components.insert("Pulley".into(), text.into());
        }
        data
    }

    fn named(app: &mut App, name: &str) -> Entity {
        object_named(app.world_mut(), name).unwrap()
    }

    /// A level's `Entity` fields are written by their objects' names and read back as
    /// those objects, also those spawned after the one naming them; in memory (undo
    /// within the level) they're written as Bevy writes them, and read back the same.
    #[test]
    fn entity_fields_are_saved_by_name_and_found_as_the_level_opens() {
        use crate::level::{level_objects, object_data, spawn_object};
        let mut app = game();
        let text = r#"(opens: Some("Hatch"), lamps: ["Lamp A", "Lamp B"], hook: "Pulley")"#;
        for data in [object("Pulley", Some(text)), object("Hatch", None), object("Lamp A", None), object("Lamp B", None)] {
            spawn_object(app.world_mut(), &data);
        }
        let (pulley, hatch, a, b) = (named(&mut app, "Pulley"), named(&mut app, "Hatch"), named(&mut app, "Lamp A"), named(&mut app, "Lamp B"));
        let wanted = Pulley { opens: Some(hatch), lamps: vec![a, b], hook: pulley };
        assert_eq!(app.world().get::<Pulley>(pulley), Some(&wanted));
        assert!(app.world().get::<WaitsForObjects>(pulley).is_none(), "all found");

        let saved = level_objects(app.world_mut());
        let saved = &saved.iter().find(|object| object.name == "Pulley").unwrap().game_components["Pulley"];
        assert!(saved.contains(r#"Some("Hatch")"#) && saved.contains(r#"["Lamp A","Lamp B"]"#) && saved.contains(r#"hook:"Pulley""#), "{saved}");

        let kept = object_data(app.world().entity(pulley)).unwrap();
        assert!(!kept.game_components["Pulley"].contains("Hatch"), "as Bevy writes it: {:?}", kept.game_components);
        let again = spawn_object(app.world_mut(), &kept);
        assert_eq!(app.world().get::<Pulley>(again), Some(&wanted));
    }

    /// A game component on one of an object's components names objects as an object's
    /// does: found once the level has them, kept in the object's data as picked (as Bevy
    /// writes an `Entity`) and written by their names as the level is saved.
    #[test]
    fn a_components_game_components_name_objects_by_name() {
        use crate::level::{apply_object, components::component_entities, level_objects, object_data, spawn_object};
        let mut app = game();
        let mut crane = object("Crane", None);
        crane.add_component("Point Light");
        crane.components[0].game_components.insert("Pulley".into(), r#"(opens: Some("Hatch"))"#.into());
        let crane = spawn_object(app.world_mut(), &crane);
        let light = component_entities(app.world(), crane)[0];
        assert_eq!(app.world().get::<Pulley>(light).unwrap().opens, Some(missing_object("Hatch")), "waits for it");
        assert!(app.world().get::<Pulley>(crane).is_none(), "not on the object");
        let hatch = spawn_object(app.world_mut(), &object("Hatch", None));
        assert_eq!(app.world().get::<Pulley>(light).unwrap().opens, Some(hatch), "found as it's spawned");

        // Picked in Properties: kept so, saved by name.
        let lamp = spawn_object(app.world_mut(), &object("Lamp", None));
        let mut data = object_data(app.world().entity(crane)).unwrap();
        let picked = crate::game_state::write_game_component(&Pulley { opens: Some(lamp), ..default() }).unwrap();
        data.components[0].game_components.insert("Pulley".into(), picked.clone());
        assert!(apply_object(app.world_mut(), crane, &data));
        assert_eq!(app.world().get::<Pulley>(light).unwrap().opens, Some(lamp));
        assert_eq!(object_data(app.world().entity(crane)).unwrap().components[0].game_components["Pulley"], picked);
        let saved = level_objects(app.world_mut()).into_iter().find(|object| object.name == "Crane").unwrap();
        let saved = &saved.components[0].game_components["Pulley"];
        assert!(saved.contains(r#"Some("Lamp")"#), "{saved}");
    }

    /// A name the level hasn't got is kept (saved back as it was) and found when an object
    /// of that name comes: one spawned, or another renamed so. One that's no object of the
    /// level (gone) is saved as none.
    #[test]
    fn a_name_the_level_hasnt_got_waits_for_its_object() {
        use crate::level::{level_objects, spawn_object};
        let mut app = game();
        let pulley = spawn_object(app.world_mut(), &object("Pulley", Some(r#"(opens: Some("Trapdoor"), lamps: ["Lantern"])"#)));
        let saved = |app: &mut App| level_objects(app.world_mut()).into_iter().find(|object| object.name == "Pulley").unwrap().game_components["Pulley"].clone();
        assert_eq!(app.world().get::<Pulley>(pulley).unwrap().opens, Some(missing_object("Trapdoor")));
        assert_eq!(app.world().get::<WaitsForObjects>(pulley), Some(&WaitsForObjects(vec!["Trapdoor".into(), "Lantern".into()])));
        assert!(saved(&mut app).contains(r#"Some("Trapdoor")"#), "kept: {}", saved(&mut app));
        app.update();

        let trapdoor = spawn_object(app.world_mut(), &object("Trapdoor", None));
        assert_eq!(app.world().get::<Pulley>(pulley).unwrap().opens, Some(trapdoor), "found as it's spawned");
        let lamp = spawn_object(app.world_mut(), &object("Lamp", None));
        app.world_mut().entity_mut(lamp).insert(Name::new("Lantern"));
        app.update();
        assert_eq!(app.world().get::<Pulley>(pulley).unwrap().lamps, [lamp], "found once one is renamed so");
        assert!(app.world().get::<WaitsForObjects>(pulley).is_none());

        app.world_mut().despawn(trapdoor);
        assert!(saved(&mut app).contains("opens:Some(\"\")"), "gone: {}", saved(&mut app));
    }

    /// Copies' names: what the components named of the objects copied with them is
    /// their copies, every name at once; the rest as it was.
    #[test]
    fn objects_copied_together_name_each_others_copies() {
        let _app = game();
        let mut components = BTreeMap::from([("Pulley".to_owned(), r#"(opens: Some("Hatch"), lamps: ["Lamp", "Lamp 2", "Porch"])"#.to_owned())]);
        let renamed = |name: &str| match name {
            "Hatch" => Some("Hatch 2".to_owned()),
            "Lamp" => Some("Lamp 2".to_owned()),
            "Lamp 2" => Some("Lamp 3".to_owned()),
            _ => None,
        };
        assert!(rename_objects(&mut components, renamed));
        let read = super::super::read_game_component("Pulley", &components["Pulley"]).unwrap();
        let read = read.downcast_ref::<Pulley>().unwrap();
        assert_eq!(read.opens.and_then(missing_object_name).as_deref(), Some("Hatch 2"));
        let lamps: Vec<String> = read.lamps.iter().filter_map(|lamp| missing_object_name(*lamp)).collect();
        assert_eq!(lamps, ["Lamp 2", "Lamp 3", "Porch"]);
        assert!(!rename_objects(&mut components, |_| None), "nothing renamed");
    }

    /// The objects a list of structs names are saved by name and found as the level
    /// opens, renamed with their copies, and its files found by Where It's Used.
    #[test]
    fn a_list_of_structs_names_objects_by_name_and_files() {
        use crate::level::{level_objects, spawn_object};
        let mut app = game();
        let text = r#"(ropes: [(to: Some("Hatch"), creak: "Sounds/a.wav"), (to: Some("Lamp"), creak: "")])"#;
        let mut winch = object("Winch", None);
        winch.game_components.insert("Winch".into(), text.into());
        for data in [winch, object("Hatch", None), object("Lamp", None)] {
            spawn_object(app.world_mut(), &data);
        }
        let (winch, hatch, lamp) = (named(&mut app, "Winch"), named(&mut app, "Hatch"), named(&mut app, "Lamp"));
        let ropes = &app.world().get::<Winch>(winch).unwrap().ropes;
        assert_eq!(ropes.iter().map(|rope| rope.to).collect::<Vec<_>>(), [Some(hatch), Some(lamp)]);
        let saved = level_objects(app.world_mut()).into_iter().find(|object| object.name == "Winch").unwrap().game_components;
        assert!(saved["Winch"].contains(r#"to:Some("Hatch")"#) && saved["Winch"].contains(r#"to:Some("Lamp")"#), "{saved:?}");

        let mut copied = saved.clone();
        assert!(rename_objects(&mut copied, |name| (name == "Lamp").then(|| "Lamp 2".to_owned())));
        let read = super::super::read_game_component("Winch", &copied["Winch"]).unwrap();
        let read = read.downcast_ref::<Winch>().unwrap();
        assert_eq!(read.ropes[1].to.and_then(missing_object_name).as_deref(), Some("Lamp 2"));

        let mut value = super::super::read_game_component("Winch", &saved["Winch"]).unwrap();
        let mut files = Vec::new();
        super::super::for_each_asset_path(value.as_partial_reflect_mut(), |_, at, path| files.push((at.to_owned(), path.clone())));
        assert_eq!(files, [("ropes.creak".to_owned(), "Sounds/a.wav".to_owned()), ("ropes.creak".to_owned(), String::new())]);
    }

    /// The objects a map's values and a list of `Option`s name are saved by name and
    /// found as the level opens, renamed with their copies, and a map's values' files
    /// found by Where It's Used.
    #[test]
    fn a_map_and_a_list_of_options_name_objects_by_name_and_files() {
        use crate::level::{level_objects, spawn_object};
        let mut app = game();
        let text = r#"(lines: {"Hall": (to: Some("Hatch"), ring: "Sounds/ring.wav")}, spares: [None, Some("Lamp")])"#;
        let mut board = object("Board", None);
        board.game_components.insert("Switchboard".into(), text.into());
        for data in [board, object("Hatch", None), object("Lamp", None)] {
            spawn_object(app.world_mut(), &data);
        }
        let (board, hatch, lamp) = (named(&mut app, "Board"), named(&mut app, "Hatch"), named(&mut app, "Lamp"));
        let read = app.world().get::<Switchboard>(board).unwrap();
        assert_eq!((read.lines["Hall"].to, read.spares.clone()), (Some(hatch), vec![None, Some(lamp)]));
        let saved = level_objects(app.world_mut()).into_iter().find(|object| object.name == "Board").unwrap().game_components;
        assert!(saved["Switchboard"].contains(r#"to:Some("Hatch")"#) && saved["Switchboard"].contains(r#"[None,Some("Lamp")]"#), "{saved:?}");

        let mut copied = saved.clone();
        assert!(rename_objects(&mut copied, |name| (name == "Hatch").then(|| "Hatch 2".to_owned())));
        let read = super::super::read_game_component("Switchboard", &copied["Switchboard"]).unwrap();
        assert_eq!(read.downcast_ref::<Switchboard>().unwrap().lines["Hall"].to.and_then(missing_object_name).as_deref(), Some("Hatch 2"));

        let mut value = super::super::read_game_component("Switchboard", &saved["Switchboard"]).unwrap();
        let mut files = Vec::new();
        super::super::for_each_asset_path(value.as_partial_reflect_mut(), |_, at, path| files.push((at.to_owned(), path.clone())));
        assert_eq!(files, [("lines.ring".to_owned(), "Sounds/ring.wav".to_owned())]);
    }

    /// A name the level hasn't got is the same entity each time, no object's, and gives
    /// its name back; "" is none.
    #[test]
    fn a_missing_object_keeps_its_name() {
        let ghost = missing_object("Ghost of a test");
        assert_eq!(missing_object("Ghost of a test"), ghost);
        assert_ne!(missing_object("Another ghost of a test"), ghost);
        assert_eq!(missing_object_name(ghost).as_deref(), Some("Ghost of a test"));
        assert_eq!(missing_object(""), Entity::PLACEHOLDER);
        assert_eq!(missing_object_name(Entity::PLACEHOLDER), None);
        assert_eq!(missing_object_name(Entity::from_raw(3)), None);
    }
}
