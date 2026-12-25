//! Events sent from what's set in the level, without code: a class field naming an
//! object and one of its events ([`EventCall`]), the events a class says it answers
//! ([`EventList`]), the ones the engine answers by itself on any object, light,
//! sound and Sequence Player, and [`answered_by`], which lists them for the editor's dropdown and for
//! game code. Unity: a `UnityEvent`'s persistent calls, each a target and one of its
//! functions picked in the Inspector; Godot: a signal connected to a node's method.
//! Unreal does it in a Level Blueprint, which this engine leaves out.
//! Guide: `docs/manual/ActorContext.md`, "events".

use bevy::prelude::*;
use ron::Value;
use serde::{Deserialize, Serialize};

use super::{
    attach::is_there,
    class_fields::{FieldType, FieldValue},
    due_events, light, senses, sequences, ActorData, ActorRegistry, FieldKind, ObjectRef, PlaySet,
};
use crate::{level::LevelObject, sound::SoundSource};

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, answer_built_in_events.in_set(PlaySet::Actors));
}

/// A class field naming another object of the level and one of the events it
/// answers ([`answered_by`]), both chosen in Properties: the object in an object
/// picker, the event in a dropdown of that object's events. Saved by the object's
/// name, as an [`ObjectRef`] is: found when the actor is created, renamed with the
/// object, kept within a prefab. Send it with `ctx.events().send(call.object.get()?,
/// &call.event)`. Unity: one of a `UnityEvent`'s persistent calls (a target and a
/// method); Godot: a signal's connection. C++: `nos::EventCall`.
///
/// ```ignore
/// #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
/// #[serde(default)]
/// struct Switch { tell: Vec<EventCall> }
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventCall {
    /// The object to tell; none if the field names none, or an object the level
    /// doesn't have.
    pub object: ObjectRef,
    /// The name of the event, as its `on_event` gets it (`"close"`).
    pub event: String,
}

impl FieldValue for EventCall {
    fn field_type() -> FieldType {
        FieldType { kind: FieldKind::EventCall, array: false, object_class: String::new() }
    }
}

impl FieldValue for Vec<EventCall> {
    fn field_type() -> FieldType {
        FieldType { array: true, ..EventCall::field_type() }
    }
}

/// The key of the object in an event call as the level saves it:
/// `{"object": "Lamp", "event": "turn_off"}`.
pub(crate) const OBJECT_KEY: &str = "object";
const EVENT_KEY: &str = "event";

/// An event call as levels save it: the object's name ("" for none) and the event.
pub(crate) fn saved(object: &str, event: &str) -> Value {
    let mut map = ron::Map::new();
    map.insert(Value::String(OBJECT_KEY.into()), Value::String(object.into()));
    map.insert(Value::String(EVENT_KEY.into()), Value::String(event.into()));
    Value::Map(map)
}

impl EventCall {
    /// As a level saves one, naming the object `object` ("" for none) and the
    /// event `event`: for tools, such as the editor's Properties.
    pub fn saved(object: &str, event: &str) -> Value {
        saved(object, event)
    }

    /// The object's name and the event of one as a level saves it; none if
    /// `value` isn't one.
    pub fn read(value: &Value) -> Option<(String, String)> {
        let call: EventCall = value.clone().into_rust().ok()?;
        Some((call.object.name().to_owned(), call.event))
    }
}

/// One event an object answers: its name, as `on_event` gets it, and what it does,
/// shown in the editor's dropdown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventInfo {
    pub name: String,
    pub tooltip: String,
}

/// The events a class answers in its `on_event`, said in its
/// [`answers`](super::Actor::answers) so Properties can offer them in an event
/// call's dropdown. Unreal: a class's `UFUNCTION(BlueprintCallable)` functions;
/// Godot: a script's methods. C++: `nos::EventList`, in `static void
/// answers(nos::EventList& e)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventList {
    pub(crate) list: Vec<EventInfo>,
}

impl EventList {
    /// It answers `name` (as `on_event` gets it), doing what `tooltip` says. A
    /// second of the same name is left out.
    pub fn add(&mut self, name: &str, tooltip: &str) -> &mut Self {
        if name.trim().is_empty() || self.list.iter().any(|e| e.name == name) {
            warn!("an event list has \"{name}\" twice, or an empty name: left out");
            return self;
        }
        self.list.push(EventInfo { name: name.to_owned(), tooltip: tooltip.to_owned() });
        self
    }

    /// What was added, in order.
    pub fn events(&self) -> &[EventInfo] {
        &self.list
    }
}

/// An event the engine answers by itself, on the objects `answers` says.
struct BuiltIn {
    name: &'static str,
    tooltip: &'static str,
    answers: fn(&World, Entity) -> bool,
}

fn is_sound(world: &World, of: Entity) -> bool {
    world.get::<SoundSource>(of).is_some()
}

