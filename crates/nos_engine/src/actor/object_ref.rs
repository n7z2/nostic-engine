//! Class fields that name another object of the level, as Unreal's
//! `UPROPERTY() TObjectPtr<AActor>` (or `TObjectPtr<ADoor>`, which only takes a
//! door): chosen in Details with an object picker, saved in the level by the
//! object's name, and given to game code as the object itself when it's created.
//!
//! Rust: [`ObjectRef<T>`]; C++: a `nos::Entity` field added with
//! `f.add("door", &Keypad::door, "Door")` (`NOS_OBJECT`).

use std::{any::TypeId, fmt, marker::PhantomData};

use bevy::prelude::*;
use ron::{Map, Number, Value};
use serde::{
    de::{self, IgnoredAny, MapAccess, Visitor},
    Deserialize, Deserializer, Serialize, Serializer,
};

use super::{class_name, ActorData, ActorRegistry, EventCall};
use crate::level::LevelObject;

/// The keys of an [`ObjectRef`] as the engine hands a new actor its object:
/// `{"$object": name, "$entity": bits}`.
pub(crate) const OBJECT: &str = "$object";
const ENTITY: &str = "$entity";

/// For [`ObjectRef`]: an object of any class, or of none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnyObject;

/// A class field naming another object of the level, chosen in Details (only an
/// object whose class is `T`, unless it's [`AnyObject`]) and saved by its name.
/// When the actor is created (play starts, or it's spawned) the engine finds
/// that object: [`get`](Self::get) gives it, or none if the level has no object
/// of that name and class (a warning says so). Unreal: a `UPROPERTY()`
/// `TObjectPtr<AActor>` / `TObjectPtr<ADoor>`, and its `Get()`; Unity: a
/// serialized `public GameObject target;`.
///
/// ```ignore
/// #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
/// #[serde(default)]
/// struct Keypad { door: ObjectRef<Door>, lights: Vec<ObjectRef> }
/// ```
pub struct ObjectRef<T: 'static = AnyObject> {
    name: String,
    entity: Option<Entity>,
    class: PhantomData<fn() -> T>,
}

impl<T: 'static> ObjectRef<T> {
    /// A reference to the object called `name`, not looked for yet (as a
    /// level's value before play): [`get`](Self::get) gives none.
    pub(crate) fn named(name: impl Into<String>) -> Self {
        Self { name: name.into(), entity: None, class: PhantomData }
    }

    /// The object, as found when the actor was created; none if the field
    /// names none, or an object the level doesn't have. Unreal: `TObjectPtr::Get`.
    pub fn get(&self) -> Option<Entity> {
        self.entity
    }

    /// The object's name, as the level saves it; empty for none.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its name, to follow the object being renamed (as the level saves it).
    pub(crate) fn name_mut(&mut self) -> &mut String {
        &mut self.name
    }

    /// The class it takes ("" for any): `T`'s name.
    pub(crate) fn class() -> String {
        if TypeId::of::<T>() == TypeId::of::<AnyObject>() {
            String::new()
        } else {
            class_name::<T>()
        }
    }
}

impl<T: 'static> Default for ObjectRef<T> {
    fn default() -> Self {
        Self::named("")
    }
}

impl<T: 'static> Clone for ObjectRef<T> {
    fn clone(&self) -> Self {
        Self { name: self.name.clone(), entity: self.entity, class: PhantomData }
    }
}

impl<T: 'static> PartialEq for ObjectRef<T> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.entity == other.entity
    }
}

impl<T: 'static> fmt::Debug for ObjectRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObjectRef").field("name", &self.name).field("entity", &self.entity).finish()
    }
}

/// Written as its name, as levels save it; a class's default is that name (""
/// for none). Which fields are object references, and of which class, the
/// engine knows from `#[derive(ClassFields)]`.
impl<T: 'static> Serialize for ObjectRef<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name)
    }
}

/// Read from a name (`"Bedroom Door"`, as levels save it) or from what the
/// engine hands a new actor: `{"$object": name, "$entity": bits}`.
impl<'de, T: 'static> Deserialize<'de> for ObjectRef<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reader<T: 'static>(PhantomData<fn() -> T>);
        impl<'de, T: 'static> Visitor<'de> for Reader<T> {
            type Value = ObjectRef<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object's name")
            }
            fn visit_str<E: de::Error>(self, name: &str) -> Result<Self::Value, E> {
                Ok(ObjectRef::named(name))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let (mut name, mut entity) = (None, None);
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        OBJECT => name = Some(map.next_value::<String>()?),
                        ENTITY => entity = Entity::try_from_bits(map.next_value::<i64>()? as u64).ok(),
                        _ => drop(map.next_value::<IgnoredAny>()?),
                    }
                }
                let name = name.ok_or_else(|| de::Error::missing_field(OBJECT))?;
                Ok(ObjectRef { name, entity, class: PhantomData })
            }
        }
        deserializer.deserialize_any(Reader(PhantomData))
    }
}

