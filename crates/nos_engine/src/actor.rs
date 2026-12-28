//! Game code: actor classes, in the style of Unreal. Guide: `docs/CODING.md`.
//!
//! An [`Actor`] is a struct with the events `on_begin`, `on_tick`, `on_event`
//! and `on_end`, which call the engine through members grouped by system
//! ([`group`], rule 16). Register it with `app.add_actor::<Door>()`, and the
//! editor can attach it to any level object and edit its fields.
//!
//! While editing, an object only stores the class name and the changed fields
//! ([`ActorData`]). The struct itself exists between Play and Stop, and Stop
//! undoes whatever actors did to the level.

use std::{collections::BTreeMap, sync::Arc};

use bevy::{
    ecs::{
        component::{ComponentId, Mutable},
        entity_disabling::Disabled,
    },
    prelude::*,
};
use ron::Value;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

mod attach;
pub mod class_fields;
pub mod cpp;
pub(crate) mod cpp_game;
pub mod data;
mod data_text;
mod event_call;
mod hot_reload;
mod field_info;
mod field_list;
mod filters;
mod game_values;
mod forces;
pub mod game_classes;
pub mod group;
mod hearing;
mod hits;
mod light;
mod looking;
mod object_ref;
mod overlaps;
mod perception;
mod routines;
mod senses;
mod sequences;
pub(crate) mod sky;
mod subtitles;
mod timers;
pub(crate) mod see_through;

pub use class_fields::{ClassField, ClassFields, FieldType, FieldValue};
/// `#[derive(ClassFields)]`, which every [`Actor`] needs (the trait and the
/// derive share the name, as serde's `Serialize`).
pub use nos_derive::ClassFields;
pub use data::{read_data_again, DataAppExt, DataAsset, DataAssets, DataKind, DataPlugin, DataRef, DataRegistry, GameData, DATA_EXTENSION};
pub use data_text::DataText;
pub use event_call::{answered_by, EventCall, EventInfo, EventList};
pub(crate) use event_call::engine_answers;
pub use field_info::{display_name, AssetKind, FieldInfo, Fields, Unit};
pub use field_list::FieldList;
pub use hearing::{Hearing, Noise};
pub use perception::{HearingSense, Perception, Sense, SightSense, Stimulus};
pub use looking::{Bounds, Hit};
pub use object_ref::{AnyObject, ObjectRef};
pub(crate) use object_ref::{name_slots, name_trouble, object_fields};
pub use attach::{
    attach_points_of, component_place_kept, level_offset, mobility_warning, place_kept_attached, place_of_part, place_of_point, places_of_points, AttachRule, AttachRules,
    PointPlace,
};
pub(crate) use attach::{attach_component, attach_waiting, component_parent, detach_component, promote_components_on, detach_from, level_place, parts_of_model, set_attached_place, set_level_attach, wait_to_attach, Attached};
pub(crate) use looking::{cast, world_transform};
pub use routines::{ConditionFunction, Routine, RoutineHandle};
pub use subtitles::Subtitle;
pub use timers::{TimerFunction, TimerHandle};

pub use group::LogLevel;

use crate::{
    frame_timing::{PartKind, PartTimer},
    nav::MoveEnd,
    pause::{self, not_held, not_paused},
    level::{apply_object, object_data, set_marker, LevelObjectData},
    render::{
        lighting::CastsNoShadow,
        screen_effect::{ScreenEffects, ScreenEffectsFromPlay},
        LightGroups,
    },
    shadows::BlobShadow,
    EngineMode,
};

pub struct ActorPlugin;

impl Plugin for ActorPlugin {
    fn build(&self, app: &mut App) {
        attach::build(app);
        // The level remembered for Stop as play starts, the game's state kept and put back.
        crate::game_state::build(app);
        event_call::build(app);
        app.add_plugins(data::DataPlugin);
        game_values::build(app);
        game_classes::build(app);
        hearing::build(app);
        hits::build(app);
        light::build(app);
        overlaps::build(app);
        perception::build(app);
        routines::build(app);
        senses::build(app);
        sequences::build(app);
        sky::build(app);
        subtitles::build(app);
        timers::build(app);
        see_through::build(app);
        // Play begins once a level's files are read; levels opened from game code.
        crate::level::opening::build(app);
        app.init_resource::<ActorRegistry>()
            .init_resource::<ActorEvents>()
            .configure_sets(
                Update,
                (
                    PlaySet::Begin,
                    PlaySet::Input,
                    PlaySet::Actors,
                    PlaySet::Movement,
                    PlaySet::Hits,
                    PlaySet::Overlaps,
                    PlaySet::Camera,
                )
                    .chain()
                    .run_if(in_state(EngineMode::Playing))
                    // Nothing of the game runs while the editor holds it.
                    .run_if(not_held),
            )
            // What moves by itself stands still while the game is paused, and before
            // the level's play has begun.
            .configure_sets(
                Update,
                (PlaySet::Movement, PlaySet::Hits, PlaySet::Overlaps).run_if(not_paused).run_if(crate::level::opening::level_loaded),
            )
            .configure_sets(
                OnExit(EngineMode::Playing),
                (
                    StopSet::Revive,
                    StopSet::EndPlay,
                    StopSet::Cleanup,
                    StopSet::Restore,
                )
                    .chain(),
            )
            .add_systems(OnEnter(EngineMode::Playing), start_play_clock)
            .add_systems(
                Update,
                (remember_level, game_classes::start_game_classes, create_actors, deliver_events).chain().in_set(PlaySet::Begin),
            )
            .add_systems(
                OnExit(EngineMode::Playing),
                (
                    revive_destroyed.in_set(StopSet::Revive),
                    restore_level.in_set(StopSet::Restore),
                    remove_play_effects.in_set(StopSet::Cleanup),
                ),
            );
    }
}

/// When play started, in `Time`'s seconds: `world.time_seconds` counts from it.
#[derive(Resource)]
struct PlayStarted(f32);

fn start_play_clock(mut commands: Commands, time: Res<Time>) {
    commands.insert_resource(PlayStarted(time.elapsed_secs()));
}

/// Screen effects game code put on cameras go when play stops.
fn remove_play_effects(mut commands: Commands, cameras: Query<Entity, With<ScreenEffectsFromPlay>>) {
    for camera in &cameras {
        commands.entity(camera).remove::<(ScreenEffects, ScreenEffectsFromPlay)>();
    }
}

/// Order of a frame while playing.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaySet {
    Begin,
    /// Keyboard and mouse are turned into what the player's pawn should do.
    Input,
    /// `on_begin`, `on_event` and `on_tick` of every actor.
    Actors,
    /// Characters walk.
    Movement,
    /// Solid things that started touching, this frame's physics steps and
    /// movement: `on_hit`.
    Hits,
    /// What is in each collision volume: `on_overlap_begin` and `on_overlap_end`.
    Overlaps,
    Camera,
}

/// Order of things when play stops.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StopSet {
    /// Destroyed objects come back.
    Revive,
    /// Every actor's `on_end`.
    EndPlay,
    Cleanup,
    Restore,
}