/// An object of the level (placed, or added while playing), not a widget's element
/// or a voice.
fn is_object(world: &World, of: Entity) -> bool {
    is_there(world, of) && world.get::<LevelObject>(of).is_some()
}

/// The engine's own events, in the order the dropdown lists them after a class's.
const BUILT_IN: [BuiltIn; 11] = [
    BuiltIn {
        name: "turn_on",
        tooltip: "Switches the light on, until play stops (light.set_visible)",
        answers: light::is_light,
    },
    BuiltIn {
        name: "turn_off",
        tooltip: "Switches the light off, until play stops: its settings stay; a Baked light's light on the walls stays too (light.set_visible)",
        answers: light::is_light,
    },
    BuiltIn {
        name: "toggle",
        tooltip: "Switches the light off if it's on, else on; a Baked light's light on the walls stays",
        answers: light::is_light,
    },
    BuiltIn { name: "play", tooltip: "Plays the sound from its start (sound.start)", answers: is_sound },
    BuiltIn { name: "stop", tooltip: "Stops the sound", answers: is_sound },
    BuiltIn {
        name: "play",
        tooltip: "Plays its sequence from the start, or on from where it was paused",
        answers: sequences::is_placed,
    },
    BuiltIn { name: "pause", tooltip: "Holds its sequence where it is, until it's sent play", answers: sequences::is_placed },
    BuiltIn {
        name: "stop",
        tooltip: "Ends its sequence where it got to: what it moved stays there, When Finished isn't sent",
        answers: sequences::is_placed,
    },
    BuiltIn {
        name: "skip",
        tooltip: "Skips to its sequence's end: everything as it is there at once, and When Finished sent",
        answers: sequences::is_placed,
    },
    BuiltIn {
        name: "show",
        tooltip: "Shows it and what's attached to it, until play stops (rendering.set_visible)",
        answers: is_object,
    },
    BuiltIn {
        name: "hide",
        tooltip: "Hides it and what's attached to it, until play stops: it's still solid and its class runs (rendering.set_visible)",
        answers: is_object,
    },
];

/// The events `of` answers: those its class says ([`EventList`]), then the
/// engine's own ones it answers, for what it is: `turn_on`, `turn_off`, `toggle`
/// for a light, `play`, `stop` for a sound, `play`, `pause`, `stop`, `skip` for a
/// Sequence Player, `show`, `hide` for any object (one its
/// class lists is the class's, in place of the engine's: [`engine_answers`]). None if
/// it's gone. What Properties offers for an event call; `ctx.events().answered_by`
/// for game code. Unreal: a class's functions (`UClass::FindFunctionByName`); Godot:
/// `Object.get_method_list`.
pub fn answered_by(world: &World, of: Entity) -> Vec<EventInfo> {
    if !is_there(world, of) {
        return Vec::new();
    }
    let mut events = class_events(world, of).to_vec();
    for built_in in BUILT_IN.iter().filter(|b| (b.answers)(world, of)) {
        // A class that answers one of them itself replaces it (`engine_answers`).
        if !events.iter().any(|e| e.name == built_in.name) {
            events.push(EventInfo { name: built_in.name.to_owned(), tooltip: built_in.tooltip.to_owned() });
        }
    }
    events
}

/// The events the class of `of` says it answers ([`EventList`]); none without one.
fn class_events(world: &World, of: Entity) -> &[EventInfo] {
    world
        .get::<ActorData>(of)
        .and_then(|actor| world.get_resource::<ActorRegistry>()?.0.get(&actor.class))
        .map_or(&[], |class| class.events.as_slice())
}

/// Whether the engine does its own `event` (`show`, `turn_off`, `play`...) on
/// `of`: not when the object's class says it answers that name itself. Its
/// meaning then replaces the engine's, as the dropdown shows it (a monster's
/// `hide` going to a hiding place doesn't also turn it invisible); its
/// `on_event` is told either way. Unreal: a subclass overriding a function.
pub(crate) fn engine_answers(world: &World, of: Entity, event: &str) -> bool {
    !class_events(world, of).iter().any(|e| e.name == event)
}

/// The engine's own events arriving this frame: what they say is done, unless
/// the object's class answers that name itself ([`engine_answers`]); the class
/// is told as ever. Sounds answer theirs in `sound`.
fn answer_built_in_events(world: &mut World) {
    for (to, event) in due_events(world) {
        if !engine_answers(world, to, &event) {
            continue;
        }
        match event.as_str() {
            "show" | "hide" if is_object(world, to) => {
                senses::show(world, to, event == "show", true);
            }
            "turn_on" | "turn_off" => {
                light::turn_on(world, to, event == "turn_on");
            }
            "toggle" => {
                let on = light::is_on(world, to);
                light::turn_on(world, to, !on);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "event_call_tests.rs"]
mod tests;