/// The object of `level` (entity, name, class) called `name` whose class is
/// `wants` ("" for any), and a warning if there's none, or more than one (the
/// first is given). None and no warning for an empty name.
fn look_up(level: &[(Entity, String, String)], name: &str, wants: &str) -> (Option<Entity>, Option<String>) {
    if name.is_empty() {
        return (None, None);
    }
    let named: Vec<_> = level.iter().filter(|(_, n, _)| n == name).collect();
    let fitting: Vec<Entity> =
        named.iter().filter(|(_, _, class)| wants.is_empty() || class == wants).map(|(e, ..)| *e).collect();
    let warning = name_trouble(name, wants, named.len(), fitting.len()).map(|(_, text)| text);
    (fitting.first().copied(), warning)
}

/// What's wrong with naming `name` where an object of the class `wants` ("" for any)
/// is wanted, when `named` objects are called that and `fitting` of them have that
/// class: whether it's only that several are (the first is used), and what to say.
/// None when exactly one fits. The rules play finds objects by ([`look_up`]) and the
/// level's check says them by (`level::checks`).
pub(crate) fn name_trouble(name: &str, wants: &str, named: usize, fitting: usize) -> Option<(bool, String)> {
    match fitting {
        0 if named == 0 => Some((false, format!("names \"{name}\", which isn't in the level"))),
        0 => Some((false, format!("names \"{name}\", which isn't a {wants}"))),
        1 => None,
        n => Some((true, format!("names \"{name}\", and {n} objects are called that: the first is used"))),
    }
}

/// The values in a field's saved `value` that name an object (a name, or the
/// object found for it): the value itself or each element of an array for a field
/// naming an object; for an event call field (`call`), the `object` of the call,
/// or of each call of an array.
pub(crate) fn name_slots(value: &mut Value, call: bool) -> Vec<&mut Value> {
    fn one(value: &mut Value, call: bool) -> Option<&mut Value> {
        if !call {
            return Some(value);
        }
        let Value::Map(map) = value else { return None };
        map.iter_mut().find(|(key, _)| **key == Value::String(super::event_call::OBJECT_KEY.into())).map(|(_, object)| object)
    }
    match value {
        Value::Seq(items) => items.iter_mut().filter_map(|item| one(item, call)).collect(),
        value => one(value, call).into_iter().collect(),
    }
}

/// The fields of `class` that name objects: each with the class the object must
/// have ("" for any) and whether it's an event call.
pub(crate) fn object_fields(class: &str, registry: &ActorRegistry) -> Vec<(String, String, bool)> {
    let Some(class) = registry.0.get(class) else { return Vec::new() };
    let objects = class.objects.iter().map(|(field, wants)| (field.clone(), wants.clone(), false));
    objects.chain(class.calls.iter().map(|field| (field.clone(), String::new(), true))).collect()
}

/// `data` with every name in its fields that name an object replaced by that
/// object, as [`ObjectRef`] and C++'s `NOS_OBJECT` take it, for creating the
/// actor of `owner`. A name the level has no object for (or none of the class
/// the field takes) is none, with a warning; an empty one is none.
pub(crate) fn find_objects(world: &mut World, owner: Entity, data: &ActorData) -> ActorData {
    let objects = object_fields(&data.class, world.resource::<ActorRegistry>());
    if objects.is_empty() {
        return data.clone();
    }
    let level = level_objects(world);
    let owner_name = world.get::<Name>(owner).map_or(String::new(), |n| n.as_str().to_owned());
    let mut found = data.clone();
    for (field, wants, call) in &objects {
        let find = |name: &str| -> Value {
            let mut map = Map::new();
            map.insert(Value::String(OBJECT.into()), Value::String(name.into()));
            let (entity, warning) = look_up(&level, name, wants);
            if let Some(entity) = entity {
                map.insert(Value::String(ENTITY.into()), Value::Number(Number::Integer(entity.to_bits() as i64)));
            }
            if let Some(warning) = warning {
                warn!("{} on \"{owner_name}\": {field} {warning}", data.class);
            }
            Value::Map(map)
        };
        let Some(value) = found.fields.get_mut(field) else { continue };
        for slot in name_slots(value, *call) {
            if let Value::String(name) = &*slot {
                let name = name.clone();
                *slot = find(&name);
            }
        }
    }
    found
}

/// The objects of the level: each with its name and class ("" for none).
fn level_objects(world: &mut World) -> Vec<(Entity, String, String)> {
    let mut query = world.query_filtered::<(Entity, &Name, Option<&ActorData>), With<LevelObject>>();
    query.iter(world).map(|(e, name, actor)| (e, name.as_str().to_owned(), actor.map_or(String::new(), |a| a.class.clone()))).collect()
}

/// The objects an engine object's own event calls name ([`ObjectKind::event_calls`](crate::level::ObjectKind::event_calls):
/// a Sequence Player's When Finished), found once as play reaches it, as
/// [`find_objects`] finds a class's: one per call, none for a call naming none.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(crate) struct CallsFound(pub Vec<Option<Entity>>);