/// A class of game object, like a C++ class deriving from Unreal's `AActor`.
/// See `docs/CODING.md`.
///
/// Derive `Component, Default, Serialize, Deserialize, ClassFields` and add
/// `#[serde(default)]`: [`ClassFields`] says each field's kind and gives the
/// `///` comment above it as its tooltip. To build on another class, require it:
/// `#[require(Character)]` (C++: `class Stalker : public nos::Character`).
/// Its events get the [`ActorContext`], whose groups reach the engine.
#[allow(unused_variables)]
pub trait Actor:
    Component<Mutability = Mutable> + Default + Serialize + DeserializeOwned + ClassFields
{
    /// Set to false if the class has no `on_tick`, to save the call (Unreal:
    /// `PrimaryActorTick.bCanEverTick`).
    const TICKS: bool = true;

    /// Set to true for a class whose `on_tick` also runs while the game is
    /// paused (`ctx.world().set_paused`): a pause menu that reads the key that
    /// closes it. Its `dt` is the frame's seconds as ever, and it reads the
    /// input actions then, which others don't; its timers and routines wait.
    /// Unreal: `PrimaryActorTick.bTickEvenWhenPaused`.
    const TICKS_WHEN_PAUSED: bool = false;

    /// Set to true for a class that goes on a component of an object (Properties'
    /// Components list, + Add, `ctx.components().add`), not on an object itself: so
    /// one object holds several classes. It runs on the component, which is
    /// `ctx.me()`; `ctx.components().owner_of(ctx.me())` is its object. The
    /// components of an object begin (`on_begin`) before the object's own class, as
    /// Unreal's components' `BeginPlay` runs in their actor's, before its own.
    /// Unreal: a class deriving from `UActorComponent` (a `USceneComponent`, as ours
    /// have a place) rather than `AActor`; C++: deriving from `nos::Component`.
    const COMPONENT: bool = false;

    /// Says more about its fields for Details: a tooltip (where the `///`
    /// comment above the field isn't the one wanted), a unit, limits, an edit
    /// condition, an asset kind, a name shown ([`FieldInfo`]). Unreal: the
    /// `meta` of each field's `UPROPERTY`.
    ///
    /// ```ignore
    /// fn fields(f: &mut Fields) {
    ///     f.field("range").tooltip("How far it lights.").units(Unit::Metres).clamp_min(0.0);
    ///     f.field("buzz_sound").asset(AssetKind::Sound);
    /// }
    /// ```
    fn fields(f: &mut Fields) {}

    /// Says which events its `on_event` answers, each with what it does, so
    /// Properties offers them in an [`EventCall`]'s dropdown (and
    /// `ctx.events().answered_by` gives them). One of the engine's own names
    /// (`hide`, `turn_off`, `play`...) listed here is the class's in place of the
    /// engine's: the engine does nothing for it. Unreal: the class's
    /// `UFUNCTION(BlueprintCallable)` functions; Godot: a script's methods.
    ///
    /// ```ignore
    /// fn answers(e: &mut EventList) {
    ///     e.add("open", "Opens it, unless it's locked");
    /// }
    /// ```
    fn answers(e: &mut EventList) {}

    /// Once, when play starts or the actor is spawned. Unreal: `AActor::BeginPlay`.
    fn on_begin(&mut self, ctx: &mut ActorContext) {}
    /// Every frame; `dt` is the seconds since the last one. Not while the game
    /// is paused, but with [`Actor::TICKS_WHEN_PAUSED`]. Unreal: `AActor::Tick`.
    fn on_tick(&mut self, ctx: &mut ActorContext, dt: f32) {}
    /// Something sent it an event with `ctx.events().send`. Unreal has no one
    /// event for it (custom events, interfaces).
    ///
    /// Also the events put on a clip of its model in the Model tab, as the clip plays
    /// past them ([`crate::anim::events`]): `from` is the object whose clip it is, so
    /// `ctx.me()` for its own model, or the part of it without a class of its own that
    /// the model is on. Unreal: `AnimNotify_...`.
    fn on_event(&mut self, ctx: &mut ActorContext, name: &str, from: Entity) {}
    /// When play stops or the actor is removed. Unreal: `AActor::EndPlay`.
    fn on_end(&mut self, ctx: &mut ActorContext) {}
    /// A move from `ctx.nav().move_to` ended: arrived, blocked or stopped. For
    /// classes built on [`Character`](crate::character::Character). Unreal: `AAIController::OnMoveCompleted`.
    fn on_move_done(&mut self, ctx: &mut ActorContext, how: MoveEnd) {}
    /// A move from `ctx.nav().move_to` came to an object set as a Navigation Link
    /// (Properties > Collision, or `ctx.nav().set_navigation_link`): `link`, a door
    /// across the way. Told once per link each move, a little before it would touch
    /// it. The move goes on unless this pauses it (`ctx.nav().pause()`, then
    /// `resume()` once the door is open, or `stop()`). For classes built on
    /// [`Character`](crate::character::Character). Unreal: `ANavLinkProxy::OnSmartLinkReached`
    /// (told to the link there), `INavLinkCustomInterface::OnLinkMoveStarted`.
    fn on_move_reached_link(&mut self, ctx: &mut ActorContext, link: Entity) {}
    /// Something came into the collision volume on this actor's object
    /// ([`CollisionVolume`](crate::volume::CollisionVolume)): `other` is that
    /// object. Unreal: `AActor::NotifyActorBeginOverlap`.
    fn on_overlap_begin(&mut self, ctx: &mut ActorContext, other: Entity) {}
    /// Something left the volume, or was removed while in it. Unreal:
    /// `AActor::NotifyActorEndOverlap`.
    fn on_overlap_end(&mut self, ctx: &mut ActorContext, other: Entity) {}
    /// Something came into one of the collision volumes of this actor's object:
    /// `component` is which (one of its components, or `ctx.me()` for its own
    /// volume), `other` what came in. Told for each volume, before
    /// [`on_overlap_begin`](Actor::on_overlap_begin), which is told only for the
    /// first of them. Unreal: `UPrimitiveComponent::OnComponentBeginOverlap`, with
    /// its `OverlappedComponent`.
    fn on_component_overlap_begin(&mut self, ctx: &mut ActorContext, component: Entity, other: Entity) {}
    /// Something left one of its object's volumes, or was removed while in it, or
    /// the component was removed (`ctx.components().remove`) while it was in it:
    /// told before [`on_overlap_end`](Actor::on_overlap_end), which waits until
    /// it's in none. Unreal: `UPrimitiveComponent::OnComponentEndOverlap`.
    fn on_component_overlap_end(&mut self, ctx: &mut ActorContext, component: Entity, other: Entity) {}
    /// This actor's object and a solid thing hit each other (both are told),
    /// once as they start touching, not every frame they touch: `other` is
    /// that object (a wall or floor of the level too), `point` where they
    /// touched, `normal` the way `other` pushed this one (away from its
    /// surface, length 1), and `impulse` how hard, in newton-seconds (0 when
    /// a character's own walking is stopped: it's moved, not pushed). For
    /// objects that simulate physics and characters, and what they hit.
    /// Unreal: `AActor::NotifyHit`, `UPrimitiveComponent::OnComponentHit`.
    fn on_hit(&mut self, ctx: &mut ActorContext, other: Entity, point: Vec3, normal: Vec3, impulse: f32) {}
    /// This actor's object fell below the level's kill height (Level Settings >
    /// World > Kill height): once as it falls below, again only after it was
    /// above it. For characters and objects that simulate physics. Unless a
    /// class does something else (puts the player back where it began), it's
    /// removed, as by `ctx.world().despawn`, until play stops. Unreal:
    /// `AActor::FellOutOfWorld`, whose own also destroys it.
    fn on_fell_out_of_level(&mut self, ctx: &mut ActorContext) {
        let me = ctx.me();
        ctx.world().despawn(me);
    }
    /// This actor's object (or component) listens (`ctx.hearing().set_range`) and
    /// heard a noise made with `ctx.hearing().emit`: where, how loud it was made,
    /// who made it, its tag ([`Noise`]). Once per noise, never one it made itself;
    /// after the frame's movement. Unreal: `UPawnSensingComponent::OnHearNoise`.
    fn on_noise_heard(&mut self, ctx: &mut ActorContext, noise: &Noise) {}
    /// Something this actor's object perceives (Properties > Perception, or
    /// `ctx.perception()`) was sensed or lost by one of its senses: what, which
    /// sense, sensed or lost, where, how strongly ([`Stimulus`]). Sight tells as a
    /// pawn comes into view and as it leaves it; hearing each noise heard, and its
    /// maker lost once nothing more is heard of it for a while. After the frame's
    /// movement. Unreal: `UAIPerceptionComponent::OnTargetPerceptionUpdated`.
    fn on_perception_changed(&mut self, ctx: &mut ActorContext, stimulus: &Stimulus) {}
    /// A sequence this actor started (`ctx.sequences().play`) came to its end, or was
    /// skipped to it (`skip_to_end`); not one stopped (`stop`). `player` is what
    /// `play` gave, gone by now. Unreal: `UMovieSceneSequencePlayer::OnFinished`.
    fn on_sequence_finished(&mut self, ctx: &mut ActorContext, player: Entity) {}
    /// A line of subtitles to show, told to every class: a voice line's (a sound with
    /// subtitle lines in its import settings, played from anywhere) as it gets to it,
    /// or a sequence's own; for how many seconds, by which voice and from which object
    /// ([`Subtitle`]). One with no text takes that voice's line off before its time
    /// (it was stopped). The engine shows nothing itself: a game's widget does.
    /// Unreal: `UAudioComponent::OnQueueSubtitles`.
    fn on_subtitle(&mut self, ctx: &mut ActorContext, subtitle: &Subtitle) {}
}

/// The class attached to a level object, and the fields that differ from the
/// class's defaults. Saved with the level.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActorData {
    pub class: String,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
}

impl ActorData {
    pub fn new(class: impl Into<String>) -> Self {
        Self {
            class: class.into(),
            fields: default(),
        }
    }

    /// Sets a field from text as it would be typed in code: `2.5`, `true`,
    /// `"text"`.
    pub fn set(&mut self, field: &str, value: &str) -> Result<(), String> {
        let value = ron::from_str(value).map_err(|e| e.to_string())?;
        self.fields.insert(field.into(), value);
        Ok(())
    }

    /// Its fields that are text, such as the paths of sounds, and the texts in
    /// its fields that are arrays (a list of sounds).
    pub fn texts_mut(&mut self) -> impl Iterator<Item = &mut String> {
        field_list::texts_mut(&mut self.fields)
    }

    /// The names in its fields that name another object of the level (the
    /// class's [`ActorClass::objects`]), also in arrays of them, and the objects
    /// of its event calls ([`FieldList::calls`]): what a rename of that object
    /// changes.
    pub fn object_names_mut<'a>(&'a mut self, class: &'a ActorClass) -> impl Iterator<Item = &'a mut String> + 'a {
        self.fields.iter_mut().flat_map(|(name, value)| {
            let call = class.calls.contains(name);
            let slots = if call || class.objects.contains_key(name) { object_ref::name_slots(value, call) } else { Vec::new() };
            slots.into_iter().filter_map(|slot| match slot {
                Value::String(name) => Some(name),
                _ => None,
            })
        })
    }

    fn create<T: Actor>(&self) -> Result<T, String> {
        if self.fields.is_empty() {
            return Ok(T::default());
        }
        let fields = self.fields.iter().map(|(k, v)| (Value::String(k.clone()), v.clone()));
        Value::Map(fields.collect())
            .into_rust()
            .map_err(|e| e.to_string())
    }
}

/// What kind of value a class field (or each element of an array field) holds:
/// what Details shows for it. Unreal: the field's `FProperty` class
/// (`FFloatProperty`, `FIntProperty`, `FBoolProperty`, `FStrProperty`,
/// `FObjectProperty`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// `f32` in Rust, `float` in C++.
    Float,
    /// A whole number: `i32` in Rust, `int` in C++.
    Int,
    Bool,
    /// `String` in Rust, `std::string` in C++.
    Text,
    /// Another object of the level, saved by its name: [`ObjectRef`] in Rust,
    /// `nos::Entity` in C++ (Unreal: `TObjectPtr<AActor>`).
    Object,
    /// A data asset of `assets/`, saved by its file's path: [`DataRef`] in Rust,
    /// `nos::DataRef<T>` in C++ (Unreal: `TObjectPtr<UItemData>`).
    Data,
    /// Another object of the level and one of its events, saved as
    /// `{"object": name, "event": name}`: [`EventCall`] in Rust, `nos::EventCall`
    /// in C++ (Unity: a `UnityEvent`'s persistent call).
    EventCall,
}

/// An actor class: its fields ([`FieldList`], also reached as the class's own:
/// `class.defaults`), and how to make and call one.
pub struct ActorClass {
    pub fields: FieldList,
    /// The events it says it answers ([`Actor::answers`], C++ `answers`), for an
    /// event call's dropdown.
    pub events: Vec<EventInfo>,
    /// It goes on an object's components, not on an object ([`Actor::COMPONENT`],
    /// C++ `nos::Component`): what + Add offers, not an object's Class.
    pub component: bool,
    /// Its objects become pawns as play starts (a Rust class with
    /// `#[require(Pawn)]` or `#[require(Character)]`, a C++ `nos::Pawn` or
    /// `nos::Character`; Unreal: an `APawn` subclass): while editing, before they
    /// are, what's made of the level leaves them out as play does (the navigation
    /// mesh: as Unreal's pawns, they don't affect navigation).
    pub pawn: bool,
    insert: Inserter,
    end: fn(&mut World, Entity),
    /// Runs one of its events on an object of the class.
    call: fn(&mut World, Entity, Call),
    /// Runs `on_begin` of one of its objects that hasn't begun.
    begin: fn(&mut World, Entity),
}

impl std::ops::Deref for ActorClass {
    type Target = FieldList;

    fn deref(&self) -> &FieldList {
        &self.fields
    }
}

impl ActorClass {
    /// Whether the field `name` of an object with these fields can be edited:
    /// its edit condition ([`FieldInfo::edit_condition`]) is met, or it has
    /// none. Unreal: `UObject::CanEditChange`, from the `EditCondition`.
    pub fn can_edit(&self, name: &str, data: &ActorData) -> bool {
        self.fields.editable(name, &data.fields)
    }

