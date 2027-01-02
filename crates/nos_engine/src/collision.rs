//! Collision filters: what an object is and what it blocks, overlaps or ignores
//! (Unreal's collision presets with object channels, trace channels and
//! responses; Unity's layers and collision matrix; Godot's collision layers and
//! masks).
//!
//! - An **object kind** is what something is to the filters of others: Static,
//!   Movable, Character, Physics Object, and a game's own (Unreal: the object
//!   channels WorldStatic, WorldDynamic, Pawn, PhysicsBody and custom ones).
//! - A **ray kind** is what a ray is cast as: Sight (what `physics.cast_ray`
//!   casts, and what sound through walls goes by: Unreal's Visibility), Camera
//!   (the third-person view's arm: Unreal's Camera), and a game's own (Unreal:
//!   trace channels).
//! - A **collision filter** ([`CollisionFilter`]) gives what uses it an object
//!   kind and a response to every object and ray kind: Block, Overlap or Ignore.
//!   Two things block each other only if both Block the other's kind; they
//!   overlap if neither Ignores the other's; else they pass through each other
//!   unnoticed (Unreal's rule: the lesser of the two responses). A ray hits only
//!   what Blocks its kind.
//! - Every game has the built-in filters ([`CollisionFilter::built_in`]) and
//!   adds its own kinds and filters in Project Settings > Collision
//!   ([`ProjectCollision`], `project.ron`'s `collision`).
//! - An object chooses one in Properties > Collision ([`ObjectCollision`]):
//!   Default (by what it is: [`ObjectRole`]), a filter by name, or Custom, its
//!   own; with whether it sets off volumes (overlap events) and whether its class
//!   hears its hits (hit events). A volume chooses one too ([`crate::volume`]):
//!   what sets it off.
//!
//! Each object's filter is worked out into [`ResolvedCollision`] as it changes.
//! While playing, every collider gets avian's `CollisionLayers` from it: its
//! kind and the ray kinds it blocks as memberships, the object kinds it blocks as
//! filters. So physics, characters' movement and rays follow the filters without
//! asking each time. Guide: `docs/manual/ActorContext.md`, "physics".

use std::collections::BTreeMap;

use avian3d::prelude::{CollisionLayers, LayerMask};
use bevy::{prelude::*, transform::TransformSystem};
use serde::{Deserialize, Serialize};

use crate::{
    bake::StaticGeometry,
    character::Pawn,
    level::{LevelObject, NoCollision},
    physics::{object_of, ColliderOwner, PhysicsProp},
    project::ProjectSettings,
};

pub struct CollisionPlugin;

impl Plugin for CollisionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CollisionChannels>()
            .add_systems(PostUpdate, resolve_collision.before(TransformSystem::TransformPropagate));
    }
}

/// The built-in object kind of what doesn't move (Mobility Static). Unreal:
/// `WorldStatic`.
pub const STATIC: &str = "Static";
/// The built-in object kind of other things that aren't characters or physics
/// objects: doors, lifts, what code moves. Unreal: `WorldDynamic`.
pub const MOVABLE: &str = "Movable";
/// The built-in object kind of the player and other characters. Unreal: `Pawn`.
pub const CHARACTER: &str = "Character";
/// The built-in object kind of what simulates physics. Unreal: `PhysicsBody`.
pub const PHYSICS_OBJECT: &str = "Physics Object";
/// The built-in ray kind `physics.cast_ray` casts, and sound through walls
/// goes by. Unreal: the `Visibility` trace channel.
pub const SIGHT: &str = "Sight";
/// The built-in ray kind of the third-person view's arm. Unreal: the `Camera`
/// trace channel.
pub const CAMERA: &str = "Camera";

/// The built-in object kinds, in the order Properties lists them.
pub const BUILT_IN_OBJECT_KINDS: [&str; 4] = [STATIC, MOVABLE, CHARACTER, PHYSICS_OBJECT];
/// The built-in ray kinds.
pub const BUILT_IN_RAY_KINDS: [&str; 2] = [SIGHT, CAMERA];

/// The layer of [`CHARACTER`] (built-in kinds have fixed layers, a game's own come after).
pub(crate) const CHARACTER_LAYER: LayerMask = LayerMask(1 << 2);
/// The layer of [`SIGHT`].
pub(crate) const SIGHT_LAYER: LayerMask = LayerMask(1 << 4);
/// The layer of [`CAMERA`].
pub(crate) const CAMERA_LAYER: LayerMask = LayerMask(1 << 5);
/// How many kinds of object and ray there can be together (avian's layers).
const MOST_KINDS: usize = 32;

/// What a filter does with a kind of object or ray. Unreal: `ECollisionResponse`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect)]
pub enum CollisionResponse {
    /// Passes through it unnoticed.
    Ignore,
    /// Passes through it, but sets off a volume (`on_overlap_begin`).
    Overlap,
    /// Stopped by it; rays of that kind hit it.
    #[default]
    Block,
}

impl CollisionResponse {
    /// In the order Properties shows them.
    pub const ALL: [Self; 3] = [Self::Ignore, Self::Overlap, Self::Block];

    /// Its name as Properties shows it: "Ignore", "Overlap" or "Block".
    pub fn name(self) -> &'static str {
        match self {
            Self::Ignore => "Ignore",
            Self::Overlap => "Overlap",
            Self::Block => "Block",
        }
    }

    /// Its number for C++ (`NOS_RESPONSE_*`).
    pub fn index(self) -> u32 {
        self as u32
    }

    /// The response of a C++ number (`NOS_RESPONSE_*`); none for another number.
    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }
}