/// Those of a prefab's objects made with it ([`link_within`]), before the rest are
/// looked up in the level.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(crate) struct CallsWithin(Vec<Option<Entity>>);

/// Finds the objects `owner`'s own event calls name (`calls`), as [`find_objects`]
/// does a class's: those of a prefab made with it first ([`CallsWithin`]), the rest
/// in the level, with a warning for a name it doesn't have; kept as [`CallsFound`].
pub(crate) fn find_called(world: &mut World, owner: Entity, calls: &[EventCall]) -> Vec<Option<Entity>> {
    let level = level_objects(world);
    let within = world.get::<CallsWithin>(owner).map(|within| within.0.clone()).unwrap_or_default();
    let owner_name = world.get::<Name>(owner).map_or(String::new(), |n| n.as_str().to_owned());
    let found: Vec<Option<Entity>> = calls
        .iter()
        .enumerate()
        .map(|(nth, call)| {
            within.get(nth).copied().flatten().or_else(|| {
                let (entity, warning) = look_up(&level, call.object.name(), "");
                if let Some(warning) = warning {
                    warn!("\"{owner_name}\": its event call to {:?} {warning}", call.event);
                }
                entity
            })
        })
        .collect();
    world.entity_mut(owner).insert(CallsFound(found.clone()));
    found
}

/// Forgets the objects found for engine objects' own event calls, as play stops.
pub(crate) fn forget_called(world: &mut World) {
    let mut query = world.query_filtered::<Entity, Or<(With<CallsFound>, With<CallsWithin>)>>();
    for entity in query.iter(world).collect::<Vec<_>>() {
        world.entity_mut(entity).remove::<(CallsFound, CallsWithin)>();
    }
}

/// Objects made together (a prefab's) keep their links to each other, as
/// Unity's `Instantiate` and Unreal's Blueprints do: a field of one naming
/// another of `made` (of the class the field takes) is set to that one now,
/// so [`find_objects`] leaves it as it is; other names are still looked up in
/// the level when the actor is created.
pub(crate) fn link_within(world: &mut World, made: &[Entity]) {
    let together: Vec<(Entity, String, String)> = made
        .iter()
        .filter_map(|e| {
            let name = world.get::<Name>(*e)?.as_str().to_owned();
            let class = world.get::<ActorData>(*e).map_or(String::new(), |a| a.class.clone());
            Some((*e, name, class))
        })
        .collect();
    for &entity in made {
        let Some(data) = world.get::<ActorData>(entity) else { continue };
        let objects = object_fields(&data.class, world.resource::<ActorRegistry>());
        let mut data = data.clone();
        let mut changed = false;
        for (field, wants, call) in &objects {
            let link = |name: &str| -> Option<Value> {
                let found = look_up(&together, name, wants).0?;
                let mut map = Map::new();
                map.insert(Value::String(OBJECT.into()), Value::String(name.into()));
                map.insert(Value::String(ENTITY.into()), Value::Number(Number::Integer(found.to_bits() as i64)));
                Some(Value::Map(map))
            };
            let Some(value) = data.fields.get_mut(field) else { continue };
            for slot in name_slots(value, *call) {
                if let Value::String(name) = &*slot {
                    if let Some(linked) = link(&name.clone()) {
                        *slot = linked;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            world.entity_mut(entity).insert(data);
        }
    }
    // And engine objects' own event calls (a Sequence Player's When Finished).
    for &entity in made {
        let Some(LevelObject(kind)) = world.get::<LevelObject>(entity) else { continue };
        let within: Vec<Option<Entity>> = kind.event_calls().iter().map(|call| look_up(&together, call.object.name(), "").0).collect();
        if within.iter().any(Option::is_some) {
            world.entity_mut(entity).insert(CallsWithin(within));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_up_with_a_warning_for_none_or_several() {
        let e = |n: u32| Entity::from_raw(n);
        let level = [
            (e(1), "Door".to_owned(), "Door".to_owned()),
            (e(2), "Lamp".to_owned(), String::new()),
            (e(3), "Lamp".to_owned(), String::new()),
            (e(4), "Box".to_owned(), String::new()),
        ];
        assert_eq!(look_up(&level, "Door", "Door"), (Some(e(1)), None));
        assert_eq!(look_up(&level, "", "Door"), (None, None), "none named");
        let (found, warning) = look_up(&level, "Box", "Door");
        assert_eq!(found, None);
        assert!(warning.unwrap().contains("isn't a Door"));
        assert!(look_up(&level, "Gone", "").1.unwrap().contains("isn't in the level"));
        // Two of one name: the first, and a warning.
        let (found, warning) = look_up(&level, "Lamp", "");
        assert_eq!(found, Some(e(2)));
        assert!(warning.unwrap().contains("2 objects are called that"));
    }
}