    /// Drops the fields of `data` this class doesn't have, or that hold another
    /// kind of value than its own (a number where it now has a text); every
    /// other field keeps its value. Gives the names of those dropped, in order.
    /// What a class changed by a Hot Reload does to the objects placed with it
    /// ([`reload_cpp_game`](cpp::reload_cpp_game)); a field it has gained has
    /// its default, as fields the level doesn't mention do. Unreal: the values
    /// copied by name when objects are made again after a reload
    /// (`UEngine::CopyPropertiesForUnrelatedObjects`).
    pub fn fit(&self, data: &mut ActorData) -> Vec<String> {
        let dropped: Vec<String> =
            data.fields.iter().filter(|(name, value)| !self.fits(name, value)).map(|(name, _)| name.clone()).collect();
        for name in &dropped {
            data.fields.remove(name);
        }
        dropped
    }
}

/// Puts a class's struct on an entity, made from its [`ActorData`].
type Inserter = Arc<dyn Fn(&mut EntityWorldMut, &ActorData) -> Result<(), String> + Send + Sync>;

/// All registered classes, by name.
#[derive(Resource, Default)]
pub struct ActorRegistry(pub BTreeMap<String, ActorClass>);

pub trait ActorAppExt {
    /// Makes an actor class available to levels and the editor, under the
    /// struct's name.
    fn add_actor<T: Actor>(&mut self) -> &mut Self;
}

impl ActorAppExt for App {
    fn add_actor<T: Actor>(&mut self) -> &mut Self {
        let name = class_name::<T>();
        // `#[require(Pawn)]`, directly or through another component (`Character` requires it).
        let world = self.world_mut();
        let (own, pawn) = (world.register_component::<T>(), world.register_component::<crate::character::Pawn>());
        let pawn = world.components().get_info(own).is_some_and(|info| info.required_components().iter_ids().any(|id| id == pawn));
        let class = ActorClass {
            fields: FieldList::of_rust::<T>(&name, T::fields),
            events: {
                let mut events = EventList::default();
                T::answers(&mut events);
                events.list
            },
            insert: Arc::new(|entity, data| {
                entity.insert(data.create::<T>()?);
                Ok(())
            }),
            component: T::COMPONENT,
            pawn,
            end: end_actor::<T>,
            begin: |world, e| begin_actor(world, e, &rust_driver::<T>()),
            call: call_rust::<T>,
        };
        self.init_resource::<ActorRegistry>();
        add_class(self.world_mut(), name, class);
        self.add_systems(Update, run_actors::<T>.in_set(PlaySet::Actors))
            .add_systems(
                OnExit(EngineMode::Playing),
                end_all_actors::<T>.in_set(StopSet::EndPlay),
            )
    }
}

/// Puts a class in the registry; a second of the same name is said, as objects
/// of both become the last.
fn add_class(world: &mut World, name: String, class: ActorClass) {
    if world.resource_mut::<ActorRegistry>().0.insert(name.clone(), class).is_some() {
        warn!("The game has two classes called {name}: only the last one added is used");
    }
}

fn class_name<T>() -> String {
    let path = std::any::type_name::<T>();
    path.rsplit("::").next().unwrap_or(path).to_owned()
}

struct Event {
    to: Entity,
    from: Entity,
    name: String,
}

/// Events on their way. Those sent this frame arrive together next frame.
#[derive(Resource, Default)]
pub(crate) struct ActorEvents {
    waiting: Vec<Event>,
    due: Vec<Event>,
}

impl ActorEvents {
    /// Calls `on_event` of `to` next frame, as if `from` sent it.
    pub(crate) fn send(&mut self, to: Entity, from: Entity, name: &str) {
        self.waiting.push(Event { to, from, name: name.to_owned() });
    }
}

fn deliver_events(mut events: ResMut<ActorEvents>) {
    let events = &mut *events;
    events.due = std::mem::take(&mut events.waiting);
}

/// The events that arrive this frame, for things that aren't actors.
pub(crate) fn due_events(world: &World) -> Vec<(Entity, String)> {
    let events = world.resource::<ActorEvents>();
    events.due.iter().map(|e| (e.to, e.name.clone())).collect()
}

#[cfg(test)]
pub(crate) fn send_event(world: &mut World, to: Entity, name: &str) {
    world.resource_mut::<ActorEvents>().send(to, to, name);
}

/// How a level object was before play, to put it back on Stop.
#[derive(Component)]
struct BeforePlay(LevelObjectData);

/// What a part of an object (a mesh of its model) had before game code changed it
/// while playing, to put it back on Stop: its object's [`BeforePlay`] doesn't know it.
#[derive(Component)]
struct PartBeforePlay {
    casts_shadow: bool,
    light_groups: Option<LightGroups>,
    visibility: Option<Visibility>,
    /// Only if it was moved by [`set_part_transform`].
    transform: Option<Transform>,
}

/// Keeps what `entity` has now for Stop ([`PartBeforePlay`]), the first time it's
/// about to be changed and if nothing else puts it back.
fn remember_part(entity: &mut EntityWorldMut) {
    if entity.contains::<BeforePlay>() || entity.contains::<PartBeforePlay>() || entity.contains::<SpawnedInPlay>() {
        return;
    }
    let before = PartBeforePlay {
        casts_shadow: !entity.contains::<CastsNoShadow>(),
        light_groups: entity.get::<LightGroups>().copied(),
        visibility: entity.get::<Visibility>().copied(),
        transform: None,
    };
    entity.insert(before);
}

/// How `object` was as play started, which Stop puts back. Nothing while editing,
/// and for what isn't the level's: what the game made while playing, and parts of
/// objects. For tools (the editor's Keep Changes).
pub fn before_play(world: &World, object: Entity) -> Option<&LevelObjectData> {
    world.get::<BeforePlay>(object).map(|before| &before.0)
}

/// `object` as the level would keep it, as it is now: its place is the one in the
/// world also while it's attached to another (the level has no attached objects).
/// What only runs (speeds, timers, its class's own values) isn't in it, nor a class
/// the level's game gave it as play started (Level Settings > Game's player class:
/// its class is the one it had before). Nothing if it isn't an object. For tools
/// (the editor's Keep Changes).
pub fn object_as_placed(world: &World, object: Entity) -> Option<LevelObjectData> {
    let mut data = object_data(world.get_entity(object).ok()?)?;
    if world.get::<ChildOf>(object).is_some() {
        data.transform = (&looking::world_transform(world, object)).into();
    }
    if world.get::<game_classes::ClassFromGame>(object).is_some() {
        data.actor = world.get::<BeforePlay>(object).and_then(|before| before.0.actor.clone());
    }
    Some(data)
}

/// `object` is at `at` as play starts, not where the level has it: its class and
/// every other find it there from their first `on_begin`, and Stop puts it back. For
/// tools (the editor's Start Here), between editing and the first frame of play
/// (`OnTransition`). What physics moves starts there standing still, without its
/// start speed from Properties. False if it isn't an object of the level, or `at`
/// isn't a place.
/// Unreal: what `FRequestPlaySessionParams::StartLocation` does.
pub fn start_play_at(world: &mut World, object: Entity, at: Transform) -> bool {
    let Some(data) = world.get_entity(object).ok().and_then(object_data) else { return false };
    if !crate::teleport::teleport(world, object, at, false) {
        return false;
    }
    let mut entity = world.entity_mut(object);
    if !entity.contains::<BeforePlay>() {
        entity.insert(BeforePlay(data)); // before `remember_level` would take the new place
    }
    // Some of the engine reads this one, worked out only at the end of a frame.
    let mut places = vec![(object, GlobalTransform::from(looking::world_transform(world, object)))];
    while let Some((of, place)) = places.pop() {
        for part in world.get::<Children>(of).map(|parts| parts.to_vec()).unwrap_or_default() {
            if let Some(from_it) = world.get::<Transform>(part) {
                places.push((part, place.mul_transform(*from_it)));
            }
        }
        if let Some(mut global) = world.get_mut::<GlobalTransform>(of) {
            *global = place;
        }
    }
    true
}

/// Moves a part of an object (a mesh of its model), not the object itself, which
/// has its own data to go back to: while playing, until play stops. For tools
/// (Properties on a model's part).
pub fn set_part_transform(world: &mut World, part: Entity, to: Transform) {
    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|s| *s.get() == EngineMode::Playing);
    let Ok(mut part) = world.get_entity_mut(part) else { return };
    if playing {
        remember_part(&mut part);
        let was = part.get::<Transform>().copied();
        if let Some(mut before) = part.get_mut::<PartBeforePlay>() {
            before.transform = before.transform.or(was);
        }
    }
    part.insert(to);
}

/// Created by an actor while playing; gone on Stop.
#[derive(Component)]
pub(crate) struct SpawnedInPlay;

/// Game code made `e` while playing (an object, or a component added from code): it
/// isn't the level's, and goes on Stop.
pub(crate) fn spawned_in_play(world: &World, e: Entity) -> bool {
    world.get::<SpawnedInPlay>(e).is_some()
}

/// The class's struct was created (or failed to be). Lists the components that
/// came with it, which Stop removes.
#[derive(Component)]
struct ActorCreated(Vec<ComponentId>);

/// `on_begin` ran.
#[derive(Component)]
struct Begun;

/// Its class couldn't be made (there's none of that name, or it's a component's on an
/// object): it never begins, and nothing waits for it to.
#[derive(Component)]
pub(crate) struct ClassFailed;

/// Its class ticks while the game is paused too
/// ([`Actor::TICKS_WHEN_PAUSED`]); there once it has begun.
#[derive(Component)]
pub(crate) struct TicksWhenPaused;

/// Keeps each level object as it is for Stop ([`BeforePlay`]) now: as play starts,
/// before any `OnEnter(EngineMode::Playing)` system ([`crate::game_state`]).
pub(crate) fn remember_level_now(world: &mut World) {
    let _ = world.run_system_cached(remember_level);
}

/// Keeps each level object as it is for Stop ([`BeforePlay`]), once: every frame of
/// play for objects that come, and as play starts ([`remember_level_now`]).
#[allow(clippy::type_complexity)]
fn remember_level(
    world: &mut World,
    new: &mut QueryState<
        Entity,
        (crate::level::InLevel, Without<BeforePlay>, Without<SpawnedInPlay>),
    >,
) {
    let new: Vec<Entity> = new.iter(world).collect();
    for e in new {
        let mut entity = world.entity_mut(e);
        if let Some(data) = object_data(entity.as_readonly()) {
            entity.insert(BeforePlay(data));
        }
    }
}