/// An object or ray kind a game adds in Project Settings > Collision, and what
/// the filters that don't name it do with it. Unreal: a custom Object or Trace
/// Channel and its Default Response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollisionChannel {
    pub name: String,
    pub default_response: CollisionResponse,
}

impl Default for CollisionChannel {
    fn default() -> Self {
        Self { name: String::new(), default_response: CollisionResponse::Block }
    }
}

/// What an object is and what it blocks, overlaps or ignores: its object kind
/// and a response to every kind of object and ray, those not set being that
/// kind's default (Block for the built-in ones). Built in
/// ([`CollisionFilter::built_in`]) or a game's own (Project Settings >
/// Collision); also an object's own, Custom. Unreal: a collision preset
/// (`FCollisionResponseTemplate`: its Name, Object Type and responses).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedFilter")]
pub struct CollisionFilter {
    /// What objects and volumes call it by.
    pub name: String,
    /// The object kind of what uses it (Unreal: Object Type).
    pub kind: String,
    /// Responses set otherwise than each kind's default, by kind.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub responses: BTreeMap<String, CollisionResponse>,
}

impl Default for CollisionFilter {
    /// Static, blocking everything, as a new filter starts.
    fn default() -> Self {
        Self { name: String::new(), kind: STATIC.to_owned(), responses: BTreeMap::new() }
    }
}

/// A [`CollisionFilter`] as files keep it, also as a trigger filter was kept
/// before it grew into one: `characters`, `physics_objects` and
/// `movable_objects` each counted (Overlap) or not (Ignore).
#[derive(Default, Deserialize)]
#[serde(default)]
struct SavedFilter {
    name: String,
    kind: String,
    responses: BTreeMap<String, CollisionResponse>,
    #[serde(deserialize_with = "some")]
    characters: Option<bool>,
    #[serde(deserialize_with = "some")]
    physics_objects: Option<bool>,
    #[serde(deserialize_with = "some")]
    movable_objects: Option<bool>,
}

/// A value that's there, read as `Some` (an older file's `characters: true`).
fn some<'de, D: serde::Deserializer<'de>>(read: D) -> Result<Option<bool>, D::Error> {
    bool::deserialize(read).map(Some)
}

impl From<SavedFilter> for CollisionFilter {
    fn from(saved: SavedFilter) -> Self {
        let old = [saved.characters, saved.physics_objects, saved.movable_objects];
        if !saved.kind.trim().is_empty() || old.iter().all(Option::is_none) {
            let kind = if saved.kind.trim().is_empty() { STATIC.to_owned() } else { saved.kind };
            return Self { name: saved.name, kind, responses: saved.responses };
        }
        // A trigger filter: what a volume using it overlapped. Static objects never
        // counted, nor do rays hit volumes.
        let counts = |on: Option<bool>| if on.unwrap_or(true) { CollisionResponse::Overlap } else { CollisionResponse::Ignore };
        let mut filter = Self::new(&saved.name, MOVABLE)
            .with(STATIC, CollisionResponse::Ignore)
            .with(CHARACTER, counts(saved.characters))
            .with(PHYSICS_OBJECT, counts(saved.physics_objects))
            .with(MOVABLE, counts(saved.movable_objects));
        for ray in BUILT_IN_RAY_KINDS {
            filter = filter.with(ray, CollisionResponse::Ignore);
        }
        filter
    }
}

impl CollisionFilter {
    /// What Properties shows for an object's filter left as it is ([`ObjectCollision::filter`]
    /// empty): the one for what it is ([`ObjectRole::default_filter`]). Unreal:
    /// a static mesh's Default preset.
    pub const DEFAULT: &'static str = "Default";
    /// An object's own filter ([`ObjectCollision::custom`]). Unreal: Custom...
    pub const CUSTOM: &'static str = "Custom";
    /// Static; ignores everything: walked through, missed by rays, never in a
    /// volume. Unreal: `NoCollision`.
    pub const NO_COLLISION: &'static str = "No Collision";
    /// Static; blocks everything. Default for Static objects. Unreal: `BlockAll`.
    pub const SOLID: &'static str = "Solid";
    /// Movable; blocks everything. Default for other objects. Unreal:
    /// `BlockAllDynamic`.
    pub const SOLID_MOVABLE: &'static str = "Solid Movable";
    /// Character; blocks everything. Default for characters. Unreal: `Pawn`.
    pub const CHARACTER: &'static str = "Character";
    /// Physics Object; blocks everything. Default for what simulates physics.
    /// Unreal: `PhysicsActor`.
    pub const PHYSICS_OBJECT: &'static str = "Physics Object";
    /// Static; overlaps everything, blocks nothing. Unreal: `OverlapAll`.
    pub const OVERLAP_ALL: &'static str = "Overlap All";
    /// Movable; overlaps every kind of object, blocks nothing; rays miss it. A
    /// volume's default (it was Triggered By Anything). Unreal: `OverlapAllDynamic`.
    pub const OVERLAP_ALL_MOVABLE: &'static str = "Overlap All Movable";
    /// Movable; overlaps characters only (it was Triggered By Only Characters).
    /// Unreal: `OverlapOnlyPawn`.
    pub const OVERLAP_CHARACTERS: &'static str = "Overlap Characters";

    /// Of `kind`, at each kind's default response.
    pub fn new(name: &str, kind: &str) -> Self {
        Self { name: name.to_owned(), kind: kind.to_owned(), responses: BTreeMap::new() }
    }

    /// With `response` to the object or ray kind `of`.
    pub fn with(mut self, of: &str, response: CollisionResponse) -> Self {
        self.responses.insert(of.to_owned(), response);
        self
    }

    /// What it does with `of`, a kind of object or ray: as it says, else that
    /// kind's default ([`ProjectCollision::default_response`]). Unreal:
    /// `GetResponseToChannel`.
    pub fn response_to(&self, of: &str, collision: &ProjectCollision) -> CollisionResponse {
        self.responses.get(of).copied().unwrap_or_else(|| collision.default_response(of))
    }

    /// The filters every game has, with the game's own kinds in them (a kind of
    /// a game's own is at its default in the solid ones, ignored by No Collision
    /// and Overlap Characters, overlapped by Overlap All and, if it's an object
    /// kind, Overlap All Movable).
    pub fn built_in(collision: &ProjectCollision) -> Vec<CollisionFilter> {
        Self::BUILT_IN_NAMES.iter().filter_map(|name| Self::built_in_named(name, collision)).collect()
    }

    /// The built-in filter called `name`, as [`Self::built_in`] makes it; none if
    /// it isn't one.
    pub fn built_in_named(name: &str, collision: &ProjectCollision) -> Option<CollisionFilter> {
        use CollisionResponse::{Ignore, Overlap};
        let every = |kind: &str, response: CollisionResponse, rays: bool| {
            let (objects, rays) = (collision.object_kind_names(), if rays { collision.ray_kind_names() } else { Vec::new() });
            objects.iter().chain(&rays).fold(Self::new(name, kind), |filter, of| filter.with(of, response))
        };
        Some(match name {
            Self::NO_COLLISION => every(STATIC, Ignore, true),
            Self::SOLID => Self::new(name, STATIC),
            Self::SOLID_MOVABLE => Self::new(name, MOVABLE),
            Self::CHARACTER => Self::new(name, CHARACTER),
            Self::PHYSICS_OBJECT => Self::new(name, PHYSICS_OBJECT),
            Self::OVERLAP_ALL => every(STATIC, Overlap, true),
            // Rays miss it.
            Self::OVERLAP_ALL_MOVABLE => {
                let rays = collision.ray_kind_names();
                rays.iter().fold(every(MOVABLE, Overlap, false), |filter, ray| filter.with(ray, Ignore))
            }
            Self::OVERLAP_CHARACTERS => every(MOVABLE, Ignore, true).with(CHARACTER, Overlap),
            _ => return None,
        })
    }

    /// The names of the built-in ones, in their order.
    pub const BUILT_IN_NAMES: [&'static str; 8] = [
        Self::NO_COLLISION,
        Self::SOLID,
        Self::SOLID_MOVABLE,
        Self::CHARACTER,
        Self::PHYSICS_OBJECT,
        Self::OVERLAP_ALL,
        Self::OVERLAP_ALL_MOVABLE,
        Self::OVERLAP_CHARACTERS,
    ];
}

/// Project Settings > Collision: the game's own object kinds, ray kinds and
/// collision filters, beside the built-in ones. Unreal: Project Settings >
/// Collision's Object Channels, Trace Channels and Presets (`DefaultEngine.ini`'s
/// `CollisionProfile`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectCollision {
    /// Object kinds after the built-in ones.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub object_kinds: Vec<CollisionChannel>,
    /// Ray kinds after Sight and Camera.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ray_kinds: Vec<CollisionChannel>,
    /// Filters after the built-in ones. Called `trigger_filters` in older
    /// projects, when only volumes chose them.
    #[serde(alias = "trigger_filters", skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<CollisionFilter>,
}

impl ProjectCollision {
    /// The filter called `name` (spaces round it left out): a built-in one, else
    /// the game's first of that name. None if there's none, and for Default and
    /// Custom, which are an object's own choice. Unreal:
    /// `UCollisionProfile::GetProfileTemplate`.
    pub fn filter(&self, name: &str) -> Option<CollisionFilter> {
        let name = name.trim();
        if let Some(found) = CollisionFilter::built_in_named(name, self) {
            return Some(found);
        }
        self.filters.iter().find(|f| !f.name.trim().is_empty() && f.name.trim() == name).cloned()
    }

    /// Every filter's name, the built-in ones first, each once.
    pub fn filter_names(&self) -> Vec<String> {
        let mut names: Vec<String> = CollisionFilter::BUILT_IN_NAMES.iter().map(|n| (*n).to_owned()).collect();
        unique_names(&mut names, self.filters.iter().map(|f| f.name.as_str()));
        names
    }

    /// Every object kind's name, the built-in ones first, each once.
    pub fn object_kind_names(&self) -> Vec<String> {
        let mut names: Vec<String> = BUILT_IN_OBJECT_KINDS.iter().map(|n| (*n).to_owned()).collect();
        let reserved: Vec<String> = BUILT_IN_RAY_KINDS.iter().map(|n| (*n).to_owned()).collect();
        let own = self.object_kinds.iter().map(|k| k.name.as_str()).filter(|n| !reserved.iter().any(|r| r == n.trim()));
        unique_names(&mut names, own);
        names
    }

    /// Every ray kind's name, Sight and Camera first, each once (not one an
    /// object kind has).
    pub fn ray_kind_names(&self) -> Vec<String> {
        let objects = self.object_kind_names();
        let mut names: Vec<String> = BUILT_IN_RAY_KINDS.iter().map(|n| (*n).to_owned()).collect();
        let own = self.ray_kinds.iter().map(|k| k.name.as_str()).filter(|n| !objects.iter().any(|o| o == n.trim()));
        unique_names(&mut names, own);
        names
    }