fn revive_destroyed(
    world: &mut World,
    disabled: &mut QueryState<Entity, With<Disabled>>,
) {
    let disabled: Vec<Entity> = disabled.iter(world).collect();
    for e in disabled {
        let mut entity = world.entity_mut(e);
        entity.remove::<Disabled>();
        // Its shadow was cleaned up; adding this again makes a new one.
        if let Some(blob) = entity.take::<BlobShadow>() {
            entity.insert(blob);
        }
    }
    *world.resource_mut::<ActorEvents>() = default();
}

fn restore_level(
    world: &mut World,
    spawned: &mut QueryState<Entity, With<SpawnedInPlay>>,
    before: &mut QueryState<(Entity, &BeforePlay)>,
    parts: &mut QueryState<Entity, With<PartBeforePlay>>,
) {
    let spawned: Vec<Entity> = spawned.iter(world).collect();
    for e in spawned {
        if let Ok(entity) = world.get_entity_mut(e) {
            entity.despawn();
        }
    }
    // Before the objects: one that's made anew has new parts.
    let parts: Vec<Entity> = parts.iter(world).collect();
    for e in parts {
        let mut part = world.entity_mut(e);
        let Some(before) = part.take::<PartBeforePlay>() else { continue };
        set_marker(&mut part, CastsNoShadow, !before.casts_shadow);
        match before.light_groups {
            Some(groups) => part.insert(groups),
            None => part.remove::<LightGroups>(),
        };
        if let Some(visibility) = before.visibility {
            part.insert(visibility);
        }
        if let Some(transform) = before.transform {
            part.insert(transform);
        }
    }
    let before: Vec<_> = before.iter(world).map(|(e, b)| (e, b.0.clone())).collect();
    for (e, data) in before {
        // (A material asked for in every slot of a model that never came: forgotten too.)
        world.entity_mut(e).remove::<(BeforePlay, crate::material::EverySlot)>();
        if object_data(world.entity(e)).as_ref() != Some(&data) {
            apply_object(world, e, &data);
        } else if !data.components.is_empty() {
            // What game code changed of a component (its light) isn't in its object's data.
            crate::level::components::set_components(world, e, &data.components);
        }
    }
}

/// Turns [`ActorData`] into the class's struct.
fn create_actors(
    world: &mut World,
    new: &mut QueryState<(Entity, &ActorData), Without<ActorCreated>>,
) {
    let new: Vec<_> = new.iter(world).map(|(e, data)| (e, data.clone())).collect();
    for (e, data) in new {
        data::warn_wrong_names(world, e, &data);
        // Names of other objects in its fields become those objects.
        let data = object_ref::find_objects(world, e, &data);
        let class = world.resource::<ActorRegistry>().0.get(&data.class).map(|c| (c.insert.clone(), c.component));
        let on_component = world.get::<crate::level::ObjectComponent>(e).is_some();
        let mut entity = world.entity_mut(e);
        let before: Vec<ComponentId> = entity.archetype().components().collect();
        let result = match class {
            // As Unreal keeps actor classes off components and component classes off actors.
            Some((_, false)) if on_component => Err("an object's class can't be a component's; left out".into()),
            Some((_, true)) if !on_component => Err("a component's class (nos::Component) can't be an object's; left out".into()),
            Some((insert, _)) => insert(&mut entity, &data),
            None => Err("no such class; is it registered with `add_actor`?".into()),
        };
        let mut added: Vec<ComponentId> = entity.archetype().components().collect();
        added.retain(|id| !before.contains(id));
        entity.insert(ActorCreated(added));
        if let Err(error) = result {
            entity.insert(ClassFailed);
            error!("Actor {} on {e}: {error}", data.class);
        }
    }
}

/// Calls `f` with the actor taken out of the world, so it can change both
/// itself and everything else.
fn with_actor<T: Actor>(
    world: &mut World,
    entity: Entity,
    f: impl FnOnce(&mut T, &mut ActorContext),
) {
    // Destroyed by itself or another actor this frame.
    if world.get_entity(entity).map_or(true, |e| e.contains::<Disabled>()) {
        return;
    }
    let Some(mut actor) = world.get_mut::<T>(entity).map(|mut a| std::mem::take(&mut *a)) else {
        return;
    };
    let mut ctx = ActorContext { ecs: world, entity };
    f(&mut actor, &mut ctx);
    if let Some(mut place) = world.get_mut::<T>(entity) {
        *place = actor;
    }
}