    /// What a filter that doesn't name `kind` does with it: Block for the
    /// built-in kinds, as the game set it for its own. Ignore for a kind there's
    /// none of.
    pub fn default_response(&self, kind: &str) -> CollisionResponse {
        if BUILT_IN_OBJECT_KINDS.contains(&kind) || BUILT_IN_RAY_KINDS.contains(&kind) {
            return CollisionResponse::Block;
        }
        let own = self.object_kinds.iter().chain(&self.ray_kinds).find(|k| k.name.trim() == kind);
        own.map_or(CollisionResponse::Ignore, |k| k.default_response)
    }
}

/// Adds the names in `more` that aren't empty or in `names` yet, trimmed.
fn unique_names<'a>(names: &mut Vec<String>, more: impl Iterator<Item = &'a str>) {
    for name in more.map(str::trim) {
        if !name.is_empty() && !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
}

/// What an object is, for the filter it has by default
/// ([`ObjectRole::default_filter`]) and whether it sets off volumes by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRole {
    /// Mobility Static: the level's walls and floors.
    Static,
    /// Anything else that isn't one of the two below.
    Movable,
    /// Simulate Physics on.
    PhysicsObject,
    /// The player and other characters.
    Character,
}

impl ObjectRole {
    /// Solid, Solid Movable, Physics Object or Character.
    pub fn default_filter(self) -> &'static str {
        match self {
            Self::Static => CollisionFilter::SOLID,
            Self::Movable => CollisionFilter::SOLID_MOVABLE,
            Self::PhysicsObject => CollisionFilter::PHYSICS_OBJECT,
            Self::Character => CollisionFilter::CHARACTER,
        }
    }

    /// What `entity` is.
    pub fn of(entity: EntityRef) -> Self {
        Self::from_parts(entity.contains::<Pawn>(), entity.contains::<PhysicsProp>(), entity.contains::<StaticGeometry>())
    }

    fn from_parts(character: bool, physics: bool, fixed: bool) -> Self {
        match (character, physics, fixed) {
            (true, ..) => Self::Character,
            (_, true, _) => Self::PhysicsObject,
            (_, _, true) => Self::Static,
            _ => Self::Movable,
        }
    }
}

/// How an object collides, as Properties > Collision sets it and its level
/// saves it (`LevelObjectData::collision`); on the object while it's not all
/// as by default. Unreal: a primitive component's Collision section.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectCollision {
    /// Its collision filter's name; empty for the one for what it is
    /// ([`CollisionFilter::DEFAULT`]); [`CollisionFilter::CUSTOM`] for `custom`.
    /// A name there's no filter of counts as empty (said in the log). Unreal:
    /// Collision Presets.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filter: String,
    /// Its own kind and responses when its filter is Custom (the name in it
    /// isn't used).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom: Option<CollisionFilter>,
    /// Whether it sets off volumes whose filter overlaps it; `None` as by
    /// default: all but Static objects do. Unreal: Generate Overlap Events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_events: Option<bool>,
    /// Whether its class hears its hits (`on_hit`). Unreal: Simulation
    /// Generates Hit Events (off by default there; on here, as before it could
    /// be turned off).
    #[serde(skip_serializing_if = "is_on")]
    pub hit_events: bool,
    /// The physics material (a `.physmat.ron` of `assets/`) all its parts collide as,
    /// over those of the materials they show; empty for theirs
    /// ([`crate::physics::material`]). Unreal: Phys Material Override.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub physics_material: String,
}

fn is_on(on: &bool) -> bool {
    *on
}

impl Default for ObjectCollision {
    fn default() -> Self {
        Self { filter: String::new(), custom: None, overlap_events: None, hit_events: true, physics_material: String::new() }
    }
}

impl ObjectCollision {
    /// An object that collides as `filter`.
    pub fn filtered(filter: &str) -> Self {
        Self { filter: filter.to_owned(), ..default() }
    }

    /// Whether it's all as by default (then it's neither on the object nor saved).
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The filter's name as Properties shows it: Default for empty.
    pub fn chosen(&self) -> &str {
        match self.filter.trim() {
            "" => CollisionFilter::DEFAULT,
            name => name,
        }
    }

    /// The filter it collides as, being `role`: the one it names, its own if
    /// Custom, else its role's. `Err` with the name if it names one there's none
    /// of (it then collides as by default).
    pub fn filter_for(&self, role: ObjectRole, collision: &ProjectCollision) -> Result<CollisionFilter, (String, CollisionFilter)> {
        let fallback = || collision.filter(role.default_filter()).unwrap_or_default();
        match self.chosen() {
            CollisionFilter::DEFAULT => Ok(fallback()),
            CollisionFilter::CUSTOM => Ok(self.custom.clone().map_or_else(fallback, |own| CollisionFilter { name: CollisionFilter::CUSTOM.to_owned(), ..own })),
            name => collision.filter(name).ok_or_else(|| (name.to_owned(), fallback())),
        }
    }

    /// Whether it sets off volumes, being `role`.
    pub fn overlap_events_for(&self, role: ObjectRole) -> bool {
        self.overlap_events.unwrap_or(role != ObjectRole::Static)
    }
}

/// Which avian layer each kind of object and ray has: the built-in ones fixed
/// (Static 0, Movable 1, Character 2, Physics Object 3, Sight 4, Camera 5), the
/// game's own after them, 32 in all at most; and every filter with a name, worked
/// out in those layers once. Made from the project's [`ProjectCollision`]
/// ([`resolve_collision`] makes it again when that changes).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct CollisionChannels {
    names: Vec<String>,
    /// The layers that are ray kinds.
    rays: LayerMask,
    /// The settings it was made from.
    project: ProjectCollision,
    /// Every filter by name, the built-in ones first: as it is, and in layers.
    filters: Vec<(CollisionFilter, ResolvedCollision)>,
}

impl Default for CollisionChannels {
    fn default() -> Self {
        Self::of(&ProjectCollision::default())
    }
}

impl CollisionChannels {
    /// The layers of `collision`'s kinds; those past 32 are left out, said in the log.
    pub fn of(collision: &ProjectCollision) -> Self {
        let mut names: Vec<String> = BUILT_IN_OBJECT_KINDS.iter().chain(&BUILT_IN_RAY_KINDS).map(|n| (*n).to_owned()).collect();
        let mut rays = SIGHT_LAYER | CAMERA_LAYER;
        let objects = collision.object_kind_names().into_iter().skip(BUILT_IN_OBJECT_KINDS.len()).map(|n| (n, false));
        let own_rays = collision.ray_kind_names().into_iter().skip(BUILT_IN_RAY_KINDS.len()).map(|n| (n, true));
        for (name, ray) in objects.chain(own_rays) {
            if names.len() == MOST_KINDS {
                warn!("Project Settings > Collision has more than {MOST_KINDS} kinds of object and ray: \"{name}\" and those after it are left out");
                break;
            }
            if ray {
                rays |= LayerMask(1 << names.len());
            }
            names.push(name);
        }
        let mut channels = Self { names, rays, project: collision.clone(), filters: Vec::new() };
        let filters = collision.filter_names().iter().filter_map(|name| collision.filter(name)).collect::<Vec<_>>();
        channels.filters = filters.into_iter().map(|filter| {
            let resolved = ResolvedCollision::of(&filter, &channels);
            (filter, resolved)
        }).collect();
        channels
    }

    /// The project's collision settings these were made from.
    pub fn project(&self) -> &ProjectCollision {
        &self.project
    }

    /// The filter called `name` (spaces round it left out), and it in layers;
    /// none if there's none (Default and Custom are no filters).
    pub fn filter(&self, name: &str) -> Option<&(CollisionFilter, ResolvedCollision)> {
        let name = name.trim();
        self.filters.iter().find(|(filter, _)| filter.name.trim() == name)
    }

    /// The layer of the object or ray kind `name`; none for one there's none of.
    pub fn layer(&self, name: &str) -> LayerMask {
        self.names.iter().position(|n| n == name.trim()).map_or(LayerMask::NONE, |i| LayerMask(1 << i))
    }

    /// The layer of the ray kind `name`, if there's one.
    pub fn ray_layer(&self, name: &str) -> Option<LayerMask> {
        let layer = self.layer(name);
        (layer != LayerMask::NONE && (layer & self.rays) != LayerMask::NONE).then_some(layer)
    }

    /// Every kind, each with its layer and whether it's a ray kind.
    fn each(&self) -> impl Iterator<Item = (&str, LayerMask, bool)> {
        self.names.iter().enumerate().map(|(i, name)| (name.as_str(), LayerMask(1 << i), (self.rays.0 >> i) & 1 == 1))
    }
}

/// An object's [`CollisionFilter`] in avian's layers, with its events: what its
/// colliders are given while playing, and what volumes, rays and hits go by. On
/// every level object and character, kept up to date by [`resolve_collision`].
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct ResolvedCollision {
    /// Memberships: its object kind and the ray kinds it blocks; filters: the
    /// object kinds it blocks.
    pub layers: CollisionLayers,
    /// The kinds of object and ray it overlaps.
    pub overlaps: LayerMask,
    /// Its own object kind's layer.
    pub kind: LayerMask,
    /// It sets off volumes ([`ObjectCollision::overlap_events`]).
    pub overlap_events: bool,
    /// Its class hears its hits ([`ObjectCollision::hit_events`]).
    pub hit_events: bool,
}

impl ResolvedCollision {
    /// `filter` in layers, with its events on.
    pub fn of(filter: &CollisionFilter, channels: &CollisionChannels) -> Self {
        let collision = &channels.project;
        let kind = match channels.layer(&filter.kind) {
            layer if layer != LayerMask::NONE && (layer & channels.rays) == LayerMask::NONE => layer,
            _ => channels.layer(MOVABLE),
        };
        let (mut memberships, mut filters, mut overlaps) = (kind, LayerMask::NONE, LayerMask::NONE);
        for (name, layer, ray) in channels.each() {
            match (filter.response_to(name, collision), ray) {
                (CollisionResponse::Block, true) => memberships |= layer,
                (CollisionResponse::Block, false) => filters |= layer,
                (CollisionResponse::Overlap, _) => overlaps |= layer,
                (CollisionResponse::Ignore, _) => {}
            }
        }
        Self { layers: CollisionLayers::new(memberships, filters), overlaps, kind, overlap_events: true, hit_events: true }
    }

    /// What an object collides as: its [`ObjectCollision`] (`None` for the
    /// default), being `role`. `unknown` hears the name of a filter there's none
    /// of. Only a Custom one is worked out here; the others are in `channels`.
    pub fn of_object(
        collision: Option<&ObjectCollision>,
        role: ObjectRole,
        channels: &CollisionChannels,
        unknown: &mut dyn FnMut(&str),
    ) -> Self {
        let usual = ObjectCollision::default();
        let settings = collision.unwrap_or(&usual);
        let named = |name: &str| channels.filter(name).map(|(_, resolved)| *resolved);
        let by_default = || named(role.default_filter()).unwrap_or_else(|| Self::of(&CollisionFilter::default(), channels));
        let resolved = match settings.chosen() {
            CollisionFilter::DEFAULT => by_default(),
            CollisionFilter::CUSTOM => match &settings.custom {
                Some(own) => Self::of(own, channels),
                None => by_default(),
            },
            name => named(name).unwrap_or_else(|| {
                unknown(name);
                by_default()
            }),
        };
        Self { overlap_events: settings.overlap_events_for(role), hit_events: settings.hit_events, ..resolved }
    }