/// One event of an actor, whatever language its class is written in.
pub(crate) enum Call<'a> {
    Begin,
    Event(&'a str, Entity),
    /// With the seconds since the last frame.
    Tick(f32),
    End,
    MoveDone(MoveEnd),
    /// Its move came to a Navigation Link: that object.
    MoveReachedLink(Entity),
    /// Something came into its collision volume.
    OverlapBegin(Entity),
    /// Something left its collision volume.
    OverlapEnd(Entity),
    /// Something came into a volume of its object: which (a component, or its
    /// own), and what.
    ComponentOverlapBegin(Entity, Entity),
    /// Something left a volume of its object, or the volume was removed.
    ComponentOverlapEnd(Entity, Entity),
    /// It and a solid thing started touching: that object, where, the way it
    /// was pushed, how hard (newton-seconds).
    Hit { other: Entity, point: Vec3, normal: Vec3, impulse: f32 },
    /// It fell below the level's kill height.
    FellOutOfLevel,
    /// It listens and heard a noise.
    NoiseHeard(&'a Noise),
    /// Something it perceives was sensed or lost.
    PerceptionChanged(&'a Stimulus),
    /// A sequence it started ended: its player.
    SequenceFinished(Entity),
    /// A line of subtitles to show.
    Subtitle(&'a Subtitle),
    /// A timer of its own ran out, with the Rust function it calls (none for C++).
    Timer(TimerHandle, Option<&'a (dyn std::any::Any + Send + Sync)>),
    /// A button it gave a function with `widgets.on_clicked` was clicked, with
    /// that Rust function (none for C++).
    Clicked(Entity, Option<&'a (dyn std::any::Any + Send + Sync)>),
    /// The player changed a check box, slider or text box it gave a function
    /// with `widgets.on_check_changed`, `on_value_changed`, `on_text_changed` or
    /// `on_text_committed`: how, with that Rust function (none for C++).
    Changed(Entity, &'a crate::widget::WidgetSays, Option<&'a (dyn std::any::Any + Send + Sync)>),
    /// A console command it added (`console.add_command`) was typed: its name, the
    /// words after it, and the Rust function it calls (none for C++).
    ConsoleCommand(&'a str, &'a [String], Option<&'a (dyn std::any::Any + Send + Sync)>),
    /// A routine of its own is at a step that calls the class or asks it
    /// whether to go on: which routine, the step's number, the Rust class's
    /// `Routine` (none for C++), and where to say whether it goes on.
    RoutineStep(RoutineHandle, usize, Option<&'a (dyn std::any::Any + Send + Sync)>, &'a std::cell::Cell<bool>),
}

/// Runs an event of the actor on `e`, from outside its own events (the engine's
/// systems): nothing if it has no class or hasn't begun.
pub(crate) fn call_actor(world: &mut World, e: Entity, call: Call) {
    if world.get::<Begun>(e).is_none() {
        return;
    }
    let Some(class) = world.get::<ActorData>(e).map(|data| data.class.clone()) else {
        return;
    };
    let Some(run) = world.resource::<ActorRegistry>().0.get(&class).map(|c| c.call) else {
        return;
    };
    let _timed = PartTimer::start(PartKind::Class, || Some(class));
    run(world, e, call);
}

/// Times an object's class's calls as a part of the frame, for the Profiler
/// (only while parts are measured: [`crate::frame_timing`]).
fn time_class(world: &World, e: Entity) -> PartTimer {
    PartTimer::start(PartKind::Class, || world.get::<ActorData>(e).map(|data| data.class.clone()))
}

/// Tells the object on `e` it fell below the kill height
/// ([`Actor::on_fell_out_of_level`]), or, without a class, removes it as a
/// class would by default. False, and nothing done, if its class hasn't begun:
/// it's asked again next frame.
pub(crate) fn fell_out_of_level(world: &mut World, e: Entity) -> bool {
    if world.get::<ActorData>(e).is_none() {
        ActorContext { ecs: world, entity: e }.world().despawn(e);
        return true;
    }
    if world.get::<Begun>(e).is_none() {
        return false;
    }
    call_actor(world, e, Call::FellOutOfLevel);
    true
}

/// How to reach the actors of one class (Rust) or of all C++ classes.
pub(crate) struct Driver {
    pub call: fn(&mut World, Entity, Call),
    pub ticks: fn(&World, Entity) -> bool,
    pub ticks_when_paused: fn(&World, Entity) -> bool,
    /// Takes the class's struct off the entity.
    pub remove: fn(&mut EntityWorldMut),
}

fn call_rust<T: Actor>(world: &mut World, entity: Entity, call: Call) {
    with_actor::<T>(world, entity, |actor, ctx| match call {
        Call::Begin => actor.on_begin(ctx),
        Call::Event(name, from) => actor.on_event(ctx, name, from),
        Call::Tick(dt) => actor.on_tick(ctx, dt),
        Call::End => actor.on_end(ctx),
        Call::MoveDone(how) => actor.on_move_done(ctx, how),
        Call::MoveReachedLink(link) => actor.on_move_reached_link(ctx, link),
        Call::OverlapBegin(other) => actor.on_overlap_begin(ctx, other),
        Call::OverlapEnd(other) => actor.on_overlap_end(ctx, other),
        Call::ComponentOverlapBegin(component, other) => actor.on_component_overlap_begin(ctx, component, other),
        Call::ComponentOverlapEnd(component, other) => actor.on_component_overlap_end(ctx, component, other),
        Call::Hit { other, point, normal, impulse } => actor.on_hit(ctx, other, point, normal, impulse),
        Call::FellOutOfLevel => actor.on_fell_out_of_level(ctx),
        Call::NoiseHeard(noise) => actor.on_noise_heard(ctx, noise),
        Call::PerceptionChanged(stimulus) => actor.on_perception_changed(ctx, stimulus),
        Call::SequenceFinished(player) => actor.on_sequence_finished(ctx, player),
        Call::Subtitle(line) => actor.on_subtitle(ctx, line),
        Call::Timer(_, function) => {
            if let Some(function) = function.and_then(|f| f.downcast_ref::<TimerFunction<T>>()) {
                function(actor, ctx);
            }
        }
        Call::RoutineStep(_, index, steps, done) => {
            if let Some(steps) = steps {
                done.set(routines::run_rust_step(actor, ctx, steps, index));
            }
        }
        Call::ConsoleCommand(_, words, function) => {
            if let Some(function) = function.and_then(|f| f.downcast_ref::<crate::console::ConsoleFunction<T>>()) {
                function(actor, ctx, words);
            }
        }
        Call::Clicked(button, function) => {
            if let Some(function) = function.and_then(|f| f.downcast_ref::<crate::widget::ClickFunction<T>>()) {
                function(actor, ctx, button);
            }
        }
        Call::Changed(control, says, function) => {
            use crate::widget::{CheckFunction, CommitFunction, TextFunction, ValueFunction, WidgetSays, WidgetValue};
            let Some(function) = function else { return };
            match says {
                WidgetSays::Changed(WidgetValue::Checked(checked)) => {
                    if let Some(f) = function.downcast_ref::<CheckFunction<T>>() {
                        f(actor, ctx, control, *checked);
                    }
                }
                WidgetSays::Changed(WidgetValue::Number(value)) => {
                    if let Some(f) = function.downcast_ref::<ValueFunction<T>>() {
                        f(actor, ctx, control, *value);
                    }
                }
                WidgetSays::Changed(WidgetValue::Text(text)) => {
                    if let Some(f) = function.downcast_ref::<TextFunction<T>>() {
                        f(actor, ctx, control, text);
                    }
                }
                WidgetSays::Committed(text, how) => {
                    if let Some(f) = function.downcast_ref::<CommitFunction<T>>() {
                        f(actor, ctx, control, text, *how);
                    }
                }
                WidgetSays::Clicked => {}
            }
        }
    });
}

fn rust_driver<T: Actor>() -> Driver {
    Driver {
        call: call_rust::<T>,
        ticks: |_, _| T::TICKS,
        ticks_when_paused: |_, _| T::TICKS_WHEN_PAUSED,
        remove: |entity| {
            entity.remove::<T>();
        },
    }
}

fn run_actors<T: Actor>(world: &mut World, actors: &mut QueryState<(Entity, Has<Begun>), With<T>>) {
    let actors: Vec<_> = actors.iter(world).collect();
    let driver = rust_driver::<T>();
    for (e, has_begun) in actors {
        run_actor(world, e, has_begun, &driver);
    }
}

/// One frame of one actor: `on_begin` the first time, then events, its timers
/// that ran out, its routines and `on_tick`. While the game is paused, its
/// timers and routines wait, and only a class that asked to gets `on_tick`.
pub(crate) fn run_actor(world: &mut World, e: Entity, has_begun: bool, driver: &Driver) {
    let _timed = time_class(world, e);
    if !has_begun {
        // Not before its level's files are read (Unreal: BeginPlay once the map is loaded).
        if world.get_resource::<crate::level::opening::LevelLoading>().is_some_and(|l| l.is_loading()) {
            return;
        }
        begin_actor(world, e, driver);
    }
    let events: Vec<_> = world
        .resource::<ActorEvents>()
        .due
        .iter()
        .filter(|event| event.to == e)
        .map(|event| (event.name.clone(), event.from))
        .collect();
    for (name, from) in events {
        // Before `on_event`: a routine it starts there doesn't hear this one.
        world.resource_mut::<routines::Routines>().hear(e, &name);
        (driver.call)(world, e, Call::Event(&name, from));
    }
    let due = world.resource::<timers::Timers>().due_for(e);
    for handle in due {
        // Cancelled by an earlier call this frame: nothing.
        let Some(callback) = world.resource_mut::<timers::Timers>().start_call(handle) else { continue };
        // A routine's wait: the routine goes on below.
        if let Some(wake) = routines::as_wake(callback.as_deref()) {
            world.resource_mut::<routines::Routines>().wake(wake);
            continue;
        }
        (driver.call)(world, e, Call::Timer(handle, callback.as_deref()));
    }
    let paused = pause::frame_paused(world);
    if !paused {
        routines::run_routines(world, e, driver);
    }
    if (driver.ticks)(world, e) && (!paused || world.get::<TicksWhenPaused>(e).is_some()) {
        let dt = pause::frame_seconds(world);
        (driver.call)(world, e, Call::Tick(dt));
    }
}

/// `on_begin` of the actor on `e`, if it hasn't begun (another's may have begun it
/// this frame): first those of its object's components whose classes were made, as
/// Unreal's components' `BeginPlay` runs in their actor's, before its own.
pub(crate) fn begin_actor(world: &mut World, e: Entity, driver: &Driver) {
    if world.get::<Begun>(e).is_some() {
        return;
    }
    if world.get::<crate::level::ObjectComponent>(e).is_none() {
        for component in crate::level::components::component_entities(world, e) {
            let made = world.get::<ActorCreated>(component).is_some() && world.get::<ClassFailed>(component).is_none();
            let begun = world.get::<Begun>(component).is_some();
            let class = world.get::<ActorData>(component).map(|data| data.class.clone()).filter(|_| made && !begun);
            if let Some(begin) = class.and_then(|class| world.resource::<ActorRegistry>().0.get(&class).map(|c| c.begin)) {
                begin(world, component);
            }
        }
    }
    let when_paused = (driver.ticks_when_paused)(world, e);
    let Ok(mut entity) = world.get_entity_mut(e) else {
        return;
    };
    // Destroyed by a component's `on_begin`.
    if entity.contains::<Disabled>() {
        return;
    }
    entity.insert(Begun);
    if when_paused {
        entity.insert(TicksWhenPaused);
    }
    (driver.call)(world, e, Call::Begin);
}

/// Ends the class of a level object and those of its components (their `on_end`, as
/// [`end_actor_with`]), but `except`'s, whose struct may be in use: as it's removed
/// while playing. Unreal: `EndPlay` of an actor and its components.
pub(crate) fn end_object_classes(world: &mut World, object: Entity, except: Option<Entity>) {
    let mut ending = vec![object];
    ending.extend(crate::level::components::component_entities(world, object).into_iter().filter(|c| world.get::<Disabled>(*c).is_none()));
    for e in ending {
        if Some(e) != except && world.get::<ActorCreated>(e).is_some() {
            let class = world.get::<ActorData>(e).map(|d| d.class.clone());
            let registry = world.resource::<ActorRegistry>();
            if let Some(end) = class.and_then(|c| registry.0.get(&c)).map(|c| c.end) {
                end(world, e);
            }
        }
    }
}

/// Hides an object and everything under it from everything until play stops
/// ([`Disabled`]), its timers and routines gone, so Stop can bring it back as it was.
pub(crate) fn hide_until_stop(world: &mut World, object: Entity) {
    let mut stack = vec![object];
    while let Some(e) = stack.pop() {
        if let Some(children) = world.get::<Children>(e) {
            stack.extend(children.iter());
        }
        world.resource_mut::<timers::Timers>().clear_for(e);
        world.resource_mut::<routines::Routines>().clear_for(e);
        if let Ok(mut e) = world.get_entity_mut(e) {
            e.insert(Disabled);
        }
    }
}

fn end_actor<T: Actor>(world: &mut World, entity: Entity) {
    end_actor_with(world, entity, &rust_driver::<T>());
}

/// `on_end`, then clears its timers and routines (as Unreal's `AActor::EndPlay`)
/// and takes off what came with the class.
pub(crate) fn end_actor_with(world: &mut World, entity: Entity, driver: &Driver) {
    if world.get::<Begun>(entity).is_some() {
        let _timed = time_class(world, entity);
        (driver.call)(world, entity, Call::End);
    }
    world.resource_mut::<timers::Timers>().clear_for(entity);
    world.resource_mut::<routines::Routines>().clear_for(entity);
    if let Some(mut commands) = world.get_resource_mut::<crate::console::ConsoleCommands>() {
        commands.clear_for(entity);
    }
    if let Some(mut clicks) = world.get_resource_mut::<crate::widget::element::WidgetClicks>() {
        clicks.clear_for(entity);
    }
    if let Ok(mut entity) = world.get_entity_mut(entity) {
        match entity.take::<ActorCreated>() {
            // Also what the class is built on (Character...).
            Some(created) => {
                entity.remove_by_ids(&created.0);
            }
            None => (driver.remove)(&mut entity), // added by hand, not from `ActorData`
        }
        entity.remove::<(Begun, TicksWhenPaused)>();
    }
}

fn end_all_actors<T: Actor>(
    world: &mut World,
    actors: &mut QueryState<Entity, With<T>>,
) {
    let actors: Vec<Entity> = actors.iter(world).collect();
    for e in actors {
        end_actor::<T>(world, e);
    }
}

/// What an actor can do: itself, the player, other objects, through members
/// grouped by system ([`group`]): `ctx.transform().location()`,
/// `ctx.tags().has(door, "Open")`. In C++ the same groups are members of
/// `nos::Actor`. For anything they don't cover, [`ActorContext::ecs`] is the
/// whole Bevy world.
pub struct ActorContext<'w> {
    /// The whole Bevy world (Unreal: `GetWorld()`), for what the groups don't cover.
    pub ecs: &'w mut World,
    pub(crate) entity: Entity,
}

impl ActorContext<'_> {
    /// This actor's own object (C++: `self`; Unreal: `this`).
    pub fn me(&self) -> Entity {
        self.entity
    }

    /// A component of any entity, for the engine's own code; game code uses
    /// [`ActorContext::components`].
    pub(crate) fn get<C: Component>(&self, entity: Entity) -> Option<&C> {
        self.ecs.get::<C>(entity)
    }

    pub(crate) fn get_mut<C: Component<Mutability = Mutable>>(&mut self, entity: Entity) -> Option<Mut<'_, C>> {
        self.ecs.get_mut::<C>(entity)
    }

    fn send(&mut self, to: Entity, event: &str) {
        let from = self.entity;
        self.ecs.resource_mut::<ActorEvents>().send(to, from, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::Character,
        level::{collect_level, spawn_object, ObjectKind},
        testing::{run, stop, test_app},
    };

    /// Uses every callback and writes down what happened.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Probe {
        speed: f32,
        label: String,
        destroys: String,
        #[serde(skip)]
        ticks: u32,
    }

    #[derive(Resource, Default)]
    struct Log(Vec<String>);

    fn log(ctx: &mut ActorContext, text: impl Into<String>) {
        ctx.ecs.resource_mut::<Log>().0.push(text.into());
    }

    impl Actor for Probe {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            log(ctx, format!("begin {} {}", self.label, self.speed));
            ctx.timers().after(0.5, Probe::alarm);
        }
        fn on_tick(&mut self, ctx: &mut ActorContext, dt: f32) {
            self.ticks += 1;
            assert_eq!(dt, ctx.world().delta_seconds());
            let mut t = ctx.transform().get();
            t.translation.x += self.speed * dt;
            ctx.transform().set(t);
        }
        fn on_event(&mut self, ctx: &mut ActorContext, event: &str, _from: Entity) {
            log(ctx, format!("{event} {} after {} ticks", self.label, self.ticks));
            if let Some(target) = ctx.world().find(&self.destroys) {
                ctx.world().despawn(target);
                ctx.world().spawn(&LevelObjectData::new("Extra", Transform::IDENTITY, ObjectKind::Empty));
            }
        }
        fn on_end(&mut self, ctx: &mut ActorContext) {
            log(ctx, format!("end {}", self.label));
        }
    }

    impl Probe {
        /// Its timer: does what an event does.
        fn alarm(&mut self, ctx: &mut ActorContext) {
            let me = ctx.me();
            self.on_event(ctx, "alarm", me);
        }
    }

    /// Built on Character, so it brings a pawn along.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[require(Character)]
    struct Walker;

    impl Actor for Walker {
        fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
            ctx.motion().add_input(Vec3::X, 1.0);
        }
    }

    fn probe(name: &str, fields: &[(&str, Value)]) -> LevelObjectData {
        let mut actor = ActorData::new("Probe");
        actor.fields.insert("label".into(), Value::String(name.into()));
        for (key, value) in fields {
            actor.fields.insert((*key).into(), value.clone());
        }
        LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(actor)
    }

    fn app() -> App {
        let mut app = test_app(60.0);
        app.init_resource::<Log>().add_actor::<Probe>().add_actor::<Walker>();
        app
    }

    #[test]
    fn actors_live_from_play_to_stop() {
        let mut app = app();
        // Whole numbers must work for decimal fields, as typed in the editor.
        let data = probe("a", &[("speed", Value::Number(2.into()))]);
        let a = spawn_object(app.world_mut(), &data);
        run(&mut app, 0.1);
        send_event(app.world_mut(), a, "poke");
        run(&mut app, 0.9);
        assert!((app.world().get::<Transform>(a).unwrap().translation.x - 2.0).abs() < 0.1);
        let log = app.world().resource::<Log>().0.clone();
        assert_eq!(log[0], "begin a 2");
        assert!(log[1].starts_with("poke a after"), "{log:?}");
        assert!(log[2].starts_with("alarm a after 3"), "{log:?}");

        stop(&mut app);
        assert_eq!(app.world().resource::<Log>().0.last().unwrap(), "end a");
        assert!(app.world().get::<Probe>(a).is_none());
        assert_eq!(collect_level(app.world_mut(), "").objects, vec![data]);
    }

    #[test]
    fn spawning_a_class_there_is_none_of_gives_nothing() {
        let mut app = app();
        let me = spawn_object(app.world_mut(), &probe("me", &[]));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
        assert!(ctx.world().spawn(&probe("made", &[])).is_some());
        let unknown = LevelObjectData::new("bad", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("NoSuchClass"));
        assert!(ctx.world().spawn(&unknown).is_none(), "Unreal's SpawnActor gives null too");
        let plain = ctx.world().spawn(&LevelObjectData::new("plain", Transform::IDENTITY, ObjectKind::Empty));
        let names: Vec<String> = collect_level(app.world_mut(), "").objects.into_iter().map(|o| o.name).collect();
        assert_eq!(names, ["me", "made", "plain"], "nothing left of the one that failed");

        // A sound on an object that's gone (removed until Stop) doesn't play.
        let plain = plain.unwrap();
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
        let sound = || crate::sound::SoundSource::once("Sounds/x.wav");
        assert!(ctx.sound().play_with(sound(), crate::sound::SoundPlace::On(plain)).is_some());
        ctx.world().despawn(plain);
        assert!(ctx.sound().play_with(sound(), crate::sound::SoundPlace::On(plain)).is_none());
    }

    #[test]
    fn prefabs_spawn_where_they_are_put_and_go_on_stop() {
        let mut app = app();
        let me = spawn_object(app.world_mut(), &probe("me", &[]));
        let folder = std::env::temp_dir().join(format!("nos_spawn_prefab_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Pair.prefab.ron");
        let mut second = probe("second", &[]);
        second.transform.translation = [1.0, 2.0, 0.0];
        let unknown = LevelObjectData::new("bad", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("NoSuchClass"));
        crate::prefab::Prefab::new(vec![probe("first", &[]), second, unknown]).save(&file).unwrap();

        // A path in assets/ in a game; any path works the same.
        let at = Transform::from_xyz(5.0, 0.0, 5.0).with_rotation(Quat::from_rotation_y(std::f32::consts::PI));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
        let made = ctx.world().spawn_prefab(file.to_str().unwrap(), at);
        assert_eq!(made.len(), 2, "the one naming a class there's none of is left out");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
        assert!(ctx.world().spawn_prefab("No/Such.prefab.ron", at).is_empty());
        let place = |app: &App, e: Entity| app.world().get::<Transform>(e).unwrap().translation;
        assert_eq!(place(&app, made[0]), Vec3::new(5.0, 0.0, 5.0));
        assert!(place(&app, made[1]).abs_diff_eq(Vec3::new(4.0, 2.0, 5.0), 1e-5), "turned with it: {}", place(&app, made[1]));
        assert_eq!(app.world().get::<Name>(made[1]).unwrap().as_str(), "second");

        // Their classes begin next frame; everything made goes on Stop.
        run(&mut app, 0.1);
        let log = app.world().resource::<Log>().0.clone();
        assert!(log.iter().any(|l| l.starts_with("begin first")) && log.iter().any(|l| l.starts_with("begin second")), "{log:?}");
        stop(&mut app);
        assert!(made.iter().all(|e| app.world().get_entity(*e).is_err()));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn stop_undoes_destroying_and_spawning() {
        let mut app = app();
        let a = probe("a", &[("destroys", Value::String("b".into()))]);
        let b = probe("b", &[]).with_blob_shadow();
        let a_id = spawn_object(app.world_mut(), &a);
        let b_id = spawn_object(app.world_mut(), &b);
        run(&mut app, 1.0);
        let names = |app: &mut App| -> Vec<String> {
            let objects = collect_level(app.world_mut(), "").objects;
            objects.into_iter().map(|o| o.name).collect()
        };
        assert_eq!(names(&mut app), ["a", "Extra"]);
        assert!(app.world().resource::<Log>().0.contains(&"end b".to_string()));

        stop(&mut app);
        assert_eq!(collect_level(app.world_mut(), "").objects, vec![a, b]);
        assert!(app.world().get_entity(b_id).is_ok(), "same entity, so undo still finds it");

        // ...and play works again.
        app.world_mut().resource_mut::<Log>().0.clear();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.2);
        assert_eq!(app.world().resource::<Log>().0.len(), 2);
        assert!(app.world().get::<Probe>(a_id).is_some());
    }

    #[test]
    fn an_object_as_the_level_would_keep_it_and_as_it_was_before_play() {
        let mut app = app();
        stop(&mut app);
        let cup = LevelObjectData::new("Cup", Transform::from_xyz(1.0, 0.0, 0.0), ObjectKind::Empty);
        let tray = LevelObjectData::new("Tray", Transform::from_xyz(5.0, 1.0, 0.0), ObjectKind::Empty);
        let [cup_id, tray_id] = [&cup, &tray].map(|data| spawn_object(app.world_mut(), data));
        app.update();
        assert_eq!(before_play(app.world(), cup_id), None, "editing");
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: tray_id };
        ctx.transform().attach(cup_id, tray_id, Transform::from_xyz(0.0, 0.5, 0.0));
        let made = ctx.world().spawn(&LevelObjectData { name: "Made".into(), ..cup.clone() }).unwrap();
        let part = app.world_mut().spawn((Name::new("Handle"), Transform::default(), ChildOf(tray_id))).id();
        app.update();
        let world = app.world();
        assert_eq!(before_play(world, cup_id), Some(&cup));
        assert_eq!((before_play(world, made), before_play(world, part)), (None, None));
        let now = object_as_placed(world, cup_id).unwrap();
        assert_eq!(now.transform.translation, [5.0, 1.5, 0.0], "in the world, though it's attached");
        assert_eq!(object_as_placed(world, tray_id), Some(tray));
        assert_eq!(object_as_placed(world, part), None, "no object");
    }

    /// Says where the player is as it begins, and when they come into its volume.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    struct Watcher;

    impl Actor for Watcher {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let player = ctx.world().player_pawn().unwrap();
            let (at, pawn) = (ctx.transform().location_of(player).unwrap(), ctx.ecs.get::<crate::character::Pawn>(player).unwrap());
            let global = ctx.ecs.get::<GlobalTransform>(player).unwrap().translation();
            let text = format!("player at {} {}, turned {}", at.x, global.x, pawn.yaw);
            log(ctx, text);
        }
        fn on_overlap_begin(&mut self, ctx: &mut ActorContext, _other: Entity) {
            log(ctx, "came in");
        }
    }

    #[test]
    fn an_object_put_elsewhere_as_play_starts_was_never_at_its_own_place() {
        #[derive(Resource)]
        struct Elsewhere(Entity, Transform);
        let mut app = app();
        app.add_actor::<Watcher>();
        let put = |world: &mut World| {
            if let Some(Elsewhere(object, at)) = world.remove_resource() {
                assert!(start_play_at(world, object, at));
            }
        };
        app.add_systems(OnTransition { exited: EngineMode::Editing, entered: EngineMode::Playing }, put);
        stop(&mut app);
        spawn_object(app.world_mut(), &crate::testing::floor());
        // A volume right where the level has the player.
        let mut watcher = LevelObjectData::new("Watcher", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Watcher"));
        let filter = crate::collision::CollisionFilter::OVERLAP_CHARACTERS.to_owned();
        watcher.volume = Some(crate::volume::CollisionVolume { filter, ..default() });
        spawn_object(app.world_mut(), &watcher);
        let turned = Transform::from_rotation(Quat::from_rotation_y(0.7));
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", turned, ObjectKind::Player));
        app.update();
        let level = collect_level(app.world_mut(), "").objects;

        let play = |app: &mut App| {
            app.world_mut().resource_mut::<Log>().0.clear();
            app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
            for _ in 0..40 {
                app.update();
            }
            app.world().resource::<Log>().0.clone()
        };
        let there = Transform::from_xyz(12.0, 0.0, 3.0).with_rotation(Quat::from_rotation_y(0.5));
        app.insert_resource(Elsewhere(player, there));
        assert_eq!(play(&mut app), ["player at 12 12, turned 0.5"]);
        let now = app.world().get::<Transform>(player).unwrap();
        assert!(now.translation.distance(there.translation) < 0.05, "{}", now.translation);
        assert_eq!(before_play(app.world(), player).unwrap().transform, (&turned).into(), "as the level has it");
        stop(&mut app);
        assert_eq!(collect_level(app.world_mut(), "").objects, level);

        // Played the usual way, they're in it.
        let log = play(&mut app);
        assert!(log.len() == 2 && log[0].starts_with("player at 0 0") && log[1] == "came in", "{log:?}");
        // Not a place, or not an object.
        assert!(!start_play_at(app.world_mut(), player, Transform::from_translation(Vec3::NAN)));
        assert!(!start_play_at(app.world_mut(), Entity::PLACEHOLDER, there));
    }

    #[test]
    fn classes_build_on_character() {
        let mut app = app();
        let data = LevelObjectData::new("w", Transform::IDENTITY, ObjectKind::Mannequin)
            .with_actor(ActorData::new("Walker"));
        let w = spawn_object(app.world_mut(), &data);
        let floor = crate::testing::floor();
        spawn_object(app.world_mut(), &floor);
        for _ in 0..2 {
            run(&mut app, 1.5);
            let at = app.world().get::<Transform>(w).unwrap().translation;
            assert!(at.x > 4.0 && at.y.abs() < 0.01, "{at}");
            stop(&mut app);
            assert!(app.world().get::<Character>(w).is_none());
            assert_eq!(collect_level(app.world_mut(), "").objects, vec![data.clone(), floor.clone()]);
            app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        }
    }

    #[test]
    fn objects_found_by_their_tags() {
        let mut app = app();
        let tagged = |name: &str, tags: &[&str]| LevelObjectData {
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty)
        };
        let red = spawn_object(app.world_mut(), &tagged("Red key", &["Pickup", "Item.Key.Red"]));
        let door = spawn_object(app.world_mut(), &tagged("Door", &["Door"]));
        let blue = spawn_object(app.world_mut(), &tagged("Blue key", &["Item.Key.Blue"]));
        let world = app.world_mut();
        let mut ctx = ActorContext { ecs: world, entity: door };
        assert!(ctx.tags().has(red, "Item.Key") && ctx.tags().has(red, "Pickup"));
        assert!(!ctx.tags().has(door, "Item") && !ctx.tags().has(Entity::PLACEHOLDER, "Door"));
        assert_eq!(ctx.tags().all(red), ["Pickup", "Item.Key.Red"]);
        assert!(ctx.tags().all(Entity::PLACEHOLDER).is_empty());
        assert_eq!(ctx.world().all_with_tag("Item.Key"), [red, blue], "in the Outliner's order");
        assert_eq!(ctx.world().first_with_tag("Item"), Some(red));
        assert_eq!(ctx.world().first_with_tag("Candle"), None);
        ctx.world().despawn(red);
        assert_eq!(ctx.world().all_with_tag("Item.Key"), [blue], "removed ones aren't found");
    }

    /// A class with arrays (Unreal's `TArray` properties), most empty by default.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Lists {
        delays: Vec<f32>,
        codes: Vec<i32>,
        switches: Vec<bool>,
        names: Vec<String>,
        /// Saved as `spots`: known by that name.
        #[serde(rename = "spots")]
        places: Vec<String>,
        /// Not saved: not a field.
        #[serde(skip)]
        cache: Vec<f32>,
        /// Other number types are numbers too.
        levels: Vec<u32>,
        heights: Vec<f64>,
        /// Not an array of a kind Details knows: "set in code".
        pairs: Vec<(f32, f32)>,
        /// Nor these, though they'd take an object's name as a map.
        waypoints: Vec<Waypoint>,
        labels: Vec<std::collections::HashMap<String, String>>,
        /// Not an array at all (saved as a list too).
        pair: (f32, f32),
    }

    /// A struct with defaults: takes any map, unknown keys ignored.
    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Waypoint {
        x: f32,
    }

    impl Actor for Lists {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            log(ctx, format!("{:?} {:?} {:?} {:?}", self.delays, self.codes, self.switches, self.names));
        }
    }

    #[test]
    fn array_fields_are_known_by_their_elements_and_loaded() {
        let mut app = app();
        app.add_actor::<Lists>();
        let registry = app.world().resource::<ActorRegistry>();
        let kinds: Vec<_> = registry.0["Lists"].arrays.iter().map(|(n, k)| (n.as_str(), *k)).collect();
        let (float, int, bool, text) = (FieldKind::Float, FieldKind::Int, FieldKind::Bool, FieldKind::Text);
        assert_eq!(kinds, [("codes", int), ("delays", float), ("heights", float), ("levels", int), ("names", text), ("spots", text), ("switches", bool)], "known while empty");
        // As `#[derive(ClassFields)]` read them, in the struct's order: what it
        // can't describe is none, shown by its default.
        let described = Lists::class_fields();
        let names: Vec<_> = described.iter().map(|f| f.name).collect();
        assert_eq!(names, ["delays", "codes", "switches", "names", "spots", "levels", "heights", "pairs", "waypoints", "labels", "pair"]);
        assert_eq!(described[7].value, None, "Vec<(f32, f32)>");
        assert_eq!(described[0].value, Some(FieldType { kind: float, array: true, object_class: String::new() }));
        assert_eq!(described[4].doc, "Saved as `spots`: known by that name.");
        assert_eq!(registry.0["Lists"].info("spots").tooltip, described[4].doc, "its comment is its tooltip");
        assert!(registry.0["Probe"].arrays.is_empty());
        assert!(registry.0["Lists"].objects.is_empty(), "structs and maps aren't objects");

        let mut actor = ActorData::new("Lists");
        for (field, value) in [("delays", "[1, 0.5]"), ("codes", "[7, 3]"), ("switches", "[true, false]"), ("names", r#"["Hall", ""]"#)] {
            actor.set(field, value).unwrap();
        }
        let mut texts: Vec<_> = actor.texts_mut().map(|t| t.clone()).collect();
        texts.sort();
        assert_eq!(texts, ["", "Hall"], "a list's texts are among the paths a rename corrects");
        let data = LevelObjectData::new("l", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor);
        spawn_object(app.world_mut(), &data);
        run(&mut app, 0.1);
        assert_eq!(app.world().resource::<Log>().0, [r#"[1.0, 0.5] [7, 3] [true, false] ["Hall", ""]"#]);
    }

    #[test]
    fn fields_that_no_longer_fit_a_class_are_dropped() {
        let mut app = app();
        app.add_actor::<Lists>().add_actor::<Pointer>();
        let registry = app.world().resource::<ActorRegistry>();
        let mut lists = ActorData::new("Lists");
        for (field, value) in [("delays", "[1, 0.5]"), ("codes", r#"["seven"]"#), ("names", "[]"), ("gone", "true"), ("pair", "(1, 2)")] {
            lists.set(field, value).unwrap();
        }
        assert_eq!(registry.0["Lists"].fit(&mut lists), ["codes", "gone"], "an array of texts where it has numbers, and one it hasn't");
        assert_eq!(lists.fields.keys().collect::<Vec<_>>(), ["delays", "names", "pair"], "the others keep their values");
        let mut pointer = ActorData::new("Pointer");
        for (field, value) in [("target", r#""Lamp""#), ("probe", "3"), ("others", r#"["Sofa"]"#)] {
            pointer.set(field, value).unwrap();
        }
        assert_eq!(registry.0["Pointer"].fit(&mut pointer), ["probe"], "a number where it names an object");
        assert!(registry.0["Pointer"].fit(&mut pointer).is_empty(), "nothing more");
    }

    /// A class with fields naming other objects (Unreal's `TObjectPtr<AActor>`):
    /// any object, only a `Probe`, and lists of them.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Pointer {
        target: ObjectRef,
        probe: ObjectRef<Probe>,
        others: Vec<ObjectRef>,
        probes: Vec<ObjectRef<Probe>>,
    }

    impl Actor for Pointer {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let name = |ctx: &mut ActorContext, e: Option<Entity>| {
                e.and_then(|e| ctx.ecs.get::<Name>(e)).map_or("none".to_owned(), |n| n.as_str().to_owned())
            };
            let mut line = vec![name(ctx, self.target.get()), name(ctx, self.probe.get())];
            line.extend(self.others.iter().map(|o| name(ctx, o.get())));
            line.extend(self.probes.iter().map(|o| name(ctx, o.get())));
            log(ctx, line.join(" "));
        }
    }

    #[test]
    fn object_fields_are_known_and_given_the_objects_they_name() {
        let mut app = app();
        app.add_actor::<Pointer>();
        let registry = app.world().resource::<ActorRegistry>();
        let class = &registry.0["Pointer"];
        let objects: Vec<_> = class.objects.iter().map(|(n, c)| (n.as_str(), c.as_str())).collect();
        assert_eq!(objects, [("others", ""), ("probe", "Probe"), ("probes", "Probe"), ("target", "")], "with the class each takes");
        let arrays: Vec<_> = class.arrays.iter().map(|(n, k)| (n.as_str(), *k)).collect();
        assert_eq!(arrays, [("others", FieldKind::Object), ("probes", FieldKind::Object)], "known while empty");
        let defaults: Vec<_> = class.defaults.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
        assert_eq!(defaults[1], ("probe", Value::String(String::new())), "a default is a name, none");
        assert_eq!(defaults[0], ("others", Value::Seq(vec![])));
        assert!(registry.0["Probe"].objects.is_empty());

        // Saved by name; created with the objects of those names (and classes).
        let mut actor = ActorData::new("Pointer");
        for (field, value) in [
            ("target", r#""Lamp""#),
            ("probe", r#""Lamp""#), // not a Probe: none
            ("others", r#"["Lamp", "", "Gone", "p"]"#),
            ("probes", r#"["p"]"#),
        ] {
            actor.set(field, value).unwrap();
        }
        let mut names: Vec<_> = actor.object_names_mut(class).map(|n| n.clone()).collect();
        names.sort();
        assert_eq!(names, ["", "Gone", "Lamp", "Lamp", "Lamp", "p", "p"], "what a rename follows");
        let pointer = LevelObjectData::new("pointer", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor.clone());
        spawn_object(app.world_mut(), &pointer);
        spawn_object(app.world_mut(), &LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty));
        spawn_object(app.world_mut(), &probe("p", &[]));
        run(&mut app, 0.1);
        let log = &app.world().resource::<Log>().0;
        assert!(log.contains(&"Lamp none Lamp none none p p".to_owned()), "{log:?}");

        // A name stays a name in the level: what's saved doesn't change.
        stop(&mut app);
        let saved = collect_level(app.world_mut(), "").objects;
        let saved = saved.iter().find(|o| o.name == "pointer").unwrap();
        assert_eq!(saved.actor.as_ref(), Some(&actor));

        // A level object's names of others: a TV's camera and its class's fields.
        let registry = app.world().resource::<ActorRegistry>();
        let tv = ObjectKind::Tv { video: None, camera: Some("Hall Camera".into()) };
        let mut tv = LevelObjectData::new("TV", Transform::IDENTITY, tv).with_actor(actor);
        assert_eq!(tv.object_names_mut(registry).len(), 8);
    }

    #[test]
    fn a_spawned_prefabs_objects_name_each_other_not_another_copy() {
        let mut app = app();
        app.add_actor::<Pointer>();
        let mut actor = ActorData::new("Pointer");
        // Names of others in the prefab, and one of the level's.
        for (field, value) in [("target", r#""Lamp""#), ("others", r#"["Lamp", "Outside"]"#), ("probes", r#"["Partner"]"#)] {
            actor.set(field, value).unwrap();
        }
        let folder = std::env::temp_dir().join(format!("nos_prefab_links_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Linked.prefab.ron");
        let pointer = LevelObjectData::new("pointer", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor);
        let lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
        crate::prefab::Prefab::new(vec![pointer, lamp, probe("Partner", &[])]).save(&file).unwrap();
        let me = spawn_object(app.world_mut(), &probe("me", &[]));
        let outside = spawn_object(app.world_mut(), &LevelObjectData::new("Outside", Transform::IDENTITY, ObjectKind::Empty));

        let mut copies = Vec::new();
        for x in [0.0, 5.0] {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
            copies.push(ctx.world().spawn_prefab(file.to_str().unwrap(), Transform::from_xyz(x, 0.0, 0.0)));
        }
        run(&mut app, 0.1);
        for made in &copies {
            let pointer = app.world().get::<Pointer>(made[0]).expect("begun");
            assert_eq!(pointer.target.get(), Some(made[1]), "its own copy's lamp");
            let others: Vec<_> = pointer.others.iter().map(ObjectRef::get).collect();
            assert_eq!(others, [Some(made[1]), Some(outside)], "a name not in the prefab is the level's");
            assert_eq!(pointer.probes[0].get(), Some(made[2]));
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A game's component naming another object.
    #[derive(Component, Reflect, Default, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct HalfOf {
        partner: Option<Entity>,
    }

    /// The same prefab spawned twice while playing, beside a level object of one of its
    /// names: each copy's game components name that copy's other half, those on one of
    /// its components too.
    #[test]
    fn a_spawned_prefabs_game_components_name_their_own_copy() {
        use crate::game_state::GameStateAppExt;
        let mut app = app();
        app.register_game_component::<HalfOf>();
        let folder = std::env::temp_dir().join(format!("nos_prefab_entities_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Double.prefab.ron");
        let half = |name: &str, partner: &str| {
            let mut data = LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty);
            data.game_components.insert("HalfOf".into(), format!("(partner: Some(\"{partner}\"))"));
            data
        };
        let mut left = half("Left", "Right");
        left.add_component("Point Light");
        left.components[0].game_components = left.game_components.clone();
        crate::prefab::Prefab::new(vec![left, half("Right", "Left")]).save(&file).unwrap();
        let me = spawn_object(app.world_mut(), &probe("me", &[]));
        spawn_object(app.world_mut(), &LevelObjectData::new("Right", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut app, 0.1);

        let mut copies = Vec::new();
        for x in [0.0, 5.0] {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
            copies.push(ctx.world().spawn_prefab(file.to_str().unwrap(), Transform::from_xyz(x, 0.0, 0.0)));
        }
        run(&mut app, 0.1);
        for made in &copies {
            assert_eq!(app.world().get::<HalfOf>(made[0]), Some(&HalfOf { partner: Some(made[1]) }), "its own copy's right half");
            assert_eq!(app.world().get::<HalfOf>(made[1]), Some(&HalfOf { partner: Some(made[0]) }), "its own copy's left half");
            let light = crate::level::components::component_entities(app.world(), made[0])[0];
            assert_eq!(app.world().get::<HalfOf>(light), Some(&HalfOf { partner: Some(made[1]) }), "its light's too");
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A class that says more about its fields (Unreal's `UPROPERTY` meta).
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Lamp {
        on: bool,
        /// Not its tooltip: the one `fields` gives wins.
        range: f32,
        steps: i32,
        buzz_sound: String,
        flicker_sounds: Vec<String>,
        /// Its tooltip, from its comment
        /// (read by `#[derive(ClassFields)]`).
        label: String,
    }

    impl Actor for Lamp {
        fn fields(f: &mut Fields) {
            f.field("range").tooltip("How far it lights.").units(Unit::Metres).clamp_min(0.0).clamp_max(20.0);
            f.field("range").edit_condition("on");
            f.field("steps").edit_condition("!on").edit_condition_hides().display_name("Step Count");
            f.field("buzz_sound").asset(AssetKind::Sound);
            f.field("flicker_sounds").asset(AssetKind::Sound);
            // Can't mean anything: warned about; the unknown field left out,
            // limits that can't be left out.
            f.field("label").units(Unit::Seconds).edit_condition("range");
            f.field("steps").clamp_min(5.0).clamp_max(1.0);
            f.field("range").clamp_max(f64::NAN);
            f.field("gone").tooltip("No such field");
        }
    }

    #[test]
    fn field_info_says_tooltips_units_limits_conditions_and_assets() {
        let mut app = app();
        app.add_actor::<Lamp>();
        let registry = app.world().resource::<ActorRegistry>();
        let class = &registry.0["Lamp"];
        let range = class.info("range");
        assert_eq!(range.tooltip, "How far it lights.");
        assert_eq!((range.units, range.clamp_min, range.clamp_max), (Some(Unit::Metres), Some(0.0), None), "NaN left out");
        assert_eq!(range.range(), 0.0..=f64::INFINITY);
        let steps = class.info("steps");
        assert_eq!((steps.clamp_min, steps.clamp_max), (None, None), "a most below the least: both left out");
        // Even unchecked, the range is one f64::clamp takes.
        let odd = FieldInfo { clamp_min: Some(5.0), clamp_max: Some(1.0), ..FieldInfo::NONE };
        assert_eq!(odd.range(), 5.0..=5.0);
        let nan = FieldInfo { clamp_min: Some(f64::NAN), clamp_max: Some(f64::NAN), ..FieldInfo::NONE };
        assert_eq!(nan.range(), f64::NEG_INFINITY..=f64::INFINITY);
        assert_eq!(7.0_f64.clamp(*odd.range().start(), *odd.range().end()), 5.0);
        assert_eq!(range.condition(), Some(("on", true)), "set again: kept with the rest");
        assert_eq!(class.info("steps").condition(), Some(("on", false)));
        assert!(class.info("steps").edit_condition_hides);
        assert_eq!(class.info("buzz_sound").asset, Some(AssetKind::Sound));
        assert_eq!(class.info("flicker_sounds").asset, Some(AssetKind::Sound), "an array's elements");
        assert_eq!(*class.info("on"), FieldInfo::NONE, "nothing said");
        assert_eq!(class.info("on").range(), f64::NEG_INFINITY..=f64::INFINITY);
        assert!(!class.info.contains_key("gone"), "not a field");
        assert_eq!(class.info("label").units, Some(Unit::Seconds), "kept, though Details shows no unit on a text");
        assert_eq!(class.info("label").tooltip, "Its tooltip, from its comment (read by `#[derive(ClassFields)]`).");
        // Names as Details shows them: made from the field's as Unreal does, or
        // as the class says (Unreal's DisplayName).
        assert_eq!((class.display_name("buzz_sound"), class.display_name("on")), ("Buzz Sound".into(), "On".into()));
        assert_eq!(class.display_name("steps"), "Step Count");
        assert_eq!(class.display_name("gone"), "Gone", "a name it doesn't have still gets one");
        for (name, is_bool, shown) in [
            ("signed_by", false, "Signed By"),
            ("SignedBy", false, "Signed By"),
            ("bLocked", true, "Locked"),
            ("bLocked", false, "B Locked"),
            ("b", true, "B"),
            ("max_hp", false, "Max Hp"),
            ("HTTPServer", false, "HTTPServer"),
            ("texture2d", false, "Texture 2d"),
            ("__odd__name_", false, "Odd Name"),
            ("über_größe", false, "Über Größe"),
            ("_", false, "_"),
            ("", false, ""),
        ] {
            assert_eq!(display_name(name, is_bool), shown, "{name}");
        }

        // The edit conditions, from what the object has or the class's default.
        let mut lamp = ActorData::new("Lamp");
        assert!(!class.can_edit("range", &lamp) && class.can_edit("steps", &lamp), "off by default");
        lamp.set("on", "true").unwrap();
        assert!(class.can_edit("range", &lamp) && !class.can_edit("steps", &lamp));
        assert!(class.can_edit("label", &lamp), "a condition on a number: always editable");
        assert!(class.can_edit("on", &lamp) && class.can_edit("anything", &lamp));
        assert_eq!(Unit::Metres.symbol(), "m");
        assert_eq!((Unit::from_c(1), Unit::from_c(9), Unit::from_c(0), Unit::from_c(10)), (Some(Unit::Metres), Some(Unit::Pixels), None, None));
        let kinds = (AssetKind::from_c(1), AssetKind::from_c(4), AssetKind::from_c(5), AssetKind::from_c(6), AssetKind::from_c(7), AssetKind::from_c(8));
        assert_eq!(kinds, (Some(AssetKind::Sound), Some(AssetKind::Model), Some(AssetKind::Shader), Some(AssetKind::Prefab), Some(AssetKind::AnimationStates), Some(AssetKind::Sequence)));
        assert_eq!(AssetKind::from_c(9), Some(AssetKind::Material));
        assert_eq!(AssetKind::from_c(10), Some(AssetKind::Level));
        assert_eq!((AssetKind::from_c(0), AssetKind::from_c(11)), (None, None));
    }

    #[test]
    fn unknown_classes_and_bad_fields_do_no_harm() {
        let mut app = app();
        let gone = LevelObjectData::new("x", Transform::IDENTITY, ObjectKind::Empty)
            .with_actor(ActorData::new("Deleted"));
        let odd = probe("y", &[("removed_field", Value::Bool(true))]);
        let wrong = probe("z", &[("speed", Value::String("fast".into()))]);
        for data in [&gone, &odd, &wrong] {
            spawn_object(app.world_mut(), data);
        }
        run(&mut app, 0.2);
        assert_eq!(app.world().resource::<Log>().0, ["begin y 0"]);
        stop(&mut app);
        assert_eq!(collect_level(app.world_mut(), "").objects, vec![gone, odd, wrong]);
    }
}