    /// What it does with things of the object kind `kind` (a layer).
    pub fn response_to(&self, kind: LayerMask) -> CollisionResponse {
        if (self.layers.filters & kind) != LayerMask::NONE {
            CollisionResponse::Block
        } else if (self.overlaps & kind) != LayerMask::NONE {
            CollisionResponse::Overlap
        } else {
            CollisionResponse::Ignore
        }
    }

    /// What the two do when they meet: Block if both block the other's kind,
    /// Overlap if neither ignores it, else Ignore (the lesser of the two
    /// responses, as Unreal's).
    pub fn with(&self, other: &Self) -> CollisionResponse {
        self.response_to(other.kind).min(other.response_to(self.kind))
    }

    /// It blocks the rays of `ray` (a layer).
    pub fn blocks_ray(&self, ray: LayerMask) -> bool {
        (self.layers.memberships & ray) != LayerMask::NONE
    }

    /// It blocks and overlaps nothing at all: it needs no colliders ([`NoCollision`]).
    pub fn collides_with_nothing(&self) -> bool {
        self.layers.filters == LayerMask::NONE
            && self.overlaps == LayerMask::NONE
            && (self.layers.memberships & !self.kind) == LayerMask::NONE
    }
}

/// The project's collision settings, or the default ones without a project.
pub(crate) fn project_collision(world: &World) -> ProjectCollision {
    world.get_resource::<ProjectSettings>().map(|p| p.collision.clone()).unwrap_or_default()
}

/// How `entity` collides: as [`resolve_collision`] last worked it out, or now if
/// it hasn't yet (it came this frame).
pub(crate) fn resolved_of(world: &World, entity: Entity) -> ResolvedCollision {
    let Ok(found) = world.get_entity(entity) else { return fallback(world) };
    if let Some(resolved) = found.get::<ResolvedCollision>() {
        return *resolved;
    }
    let made;
    let channels = match world.get_resource::<CollisionChannels>() {
        Some(channels) => channels,
        None => {
            made = CollisionChannels::default();
            &made
        }
    };
    ResolvedCollision::of_object(found.get::<ObjectCollision>(), ObjectRole::of(found), channels, &mut |_| {})
}

/// How what's no level object or character collides: Solid Movable.
fn fallback(world: &World) -> ResolvedCollision {
    let made;
    let channels = match world.get_resource::<CollisionChannels>() {
        Some(channels) => channels,
        None => {
            made = CollisionChannels::default();
            &made
        }
    };
    channels.filter(CollisionFilter::SOLID_MOVABLE).map(|(_, resolved)| *resolved).expect("built in")
}

/// Works out [`ResolvedCollision`] for each level object and character whose
/// collision, physics or Mobility changed (all of them when the project's
/// collision settings did), and marks those that collide with nothing
/// [`NoCollision`]. In the editor too: the Collision view mode shows it.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn resolve_collision(
    mut commands: Commands,
    project: Option<Res<ProjectSettings>>,
    mut channels: ResMut<CollisionChannels>,
    mut warned: Local<Vec<String>>,
    mut had_project: Local<bool>,
    changed: Query<
        Entity,
        Or<(Changed<ObjectCollision>, Added<LevelObject>, Added<Pawn>, Added<PhysicsProp>, Added<StaticGeometry>)>,
    >,
    (mut no_settings, mut no_physics, mut no_static): (
        RemovedComponents<ObjectCollision>,
        RemovedComponents<PhysicsProp>,
        RemovedComponents<StaticGeometry>,
    ),
    all: Query<Entity, Or<(With<LevelObject>, With<Pawn>)>>,
    objects: Query<(Option<&ObjectCollision>, Has<Pawn>, Has<PhysicsProp>, Has<StaticGeometry>, Option<&ResolvedCollision>, Has<NoCollision>), Or<(With<LevelObject>, With<Pawn>)>>,
) {
    // Looked at only as the project's settings change (or go).
    let asked = project.as_ref().map_or(*had_project, |p| p.is_changed());
    *had_project = project.is_some();
    let usual = ProjectCollision::default();
    let collision = project.as_ref().map_or(&usual, |p| &p.collision);
    let everything = asked && channels.project != *collision;
    if everything {
        *channels = CollisionChannels::of(collision);
        warned.clear();
    }
    let mut todo: Vec<Entity> = if everything { all.iter().collect() } else { changed.iter().collect() };
    if !everything {
        todo.extend(no_settings.read().chain(no_physics.read()).chain(no_static.read()));
    } else {
        // Already in `todo`.
        no_settings.clear();
        no_physics.clear();
        no_static.clear();
    }
    todo.sort_unstable();
    todo.dedup();
    for entity in todo {
        let Ok((settings, character, physics, fixed, had, marked)) = objects.get(entity) else { continue };
        let role = ObjectRole::from_parts(character, physics, fixed);
        let mut unknown = |name: &str| {
            if !warned.iter().any(|w| w == name) {
                warn!("No collision filter called \"{name}\" (Project Settings > Collision): what chose it collides as by default");
                warned.push(name.to_owned());
            }
        };
        let resolved = ResolvedCollision::of_object(settings, role, &channels, &mut unknown);
        if had != Some(&resolved) {
            commands.entity(entity).insert(resolved);
        }
        match (resolved.collides_with_nothing(), marked) {
            (true, false) => {
                commands.entity(entity).insert(NoCollision);
            }
            (false, true) => {
                commands.entity(entity).remove::<NoCollision>();
            }
            _ => {}
        }
    }
}

/// While playing, gives each new collider the layers of its object's filter,
/// and those of an object whose filter changed theirs again. After the
/// colliders are made (`physics`), before they're next stepped.
pub(crate) fn apply_collision_layers(
    mut commands: Commands,
    new: Query<(), Added<ColliderOwner>>,
    changed: Query<(), Changed<ResolvedCollision>>,
    colliders: Query<(Entity, &ColliderOwner, Option<&CollisionLayers>)>,
    parents: Query<&ChildOf>,
    objects: Query<(), With<LevelObject>>,
    resolved: Query<&ResolvedCollision>,
) {
    if new.is_empty() && changed.is_empty() {
        return;
    }
    // What's neither a level object nor a character (none should be): solid.
    let fallback = CollisionLayers::new(LayerMask::ALL, LayerMask::ALL);
    for (collider, owner, layers) in &colliders {
        let object = object_of(owner.0, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e));
        let wanted = resolved.get(object).or_else(|_| resolved.get(owner.0)).map_or(fallback, |r| r.layers);
        if layers != Some(&wanted) {
            commands.entity(collider).insert(wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CollisionResponse::{Block, Ignore, Overlap};

    fn resolved(filter: &str, project: &ProjectCollision) -> ResolvedCollision {
        ResolvedCollision::of(&project.filter(filter).unwrap(), &CollisionChannels::of(project))
    }

    /// An object naming a filter the project hasn't yet collides as by default;
    /// once the project's settings get it, as it says.
    #[test]
    fn the_projects_filters_are_followed_as_they_change() {
        use crate::{level::{spawn_object, LevelObjectData}, testing::{solid, test_app}};
        let mut app = test_app(60.0);
        let cube = solid(crate::level::Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let ghost = spawn_object(app.world_mut(), &LevelObjectData { collision: ObjectCollision::filtered("Ghosts"), ..cube });
        app.update();
        assert!(app.world().get::<NoCollision>(ghost).is_none(), "Solid Movable, as by default");
        let mut project = ProjectSettings::default();
        let all = BUILT_IN_OBJECT_KINDS.iter().chain(&BUILT_IN_RAY_KINDS);
        project.collision.filters = vec![all.fold(CollisionFilter::new("Ghosts", MOVABLE), |f, kind| f.with(kind, Ignore))];
        app.insert_resource(project);
        app.update();
        assert!(app.world().get::<NoCollision>(ghost).is_some());
        assert!(app.world().resource::<CollisionChannels>().filter("Ghosts").is_some());
    }

    #[test]
    fn two_things_do_the_lesser_of_what_each_does_with_the_other() {
        let project = ProjectCollision::default();
        let [solid, character, ghost, none, characters_only] = [
            CollisionFilter::SOLID,
            CollisionFilter::CHARACTER,
            CollisionFilter::OVERLAP_ALL_MOVABLE,
            CollisionFilter::NO_COLLISION,
            CollisionFilter::OVERLAP_CHARACTERS,
        ]
        .map(|name| resolved(name, &project));
        assert_eq!(solid.with(&character), Block);
        assert_eq!(ghost.with(&character), Overlap, "Overlap beside Block is Overlap");
        assert_eq!(ghost.with(&solid), Overlap, "Static too (whose overlap events are off by default)");
        assert_eq!(none.with(&character), Ignore);
        assert_eq!(characters_only.with(&character), Overlap);
        assert_eq!(characters_only.with(&resolved(CollisionFilter::PHYSICS_OBJECT, &project)), Ignore);
        assert!(solid.blocks_ray(SIGHT_LAYER) && solid.blocks_ray(CAMERA_LAYER) && !ghost.blocks_ray(SIGHT_LAYER));
        assert!(solid.layers.interacts_with(character.layers), "avian's layers say the same");
        assert!(!ghost.layers.interacts_with(character.layers));
        assert!(none.collides_with_nothing() && !ghost.collides_with_nothing() && !solid.collides_with_nothing());
    }

    #[test]
    fn a_games_own_kinds_and_filters_go_by_their_names() {
        let project = ProjectCollision {
            object_kinds: vec![CollisionChannel { name: "Enemy".into(), default_response: Ignore }, CollisionChannel { name: " Static ".into(), ..default() }],
            ray_kinds: vec![CollisionChannel { name: "Bullet".into(), ..default() }, CollisionChannel { name: "Enemy".into(), ..default() }],
            filters: vec![CollisionFilter::new("Ghost", "Enemy").with(STATIC, Ignore).with("Bullet", Ignore)],
        };
        assert_eq!(project.object_kind_names(), [STATIC, MOVABLE, CHARACTER, PHYSICS_OBJECT, "Enemy"], "each once");
        assert_eq!(project.ray_kind_names(), [SIGHT, CAMERA, "Bullet"], "not an object kind's name");
        let channels = CollisionChannels::of(&project);
        assert_eq!(channels.layer("Enemy"), LayerMask(1 << 6));
        assert_eq!(channels.ray_layer("Bullet"), Some(LayerMask(1 << 7)));
        assert_eq!((channels.ray_layer(SIGHT), channels.ray_layer("Enemy")), (Some(SIGHT_LAYER), None));
        let ghost = resolved("Ghost", &project);
        assert_eq!(ghost.kind, channels.layer("Enemy"));
        assert_eq!(channels.filter(" Ghost ").map(|(_, worked_out)| *worked_out), Some(ghost), "worked out once, kept");
        assert_eq!(channels.filter(CollisionFilter::CUSTOM), None);
        assert_eq!(CollisionFilter::built_in(&project).len(), CollisionFilter::BUILT_IN_NAMES.len());
        assert!(ghost.blocks_ray(SIGHT_LAYER) && !ghost.blocks_ray(channels.layer("Bullet")));
        assert_eq!(ghost.with(&resolved(CollisionFilter::SOLID, &project)), Ignore, "it ignores Static");
        // A filter that doesn't name Enemy does as Enemy's default says: Ignore.
        assert_eq!(resolved(CollisionFilter::CHARACTER, &project).with(&ghost), Ignore);
        assert_eq!(project.filter(" Ghost ").unwrap().response_to(CHARACTER, &project), Block);
        assert_eq!(project.filter(CollisionFilter::OVERLAP_ALL_MOVABLE).unwrap().response_to("Enemy", &project), Overlap);
        assert_eq!(project.filter(CollisionFilter::OVERLAP_ALL_MOVABLE).unwrap().response_to("Bullet", &project), Ignore);
        assert_eq!(project.filter(CollisionFilter::NO_COLLISION).unwrap().response_to("Enemy", &project), Ignore);
        assert_eq!(project.filter(CollisionFilter::DEFAULT), None, "an object's own choice, no filter");
        assert_eq!(project.filter_names().len(), CollisionFilter::BUILT_IN_NAMES.len() + 1);
    }

    #[test]
    fn trigger_filters_of_older_projects_are_read_as_collision_filters() {
        let old = "(trigger_filters: [(name: \"Door Sweep\", characters: true, physics_objects: true, movable_objects: false)])";
        let project: ProjectCollision = ron::from_str(old).unwrap();
        let sweep = project.filter("Door Sweep").unwrap();
        assert_eq!(sweep.kind, MOVABLE);
        let does = |of: &str| sweep.response_to(of, &project);
        assert_eq!([STATIC, MOVABLE, CHARACTER, PHYSICS_OBJECT, SIGHT, CAMERA].map(does), [Ignore, Ignore, Overlap, Overlap, Ignore, Ignore]);
        // Written again as a filter, and read back the same.
        let text = ron::to_string(&project).unwrap();
        assert!(text.contains("filters") && !text.contains("trigger_filters") && !text.contains("characters"), "{text}");
        assert_eq!(ron::from_str::<ProjectCollision>(&text).unwrap(), project);
        assert_eq!(ron::from_str::<CollisionFilter>("(name: \"New\")").unwrap(), CollisionFilter::new("New", STATIC));
        assert_eq!(ron::to_string(&ProjectCollision::default()).unwrap(), "()");
    }

    #[test]
    fn an_object_collides_as_it_chose_or_as_what_it_is() {
        let project = ProjectCollision::default();
        let chosen = |settings: &ObjectCollision, role| settings.filter_for(role, &project).map(|f| f.name);
        let usual = ObjectCollision::default();
        assert_eq!(chosen(&usual, ObjectRole::Static), Ok("Solid".into()));
        assert_eq!(chosen(&usual, ObjectRole::Movable), Ok("Solid Movable".into()));
        assert_eq!(chosen(&usual, ObjectRole::PhysicsObject), Ok("Physics Object".into()));
        assert_eq!(chosen(&usual, ObjectRole::Character), Ok("Character".into()));
        assert_eq!(chosen(&ObjectCollision::filtered(" Overlap All "), ObjectRole::Static), Ok("Overlap All".into()));
        let missing = ObjectCollision::filtered("Ghosts").filter_for(ObjectRole::Static, &project).unwrap_err();
        assert_eq!((missing.0.as_str(), missing.1.name.as_str()), ("Ghosts", "Solid"), "as by default");
        let own = ObjectCollision {
            filter: CollisionFilter::CUSTOM.into(),
            custom: Some(CollisionFilter::new("", STATIC).with(SIGHT, Ignore)),
            ..default()
        };
        let custom = own.filter_for(ObjectRole::Static, &project).unwrap();
        assert_eq!((custom.name.as_str(), custom.response_to(SIGHT, &project)), ("Custom", Ignore));
        assert!(!usual.overlap_events_for(ObjectRole::Static) && usual.overlap_events_for(ObjectRole::Movable));
        assert!(ObjectCollision { overlap_events: Some(true), ..default() }.overlap_events_for(ObjectRole::Static));
        assert_eq!(ron::to_string(&usual).unwrap(), "()", "nothing written when as by default");
        let text = ron::to_string(&ObjectCollision { hit_events: false, ..own.clone() }).unwrap();
        assert_eq!(ron::from_str::<ObjectCollision>(&text).unwrap(), ObjectCollision { hit_events: false, ..own });
        assert_eq!(ron::from_str::<ObjectCollision>("()").unwrap(), usual);
    }

    #[test]
    fn responses_cross_to_cpp_as_numbers() {
        for response in CollisionResponse::ALL {
            assert_eq!(CollisionResponse::from_index(response.index()), Some(response));
        }
        assert_eq!([Ignore, Overlap, Block].map(CollisionResponse::index), [0, 1, 2]);
        assert_eq!(CollisionResponse::from_index(3), None);
    }
}
