//! Attaching objects to others, to a bone or an empty of their model or a point added to
//! it in the editor ([`ModelPoint`]), and to the player's view, like Unreal's `AttachToActor` with a socket and the player
//! camera: a thing being carried, a torch in a moving hand, a lamp on a moving
//! platform (rule 13). Guide: `docs/manual/ActorContext.md`, "transform" and
//! "camera".
//!
//! An attached object hangs from the object it's attached to, not from the part of
//! its model: that part goes as the model is built anew (its file changed) and may
//! not be there yet (it's loading). Where it is from that object is worked out each
//! frame after the animations ([`place_attached`]), so it's drawn with the pose of
//! that frame.
//!
//! Objects are attached in the level too ([`LevelAttach`], chosen in Properties or by
//! dragging in Scene): the same, in the editor and while playing, until game code lets
//! go of one or attaches it elsewhere; Stop attaches it again as the level has it.

use bevy::{ecs::entity_disabling::Disabled, prelude::*, transform::TransformSystem};

use super::{
    group::{CameraGroup, TransformGroup},
    looking::{eyes_now, world_transform},
    LogLevel, PlaySet, SpawnedInPlay, StopSet,
};
use crate::{
    character::{Character, Pawn},
    import::{ModelImport, ModelImports, ModelPoint},
    level::{LevelAttach, LevelObject, ObjectKind},
    physics::{has_parts, move_props, own_parts, take_along, PhysicsProp},
    player::{PlayerCamera, PlayerController, PlayerViewArm},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.add_systems(OnExit(EngineMode::Playing), detach_all.in_set(StopSet::Cleanup))
        // As Unreal's: what simulates physics is let go of as play starts, after the
        // level was noted as it is (for Stop).
        .add_systems(
            Update,
            let_go_of_simulated
                .after(super::remember_level)
                .in_set(PlaySet::Begin)
                .run_if(any_with_component::<LevelAttach>),
        )
        // Once what it follows is where it will be drawn: the player's view
        // (`Update`), what physics moves and the bones. In the editor too, for what's
        // attached in the level.
        .add_systems(
            PostUpdate,
            (
                attach_in_level.run_if(any_with_component::<LevelAttach>),
                place_attached.run_if(any_with_component::<Attached>),
            )
                .chain()
                .after(bevy::app::Animation)
                .after(move_props)
                .before(TransformSystem::TransformPropagate),
        );
}

/// Where an object's location, rotation or size comes from as it's attached
/// ([`AttachRules`]). Unreal: `EAttachmentRule`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttachRule {
    /// From what it's attached to, with the offset given. Unreal: `SnapToTarget`,
    /// then a relative transform.
    #[default]
    Snap,
    /// As it is in the world now; the offset's isn't used. Unreal: `KeepWorld`.
    Keep,
}

impl AttachRule {
    /// Its number in the C API; `None` for another number.
    pub fn from_index(index: u32) -> Option<Self> {
        [Self::Snap, Self::Keep].get(index as usize).copied()
    }

    pub fn index(self) -> u32 {
        self as u32
    }
}

/// How `transform.attach_to` puts an object onto another, each part of its place by
/// itself; from then on all of it moves with that one. Unreal:
/// `FAttachmentTransformRules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachRules {
    pub location: AttachRule,
    pub rotation: AttachRule,
    pub scale: AttachRule,
}

impl AttachRules {
    /// Where and as big as what it's attached to, with the offset given.
    /// Unreal: `SnapToTargetIncludingScale`.
    pub const SNAP: Self = Self { location: AttachRule::Snap, rotation: AttachRule::Snap, scale: AttachRule::Snap };
    /// There, with the offset given, but as big as it is: a thing put in a hand.
    /// Unreal: `SnapToTargetNotIncludingScale`.
    pub const SNAP_KEEP_SIZE: Self = Self { scale: AttachRule::Keep, ..Self::SNAP };
    /// It stays where it is and goes along from there. Unreal: `KeepWorldTransform`.
    pub const KEEP_PLACE: Self = Self { location: AttachRule::Keep, rotation: AttachRule::Keep, scale: AttachRule::Keep };

    /// The offset of something that's at `now`, from what's at `target`.
    fn offset(self, given: Transform, target: Transform, now: Transform) -> Transform {
        let kept = from(target, now);
        let pick = |rule| if rule == AttachRule::Snap { given } else { kept };
        Transform {
            translation: pick(self.location).translation,
            rotation: pick(self.rotation).rotation,
            scale: pick(self.scale).scale,
        }
    }
}

/// `place` (in the world) as seen from `target`: what `target.mul_transform` gives it
/// back from.
fn from(target: Transform, place: Transform) -> Transform {
    // Something of no size has no inside to measure in.
    let size = Vec3::select(target.scale.abs().cmplt(Vec3::splat(1e-6)), Vec3::ONE, target.scale);
    let back = target.rotation.inverse();
    Transform {
        translation: back * (place.translation - target.translation) / size,
        rotation: back * place.rotation,
        scale: place.scale / size,
    }
}

/// Attached to another object: by game code, let go of when play stops; or in the level
/// ([`LevelAttach`]).
#[derive(Component)]
pub(crate) struct Attached {
    /// From what it's attached to: the object, or the point of it.
    offset: Transform,
    point: Option<AtPoint>,
    /// By game code, not as the level has it.
    by_game: bool,
}

/// The point of a model something is attached to.
struct AtPoint {
    name: String,
    /// It, found by its name again when the model was built anew.
    part: Option<Point>,
    /// What the models' added points were as it was found ([`ModelImports::version`]).
    version: u32,
    /// Where it was last, from the object: its location and rotation.
    pose: Transform,
    /// The model isn't loaded yet: what the offset is worked out from once it is.
    waiting: Option<(AttachRules, Transform)>,
    /// The attached object's `Transform` as it was put: another now, and game code
    /// moved it.
    placed: Transform,
    /// The log said that the model hasn't got it any more.
    missed: bool,
}

impl Attached {
    /// Its place, from the object it's attached to.
    fn place(&self) -> Transform {
        self.point.as_ref().map_or(self.offset, |point| point.pose.mul_transform(self.offset))
    }
}

/// An attached object catching up with its place rather than keeping to it:
/// `transform.set_attach_lag`.
#[derive(Component)]
struct AttachLag {
    location_speed: f32,
    rotation_speed: f32,
    /// Where it was put last frame, in the world; nothing until then.
    last: Option<Transform>,
}

impl CameraGroup<'_, '_> {
    /// The player's view, the camera they see through, as an object to attach
    /// things to: what's attached to it stays in the same place on screen.
    /// Nothing if there's no player camera. Unreal: the player's
    /// `UCameraComponent`, which things attach to.
    pub fn object(self) -> Option<Entity> {
        let world = &mut *self.ctx.ecs;
        let mut views = world.query_filtered::<Entity, With<PlayerCamera>>();
        views.iter(world).next()
    }

    /// The root of the arm the player's view is on, as an object to attach
    /// things to: at the player's eyes and turned where they look, in first
    /// and third person alike (where [`CameraGroup::object`] is the view at
    /// the arm's end, pulled in by walls). What's attached to it moves with the
    /// eyes the same frame: a flashlight that shines from the player, not from
    /// the camera behind them. In first person it's where `object` is. Nothing
    /// if there's no player. Unreal: attaching to the character's
    /// `USpringArmComponent` (the camera boom) rather than its socket.
    pub fn arm_object(self) -> Option<Entity> {
        let world = &mut *self.ctx.ecs;
        let mut arms = world.query_filtered::<Entity, With<PlayerViewArm>>();
        if let Some(arm) = arms.iter(world).next() {
            return Some(arm);
        }
        let mut players = world.query_filtered::<(&Transform, &Character, &Pawn), With<PlayerController>>();
        let (player, character, pawn) = players.iter(world).next()?;
        let eyes = player.translation + Vec3::Y * character.eye_height;
        let look = Quat::from_euler(EulerRot::YXZ, pawn.yaw, pawn.pitch, 0.0);
        let at = Transform::from_translation(eyes).with_rotation(look);
        Some(world.spawn((Name::new("Player View Arm"), PlayerViewArm, at, Visibility::default())).id())
    }
}

/// A point of an object's model: a named part of it, or a place from one that was added
/// to it ([`ModelPoint`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    /// The object itself for one added to the model rather than to a part of it.
    part: Entity,
    /// From the part; nothing for the part itself.
    place: Option<Transform>,
}

impl Point {
    /// Where it is from `object` now; nothing if its part is gone.
    fn pose(&self, world: &World, object: Entity) -> Option<Transform> {
        let part = if self.part == object { Transform::IDENTITY } else { pose_of(world, object, self.part)? };
        Some(self.place.map_or(part, |place| part.mul_transform(place)))
    }
}

/// The points added to `of`'s model, and its file's settings.
fn added_to(world: &World, of: Entity) -> Option<ModelImport> {
    let ObjectKind::Model { path, .. } = model_kind(world, of)? else { return None };
    Some(world.get_resource::<ModelImports>()?.of(path)).filter(|model| !model.points.is_empty())
}

/// Where the point `added` is, among the `parts` of a model with these settings.
fn find_added(of: Entity, parts: &[(Entity, &str)], added: &ModelPoint, model: &ModelImport) -> Option<Point> {
    let mut place = added.place(model.scale);
    let part = if added.on.is_empty() {
        // In the file's own directions, so it stays on it when that's stood up.
        place = Transform::from_rotation(model.turn()).mul_transform(place);
        of
    } else {
        parts.iter().find(|(_, name)| *name == added.on)?.0
    };
    Some(Point { part, place: Some(place) })
}

/// Where a point of a model is, for a tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointPlace {
    /// What it moves with: a part of the model, or the model's root.
    pub part: Entity,
    /// From `part`, along its axes, in metres.
    pub on_part: Transform,
    /// From the model's root, as its parts are now.
    pub now: Transform,
}

impl PointPlace {
    /// `on_part` from `part` of the model under `model`; nothing if that's no part of it.
    pub fn of(world: &World, model: Entity, part: Entity, on_part: Transform) -> Option<Self> {
        let now = Point { part, place: Some(on_part) }.pose(world, model)?;
        Some(Self { part, on_part, now })
    }
}

/// Where `point` is from `model`'s root, as one of it with these `settings`: for tools,
/// which show and move points of a model that's in no level. Nothing if the part it's
/// on isn't there.
pub fn place_of_point(world: &World, model: Entity, point: &ModelPoint, settings: &ModelImport) -> Option<Transform> {
    Some(places_of_points(world, model, std::slice::from_ref(point), settings).pop()??.now)
}

/// [`place_of_point`] for several at once: the model is gone through only once.
pub fn places_of_points(world: &World, model: Entity, points: &[ModelPoint], settings: &ModelImport) -> Vec<Option<PointPlace>> {
    if points.is_empty() {
        return Vec::new();
    }
    let parts = parts_of_model(world, model);
    let place = |point: &ModelPoint| {
        let Point { part, place } = find_added(model, &parts, point, settings)?;
        PointPlace::of(world, model, part, place.unwrap_or_default())
    };
    points.iter().map(place).collect()
}

/// Where the part named `part` of the model under `model` is from its root, "" for the
/// root itself in the file's own directions: what a point on it is placed from.
pub fn place_of_part(world: &World, model: Entity, part: &str, settings: &ModelImport) -> Option<Transform> {
    place_of_point(world, model, &ModelPoint { on: part.to_owned(), ..default() }, settings)
}

/// The named parts of an object's model things can be attached to, nearest to its root
/// first: bones, empties and the nodes its meshes are on, not the meshes themselves.
pub(crate) fn parts_of_model(world: &World, of: Entity) -> Vec<(Entity, &str)> {
    if !is_there(world, of) {
        return Vec::new();
    }
    // Its model's own: not what's attached to it, nor its components and their models.
    let children = |e| world.get::<Children>(e).map(|c| c.to_vec()).unwrap_or_default();
    let own = crate::physics::parts_of(of, children, |e| not_part(world, e));
    let parts = own.into_iter().skip(1).filter(|part| world.get::<Mesh3d>(*part).is_none());
    let named = parts.filter_map(|part| Some((part, world.get::<Name>(part)?.as_str())));
    // (The node its import settings put over the file's own has none.)
    named.filter(|(_, name)| !name.is_empty()).collect()
}

/// The point `name` of `of`: one added to its model before one of its file.
fn find_point(world: &World, of: Entity, name: &str) -> Option<Point> {
    let parts = parts_of_model(world, of);
    let added = added_to(world, of).and_then(|model| {
        // Not if its model isn't there yet: it's where that is.
        let one = model.points.iter().find(|point| point.name == name && !parts.is_empty())?;
        find_added(of, &parts, one, &model)
    });
    added.or_else(|| parts.iter().find(|(_, n)| *n == name).map(|(part, _)| Point { part: *part, place: None }))
}

/// The names of `of`'s points, the file's first. Of two added with one name the first is
/// meant ([`find_point`]), so with that one on a part that's gone neither can be used.
fn names_of_points(world: &World, of: Entity) -> Vec<String> {
    let parts = parts_of_model(world, of);
    let mut names: Vec<String> = Vec::new();
    let mut add = |name: &str| if !names.iter().any(|n| n == name) { names.push(name.to_owned()) };
    parts.iter().for_each(|(_, name)| add(name));
    if let Some(model) = added_to(world, of).filter(|_| !parts.is_empty()) {
        let first = |nth: usize, name: &str| !model.points[..nth].iter().any(|before| before.name == name);
        let usable = model.points.iter().enumerate().filter(|(nth, point)| first(*nth, &point.name) && find_added(of, &parts, point, &model).is_some());
        usable.for_each(|(_, point)| add(&point.name));
    }
    names
}

/// Why nothing can be attached to `of` at `point`, which it hasn't got.
fn why_no_point(world: &World, of: Entity, point: &str) -> String {
    if let Some(added) = added_to(world, of).and_then(|model| model.points.into_iter().find(|added| added.name == point)) {
        return format!("the point \"{point}\" of {} is on \"{}\", which its model hasn't got any more", name_of(world, of), added.on);
    }
    let has = names_of_points(world, of);
    let has = if has.is_empty() { "none".to_owned() } else { has.join(", ") };
    format!("{} has no attach point \"{point}\" (it has: {has})", name_of(world, of))
}

/// Where `part` of `object` is from it: its location and rotation. Not its size:
/// skeletons are often made in centimetres and sized down, and what's put in a hand
/// shouldn't be. Nothing if it isn't a part of it any more.
fn pose_of(world: &World, object: Entity, part: Entity) -> Option<Transform> {
    let mut pose = *world.get::<Transform>(part)?;
    let mut at = world.get::<ChildOf>(part)?.parent();
    while at != object {
        pose = world.get::<Transform>(at)?.mul_transform(pose);
        at = world.get::<ChildOf>(at)?.parent();
    }
    Some(pose.with_scale(Vec3::ONE))
}

fn version(world: &World) -> u32 {
    world.get_resource::<ModelImports>().map_or(0, ModelImports::version)
}

/// The kind of `of`: an object's, or a component's.
fn model_kind(world: &World, of: Entity) -> Option<&ObjectKind> {
    crate::level::components::kind_of(world.get::<LevelObject>(of), world.get::<crate::level::ObjectComponent>(of))
}

/// Whether `of` isn't one of the parts of a model: an object attached to it, or a
/// component.
fn not_part(world: &World, of: Entity) -> bool {
    world.get::<LevelObject>(of).is_some() || world.get::<crate::level::ObjectComponent>(of).is_some()
}

/// Whether `object` (or a model component) is a model whose parts aren't there (yet).
fn is_loading(world: &World, object: Entity) -> bool {
    // (A model component without a file has none to wait for.)
    let object_model = world.get::<LevelObject>(object).is_some();
    let model = matches!(model_kind(world, object), Some(ObjectKind::Model { path, .. }) if object_model || !path.is_empty());
    model && !has_parts(world.get::<Children>(object), |e| not_part(world, e))
}

fn name_of(world: &World, of: Entity) -> String {
    world.get::<Name>(of).map_or_else(|| of.to_string(), |name| format!("\"{name}\""))
}

/// Whether it exists, not removed until play stops (`world.despawn`).
pub(super) fn is_there(world: &World, of: Entity) -> bool {
    world.get_entity(of).is_ok_and(|e| !e.contains::<Disabled>())
}

/// Where `parent` is in the world. The player's view in first person, and its arm, only
/// follow after the actors: those as the player looks this frame, so what's put there and
/// keeps its place or turn keeps it in a fast turn too. In third person the view goes by
/// last frame's; only the arm by this frame's look.
fn place_now(world: &mut World, parent: Entity) -> Transform {
    let is_view = world.get::<PlayerCamera>(parent).is_some();
    let is_arm = world.get::<PlayerViewArm>(parent).is_some();
    match eyes_now(world) {
        Some((eyes, first_person)) if is_arm || (is_view && first_person) => eyes,
        _ => world_transform(world, parent),
    }
}

/// `transform.attach_to` (`by_game`), or as the level has it. What it can't do is an
/// error, with why if that's for the log. One attached in the level waits for a point
/// its object's model hasn't got (it may be added in the Model tab), where game code is
/// refused.
fn attach(world: &mut World, child: Entity, parent: Entity, point: &str, offset: Transform, rules: AttachRules, by_game: bool) -> Result<(), Option<String>> {
    if !is_there(world, child) || !is_there(world, parent) || !offset.is_finite() {
        return Err(None);
    }
    let mut up = Some(parent);
    while let Some(at) = up {
        if at == child {
            return Err(None);
        }
        up = world.get::<ChildOf>(at).map(ChildOf::parent);
    }
    if world.get::<Character>(child).is_some() {
        return Err(Some(format!("{} is a character, which its own movement moves", name_of(world, child))));
    }
    let (place, attached) = attached_at(world, child, parent, point, offset, rules, by_game)?;
    if let Some(why) = mobility_warning(world, child, parent) {
        warn!("{why}");
    }
    take_along(world, child);
    let mut child = world.entity_mut(child);
    if by_game {
        // Not as the level has it any more, until Stop.
        child.remove::<LevelAttach>();
    }
    child.insert((ChildOf(parent), place, attached));
    // Hidden by itself only, not with what it's attached to.
    if child.get::<Visibility>() == Some(&Visibility::Inherited) {
        child.insert(Visibility::Visible);
    }
    Ok(())
}

/// Attaches what game code made that isn't an object (a particle system it spawned) to
/// `point` of `parent` ("" for the object itself), `offset` from there, as
/// `transform.attach_to` with [`AttachRules::SNAP`]: why not, if there's something to
/// say.
pub(crate) fn attach_made(world: &mut World, child: Entity, parent: Entity, point: &str, offset: Transform) -> Result<(), Option<String>> {
    attach(world, child, parent, point, offset, AttachRules::SNAP, true)
}

/// How `child` would be attached to `point` of `parent` ("" for none), `offset` from it
/// as `rules` say: its `Transform` then, and its [`Attached`]. A point the model hasn't
/// got is waited for, but refused to game code (`by_game`), with why.
fn attached_at(world: &mut World, child: Entity, parent: Entity, point: &str, mut offset: Transform, rules: AttachRules, by_game: bool) -> Result<(Transform, Attached), Option<String>> {
    // (One that is already, as saved, is kept to the bit.)
    if !offset.rotation.is_normalized() {
        offset.rotation = if offset.rotation.length_squared() > 1e-6 { offset.rotation.normalize() } else { Quat::IDENTITY };
    }
    let mut at_point = None;
    if !point.is_empty() {
        let part = find_point(world, parent, point);
        if part.is_none() && !is_loading(world, parent) && by_game {
            return Err(Some(why_no_point(world, parent, point)));
        }
        let pose = part.and_then(|part| part.pose(world, parent)).unwrap_or_default();
        let waiting = part.is_none().then_some((rules, offset));
        at_point = Some(AtPoint { name: point.to_owned(), part, version: version(world), pose, waiting, placed: default(), missed: false });
    }
    let now = world_transform(world, child);
    let target = place_now(world, parent).mul_transform(at_point.as_ref().map_or_else(default, |at| at.pose));
    let mut attached = Attached { offset: rules.offset(offset, target, now), point: at_point, by_game };
    let place = attached.place();
    if let Some(point) = &mut attached.point {
        point.placed = place;
    }
    Ok((place, attached))
}

/// Why `child` attached to `parent` would light wrongly: it's Static, or a light that's
/// Baked (or Both), and `parent` isn't Static, so what's baked stays where it was baked
/// once that moves. Unreal refuses it ("Static can't be attached to Movable"); here it's
/// said, in the log as it's attached and under Properties > Attach. `None` if it's fine.
pub fn mobility_warning(world: &World, child: Entity, parent: Entity) -> Option<String> {
    use crate::{bake::StaticGeometry, render::{LightMobility, NosPointLight}};
    let owner = crate::level::components::owner_of(world, parent).unwrap_or(parent);
    if world.get::<StaticGeometry>(owner).is_some() || world.get::<LevelObject>(owner).is_none() {
        return None;
    }
    let (what, or) = if world.get::<StaticGeometry>(child).is_some() {
        ("is Static", "this one Movable")
    } else if world.get::<NosPointLight>(child).is_some_and(|light| light.mode != LightMobility::Dynamic) && world.get::<LevelObject>(child).is_some() {
        ("is a Baked light", "this light Dynamic")
    } else {
        return None;
    };
    let (child, owner) = (name_of(world, child), name_of(world, owner));
    Some(format!(
        "{child} {what} but is attached to {owner}, which is Movable: what's baked of it stays where it was baked if that \
         moves. Make {owner} Static, or {or}"
    ))
}

/// Puts the component `child` on `parent`, its object or another of that one's
/// components, at `point` of that one's model ("" for none), `offset` from it as `rules`
/// say: as its object's data has it (`by_game` false: a point that isn't there is waited
/// for) or as game code asks. An error, with why for the log if there's one, if either
/// is gone, they aren't of one object, `parent` is on `child`, or (game code) there's no
/// such point. Unreal: `USceneComponent::AttachToComponent`.
pub(crate) fn attach_component(world: &mut World, child: Entity, parent: Entity, point: &str, offset: Transform, rules: AttachRules, by_game: bool) -> Result<(), Option<String>> {
    use crate::level::components::owner_of;
    if !is_there(world, child) || !is_there(world, parent) || !offset.is_finite() {
        return Err(None);
    }
    let owner = owner_of(world, child).ok_or(None)?;
    if owner_of(world, parent).unwrap_or(parent) != owner {
        return Err(Some(format!("{} is no component of {}'s object (an object is attached with transform.attach_to)", name_of(world, parent), name_of(world, child))));
    }
    let mut up = Some(parent);
    while let Some(at) = up.filter(|at| *at != owner) {
        if at == child {
            return Err(Some(format!("{} is on {}", name_of(world, parent), name_of(world, child))));
        }
        up = world.get::<ChildOf>(at).map(ChildOf::parent);
    }
    let on = world.get::<ChildOf>(child).map(ChildOf::parent) == Some(parent);
    let now = world.get::<Attached>(child);
    let at_point = now.and_then(|a| a.point.as_ref()).map_or("", |p| p.name.as_str());
    // As the level has it already: only its offset may be new.
    if !by_game && on && at_point == point && now.is_none_or(|a| !a.by_game) {
        let Some(mut attached) = world.get_mut::<Attached>(child) else {
            world.entity_mut(child).insert(offset);
            return Ok(());
        };
        attached.offset = offset;
        let place = attached.place();
        if let Some(point) = &mut attached.point {
            (point.placed, point.waiting) = (place, None);
        }
        world.entity_mut(child).insert(place);
        return Ok(());
    }
    let (place, attached) = attached_at(world, child, parent, point, offset, rules, by_game)?;
    let mut entity = world.entity_mut(child);
    if !on {
        entity.insert(ChildOf(parent));
    }
    // On its object as it is, nothing is kept of it.
    if parent == owner && point.is_empty() && !by_game {
        entity.remove::<Attached>();
    } else {
        entity.insert(attached);
    }
    entity.insert(place);
    Ok(())
}

/// The component `child` back onto its object itself, where it is now; false if it's on
/// that already (or isn't a component).
pub(crate) fn detach_component(world: &mut World, child: Entity) -> bool {
    let Some(owner) = crate::level::components::owner_of(world, child) else { return false };
    let on_owner = world.get::<ChildOf>(child).map(ChildOf::parent) == Some(owner);
    if on_owner && world.get::<Attached>(child).is_none_or(|a| a.point.is_none()) {
        return false;
    }
    let _ = attach_component(world, child, owner, "", Transform::IDENTITY, AttachRules::KEEP_PLACE, true);
    true
}

/// The components on the component `removed` (not those removed already) put on what
/// that one is on, at its point, where they are now, by game code (Stop puts them back):
/// as Properties' Components list does when one is removed. Unreal:
/// `UActorComponent::DestroyComponent(bPromoteChildren = true)`.
pub(crate) fn promote_components_on(world: &mut World, removed: Entity) {
    use bevy::ecs::entity_disabling::Disabled;
    let Some(parent) = component_parent(world, removed) else { return };
    let point = world.get::<Attached>(removed).and_then(|a| a.point.as_ref()).map_or(String::new(), |p| p.name.clone());
    let on: Vec<Entity> = world.get::<Children>(removed).map_or(Vec::new(), |children| {
        let is_on = |e: &Entity| world.get::<crate::level::ObjectComponent>(*e).is_some() && world.get::<Disabled>(*e).is_none();
        children.iter().filter(is_on).collect()
    });
    for child in on {
        if attach_component(world, child, parent, &point, Transform::IDENTITY, AttachRules::KEEP_PLACE, true).is_err() {
            // Its point isn't there now: on that one itself, where it is.
            let _ = attach_component(world, child, parent, "", Transform::IDENTITY, AttachRules::KEEP_PLACE, true);
        }
    }
}

/// What the component `component` is on: another component of its object, or the
/// object itself; `None` for what isn't one.
pub(crate) fn component_parent(world: &World, component: Entity) -> Option<Entity> {
    world.get::<crate::level::ObjectComponent>(component)?;
    world.get::<ChildOf>(component).map(ChildOf::parent)
}

/// Where the component `component` is now, from `to` (its object, or another of its
/// components) at `point` of its model ("" for none): its transform there, so it stays
/// where it is (Unreal's `KeepWorldTransform`). Nothing if `to` is on it, or the point
/// isn't there. What Properties' Components list puts one on another with.
pub fn component_place_kept(world: &World, component: Entity, to: Entity, point: &str) -> Option<Transform> {
    let mut up = Some(to);
    while let Some(at) = up {
        if at == component {
            return None;
        }
        up = world.get::<ChildOf>(at).map(ChildOf::parent);
    }
    let mut target = world_transform(world, to);
    if !point.is_empty() {
        target = target.mul_transform(find_point(world, to, point)?.pose(world, to)?);
    }
    Some(from(target, world_transform(world, component)))
}

/// `local`, a `Transform` of `entity` (from what it's attached to), as its level data
/// keeps it: from the point it's at, if it's at one. What the viewport's gizmo moves a
/// component with.
pub fn level_offset(entity: EntityRef, local: Transform) -> Transform {
    match entity.get::<Attached>().and_then(|a| a.point.as_ref()) {
        Some(point) => from(point.pose, local),
        None => local,
    }
}

/// Lets go of `child` where it is; false if it isn't attached. Physics moves it again
/// if it's set to. One attached in the level isn't any more, until Stop.
pub(crate) fn detach(world: &mut World, child: Entity) -> bool {
    if world.get::<Attached>(child).is_none() {
        return false;
    }
    world.entity_mut(child).remove::<LevelAttach>();
    let place = world_transform(world, child);
    // A later attach starts from where it is then, not from here.
    if let Some(mut lag) = world.get_mut::<AttachLag>(child) {
        lag.last = None;
    }
    let mut entity = world.entity_mut(child);
    entity.remove::<(ChildOf, Attached)>().insert(place);
    if entity.get::<Visibility>() == Some(&Visibility::Visible) {
        entity.insert(Visibility::Inherited);
    }
    true
}

/// The objects attached to `to` itself or a part of it, those that are gone left out.
pub(crate) fn attached_to(world: &World, to: Entity) -> Vec<Entity> {
    let of_part = |part| world.get::<Children>(part).map(|c| c.to_vec()).unwrap_or_default();
    let mut found: Vec<Entity> = own_parts(world, to).into_iter().flat_map(of_part).collect();
    let component = |e: Entity| world.get::<crate::level::ObjectComponent>(e).is_some();
    found.retain(|e| world.get::<Attached>(*e).is_some() && world.get::<Disabled>(*e).is_none() && !component(*e));
    found
}

/// The objects attached to `to`, and those attached to them, and so on.
pub(crate) fn all_attached_to(world: &World, to: Entity) -> Vec<Entity> {
    let mut found = attached_to(world, to);
    let mut next = 0;
    while let Some(&one) = found.get(next) {
        found.extend(attached_to(world, one));
        next += 1;
    }
    found
}

/// What `who` carries: what's attached to it, and to the player's view if it's the
/// player.
pub(super) fn carried_by(world: &mut World, who: Entity) -> Vec<Entity> {
    let mut found = all_attached_to(world, who);
    if world.get::<PlayerController>(who).is_some() {
        let mut views = world.query_filtered::<Entity, Or<(With<PlayerCamera>, With<PlayerViewArm>)>>();
        let views: Vec<Entity> = views.iter(world).collect();
        found.extend(views.into_iter().flat_map(|view| all_attached_to(world, view)));
    }
    found
}

// ---------------------------------------------------------------------------
// Attached in the level
// ---------------------------------------------------------------------------

/// An object's place as the level keeps it: its `Transform`, but from the point it's
/// attached to rather than from the object that point is of.
pub(crate) fn level_place(entity: EntityRef) -> Option<Transform> {
    let transform = *entity.get::<Transform>()?;
    let Some(attached) = entity.get::<Attached>() else { return Some(transform) };
    match &attached.point {
        // Its own offset, as put, while nothing moved it from there: exact over any
        // number of saves, where the way back through the point's pose isn't.
        Some(point) if point.placed == transform => Some(attached.offset),
        Some(point) => Some(from(point.pose, transform)),
        None => Some(transform),
    }
}

/// The object of the level called `name`, but `but`: none removed until Stop nor made
/// while playing (Stop takes those away, and what's attached with them).
fn level_object_named(world: &World, name: &str, but: Entity) -> Option<Entity> {
    if name.is_empty() {
        return None;
    }
    // (Nothing spawned in play may not be known to the world yet.)
    let mut objects = world.try_query_filtered::<(Entity, &Name), With<LevelObject>>()?;
    let in_level = |e: Entity| world.get::<SpawnedInPlay>(e).is_none();
    objects.iter(world).filter(|(e, n)| *e != but && n.as_str() == name && in_level(*e)).map(|(e, _)| e).min()
}

/// Puts `entity` as `attach` says, `place` from what that attaches it to (or in the
/// level for none): for an object of the level as it's spawned or set to its data.
pub(crate) fn set_level_attach(world: &mut World, entity: Entity, attach: Option<&LevelAttach>, place: Transform) {
    let same = world.get::<LevelAttach>(entity) == attach && world.get::<Attached>(entity).is_some_and(|a| !a.by_game);
    if same {
        let Some(mut attached) = world.get_mut::<Attached>(entity) else { return };
        attached.offset = place;
        let now = attached.place();
        if let Some(point) = &mut attached.point {
            (point.placed, point.waiting) = (now, None);
        }
        world.entity_mut(entity).insert(now);
        return;
    }
    if world.get::<Attached>(entity).is_some() {
        let mut child = world.entity_mut(entity);
        child.remove::<(ChildOf, Attached)>();
        if child.get::<Visibility>() == Some(&Visibility::Visible) {
            child.insert(Visibility::Inherited);
        }
    }
    let mut child = world.entity_mut(entity);
    child.insert(place);
    let Some(attach) = attach else {
        child.remove::<LevelAttach>();
        return;
    };
    child.insert(attach.clone());
    // Its object may come later (`attach_in_level` says why not then).
    let _ = attach_as_level(world, entity);
}

/// Attaches `entity` as its [`LevelAttach`] says, from where it is now (its
/// `Transform`, from that). Why not, for the log, if it can't be: no object of that
/// name (yet), a loop, or it's a character.
fn attach_as_level(world: &mut World, entity: Entity) -> Result<(), String> {
    let Some(wanted) = world.get::<LevelAttach>(entity).cloned() else { return Ok(()) };
    let name = name_of(world, entity);
    let Some(parent) = level_object_named(world, &wanted.to, entity) else {
        return Err(format!("{name} is attached to \"{}\", which the level hasn't got: it stays where it is", wanted.to));
    };
    let mut up = Some(parent);
    while let Some(at) = up {
        if at == entity {
            return Err(format!("{name} can't be attached to \"{}\", which is attached to it", wanted.to));
        }
        up = world.get::<ChildOf>(at).map(ChildOf::parent);
    }
    if world.get::<Character>(entity).is_some() {
        return Err(format!("{name} is a character, which its own movement moves: not attached"));
    }
    let offset = world.get::<Transform>(entity).copied().unwrap_or_default();
    attach(world, entity, parent, &wanted.point, offset, AttachRules::SNAP, false).map_err(|why| why.unwrap_or_else(|| format!("{name} can't be attached")))
}

/// Attaches the objects of the level that wait to be: their object spawned after them,
/// renamed to the name they're attached to, or back. Says once why one can't be.
pub(crate) fn attach_waiting(world: &mut World) {
    let mut waiting = world.query_filtered::<Entity, (With<LevelAttach>, Without<Attached>, Without<Disabled>)>();
    let waiting: Vec<Entity> = waiting.iter(world).collect();
    for entity in waiting {
        let _ = attach_as_level(world, entity);
    }
}

/// [`attach_waiting`] each frame something it may wait for changed: an object came,
/// was renamed or was attached otherwise. The log says once why one can't be.
#[allow(clippy::type_complexity)]
fn attach_in_level(
    world: &mut World,
    waiting: &mut QueryState<Entity, (With<LevelAttach>, Without<Attached>)>,
    changed: &mut QueryState<(), Or<(Added<LevelObject>, Changed<Name>, Changed<LevelAttach>)>>,
    mut told: Local<Vec<(Entity, String)>>,
) {
    let waiting: Vec<Entity> = waiting.iter(world).collect();
    if waiting.is_empty() {
        told.clear();
        return;
    }
    if changed.iter(world).next().is_none() && waiting.iter().all(|e| told.iter().any(|(t, _)| t == e)) {
        return;
    }
    for entity in waiting {
        match attach_as_level(world, entity) {
            Ok(()) => told.retain(|(e, _)| *e != entity),
            Err(why) if !told.iter().any(|(e, said)| *e == entity && *said == why) => {
                warn!("{why}");
                told.retain(|(e, _)| *e != entity);
                told.push((entity, why));
            }
            Err(_) => {}
        }
    }
}

/// Objects spawned together from code (a prefab: `made`, each with its data): one
/// attached to another of them is attached to that one, not to an object of that name
/// elsewhere (the level's, another copy).
pub(crate) fn attach_within(world: &mut World, made: &[(Entity, &crate::level::LevelObjectData)]) {
    for (child, data) in made {
        let Some(wanted) = data.attach.as_ref() else { continue };
        let Some(&(parent, _)) = made.iter().find(|(e, other)| other.name == wanted.to && e != child) else { continue };
        if world.get::<ChildOf>(*child).map(ChildOf::parent) == Some(parent) {
            continue;
        }
        if world.get::<Attached>(*child).is_some() {
            world.entity_mut(*child).remove::<(ChildOf, Attached)>();
        }
        let offset = Transform::from(&data.transform);
        world.entity_mut(*child).insert(offset);
        if let Err(Some(why)) = attach(world, *child, parent, &wanted.point, offset, AttachRules::SNAP, false) {
            warn!("{why}");
        }
    }
}

/// Lets go of `child`, attached in the level, where it is, and it isn't any more (its
/// object was deleted: Unreal's attached actors stay, detached).
pub(crate) fn detach_from(world: &mut World, child: Entity) {
    if !detach(world, child) {
        world.entity_mut(child).remove::<LevelAttach>();
    }
}

/// `child` stops being attached but waits, where it is from its object, for one of that
/// name to attach to again ([`attach_waiting`]): its object is being built anew.
pub(crate) fn wait_to_attach(world: &mut World, child: Entity) {
    let Some(place) = world.get_entity(child).ok().and_then(level_place) else { return };
    let mut entity = world.entity_mut(child);
    if entity.take::<Attached>().is_some() {
        entity.remove::<ChildOf>().insert(place);
    }
}

/// Where `object` is now, seen from what `to` would attach it to (an object of the level
/// by its name, at a point of it), so attached there it stays where it is: its
/// transform then, as Unreal's `KeepWorldTransform`; for none, where it is in the level.
/// Nothing if `to` names no object, itself or one attached to it, or a point its model
/// hasn't got (or not yet: still loading). What Properties and Scene attach and let go
/// with.
pub fn place_kept_attached(world: &World, object: Entity, to: Option<&LevelAttach>) -> Option<Transform> {
    let now = world_transform(world, object);
    let Some(to) = to else { return Some(now) };
    let parent = level_object_named(world, &to.to, object)?;
    let mut up = Some(parent);
    while let Some(at) = up {
        if at == object {
            return None;
        }
        up = world.get::<ChildOf>(at).map(ChildOf::parent);
    }
    let mut target = world_transform(world, parent);
    if !to.point.is_empty() {
        target = target.mul_transform(find_point(world, parent, &to.point)?.pose(world, parent)?);
    }
    Some(from(target, now))
}

/// The names of the points of `of`'s model things can be attached to:
/// [`TransformGroup::attach_points`], for tools.
pub fn attach_points_of(world: &World, of: Entity) -> Vec<String> {
    names_of_points(world, of)
}

/// What simulates physics is let go of as play starts, where it is, as Unreal's
/// simulated components; Stop attaches it again.
fn let_go_of_simulated(world: &mut World, props: &mut QueryState<Entity, (With<PhysicsProp>, With<LevelAttach>, With<Attached>)>) {
    let props: Vec<Entity> = props.iter(world).collect();
    for prop in props {
        detach(world, prop);
    }
}

impl TransformGroup<'_, '_> {
    /// Attaches `child` to `parent`, `offset` from it in the parent's own
    /// directions (−Z ahead, +Y up): from then on it moves and turns with it,
    /// the same frame, until [`TransformGroup::detach`] or play stops. Its
    /// transform is then `offset`, relative to the parent. Nothing if either is
    /// gone or `parent` is attached to `child`. [`TransformGroup::attach_to`] has
    /// more: a bone to attach to, and keeping its place or size; what it says of
    /// attached objects goes for this too. Unreal: `AActor::AttachToActor`.
    pub fn attach(self, child: Entity, parent: Entity, offset: Transform) {
        self.attach_as(child, parent, "", offset, AttachRules::SNAP, "transform.attach");
    }

    /// Attaches `child` to `point` of `parent`: a bone or an empty of its model by
    /// its name in Blender, or a point added to the model in the editor's Model tab
    /// ([`TransformGroup::attach_points`]; of two with one name the added one), or ""
    /// for the object itself. From then on it moves and turns with it, the same frame its
    /// animation moves it, until [`TransformGroup::detach`] or play stops.
    ///
    /// `rules` say what becomes of its location, rotation and size: from the point,
    /// with `offset` (metres and turn in the point's own directions), or kept as
    /// they are in the world now ([`AttachRules`]). A point has no size of its own,
    /// whatever the skeleton's is; the object's counts.
    ///
    /// One attached in the level is then attached here instead, until Stop puts it back.
    /// While attached:
    /// - its transform is from the object it's attached to, also at a point: moved by
    ///   `set_of` or `teleport`, it stays attached there
    /// - physics doesn't move it; let go of, it does again, from standing still,
    ///   unless turned off (`physics.set_simulating`)
    /// - it's solid, but not for what carries it nor for what else that carries
    /// - it's hidden, destroyed and Static by itself: a Static one's baked light and
    ///   shadow stay where they were. If what it's attached to is destroyed, it's let
    ///   go of where it is
    ///
    /// For a model still loading, it's there once the model is. Its file changed in
    /// the editor, the point is found again by its name; gone, it stays where the
    /// point was, and the log says so. False, and it stays as it was, if either is
    /// gone, `parent` is attached to `child`, there's no such point or `child` is a
    /// character (the log says so). Unreal: `AActor::AttachToActor` with a
    /// `SocketName` and `FAttachmentTransformRules`; Unity: `Transform.SetParent`
    /// with a bone; Godot: `BoneAttachment3D`.
    pub fn attach_to(self, child: Entity, parent: Entity, point: &str, offset: Transform, rules: AttachRules) -> bool {
        self.attach_as(child, parent, point, offset, rules, "transform.attach_to")
    }

    /// [`Self::attach_to`], called as `called` (what a refusal's warning names).
    fn attach_as(self, child: Entity, parent: Entity, point: &str, offset: Transform, rules: AttachRules, called: &'static str) -> bool {
        // A Baked light's light stays where it was baked: it can't be moved.
        if super::light::refuses_change(self.ctx.ecs, child, called) {
            return false;
        }
        match attach(self.ctx.ecs, child, parent, point, offset, rules, true) {
            Ok(()) => true,
            Err(why) => {
                if let Some(why) = why {
                    self.ctx.log().write(LogLevel::Warning, &format!("{called}: not attached, as {why}"));
                }
                false
            }
        }
    }

    /// The names of what things can be attached to on `of`'s model, parents first:
    /// its bones, its empties and its objects, as named in Blender; then the points
    /// added in the editor's Model tab, but for those on a part it hasn't got any more.
    /// None for what isn't a model, or one that's still loading. Unreal:
    /// `USceneComponent::GetAllSocketNames`.
    pub fn attach_points(self, of: Entity) -> Vec<String> {
        names_of_points(self.ctx.ecs, of)
    }

    /// Where `point` of `of`'s model is in the world, and the way it's turned: the
    /// end of a gun, a monster's mouth. As last drawn, for one that's animated: the
    /// animations move on after the classes' `on_tick`. Its size is the object's.
    /// Nothing if it has no such point. Unreal: `USceneComponent::GetSocketTransform`.
    pub fn attach_point(self, of: Entity, point: &str) -> Option<Transform> {
        let world = &*self.ctx.ecs;
        let pose = find_point(world, of, point)?.pose(world, of)?;
        Some(world_transform(world, of).mul_transform(pose))
    }

    /// What `child` is attached to: the object, also at a point of it, by game code or
    /// in the level (Properties > Transform > Attached To). Nothing if it isn't
    /// attached. Unreal: `AActor::GetAttachParentActor`.
    pub fn attach_parent(self, child: Entity) -> Option<Entity> {
        self.ctx.get::<Attached>(child)?;
        self.ctx.get::<ChildOf>(child).map(ChildOf::parent)
    }

    /// The objects attached to `parent`, at any point of it, by game code or in the
    /// level; not those attached to them. Unreal: `AActor::GetAttachedActors`.
    pub fn attached_to(self, parent: Entity) -> Vec<Entity> {
        attached_to(self.ctx.ecs, parent)
    }

    /// Lets an attached object catch up with its place instead of keeping to
    /// it, for things that should feel carried: it moves toward its place
    /// `location_speed` and turns toward its turn `rotation_speed` (each the
    /// share of the way it closes a second, as `1 - e^(-speed * seconds)`;
    /// 0 keeps it there at once, the default). Kept through `attach` and
    /// `detach` until play stops; worked out after the player's view has moved,
    /// so a lag of 0 still follows the view the same frame. Unreal:
    /// `USpringArmComponent::CameraLagSpeed` and `CameraRotationLagSpeed`
    /// (`bEnableCameraLag`, `bEnableCameraRotationLag`).
    pub fn set_attach_lag(self, child: Entity, location_speed: f32, rotation_speed: f32) {
        let world = &mut *self.ctx.ecs;
        let Ok(mut entity) = world.get_entity_mut(child) else {
            return;
        };
        // Below 0 and NaN count as 0.
        let (location_speed, rotation_speed) = (location_speed.max(0.0), rotation_speed.max(0.0));
        if location_speed == 0.0 && rotation_speed == 0.0 {
            entity.remove::<AttachLag>();
            // Back in its place.
            if let Some(place) = entity.get::<Attached>().map(Attached::place) {
                entity.insert(place);
            }
            return;
        }
        match entity.get_mut::<AttachLag>() {
            Some(mut lag) => (lag.location_speed, lag.rotation_speed) = (location_speed, rotation_speed),
            None => {
                entity.insert(AttachLag { location_speed, rotation_speed, last: None });
            }
        }
    }

    /// Lets go of an attached object where it is now. Physics moves it from there if
    /// it's set to, from standing still: give it a speed with `physics.set_velocity`
    /// or a push to throw it. One attached in the level stays let go of until Stop,
    /// which attaches it again. Nothing if it isn't attached. Unreal:
    /// `AActor::DetachFromActor`.
    pub fn detach(self, child: Entity) {
        detach(self.ctx.ecs, child);
    }
}

/// An attached object was put at `to`, from the object it's attached to
/// ([`crate::teleport`]): its place from now on, also with a lag. Nothing for one
/// that isn't attached.
pub(crate) fn set_attached_place(world: &mut World, child: Entity, to: Transform) {
    let Some(mut attached) = world.get_mut::<Attached>(child) else { return };
    attached.moved(to);
    let place = world_transform(world, child);
    if let Some(mut lag) = world.get_mut::<AttachLag>(child) {
        lag.last = Some(place);
    }
}

impl Attached {
    /// It was put at `to`, from the object it's attached to.
    fn moved(&mut self, to: Transform) {
        self.offset = match &mut self.point {
            None => to,
            Some(point) => {
                point.placed = to;
                point.waiting = None;
                from(point.pose, to)
            }
        };
    }
}

/// Before the level is put back as it was: what game code attached is let go of (what
/// the level attaches stays, or is attached again as the level is put back).
#[allow(clippy::type_complexity)]
fn detach_all(mut commands: Commands, mut attached: Query<(Entity, Option<&Attached>, Option<&mut Visibility>, Has<crate::level::ObjectComponent>), Or<(With<Attached>, With<AttachLag>)>>) {
    for (entity, attached, visibility, component) in &mut attached {
        commands.entity(entity).remove::<AttachLag>();
        // A component is put back on what the level has it on as its object is.
        if attached.is_some_and(|a| !a.by_game) || component {
            continue;
        }
        if let Some(mut shown) = visibility.filter(|v| **v == Visibility::Visible) {
            *shown = Visibility::Inherited;
        }
        commands.entity(entity).remove::<(ChildOf, Attached)>();
    }
}

/// Puts each object that's attached to a point, or has a lag, where it is this frame:
/// with the point, or a share of the way to its place. What carries others first.
#[allow(clippy::type_complexity)]
fn place_attached(world: &mut World, attached: &mut QueryState<(Entity, &ChildOf, &Attached, Has<AttachLag>)>) {
    let mut list: Vec<(usize, Entity, Entity)> = attached
        .iter(world)
        .filter(|(.., attached, lags)| attached.point.is_some() || *lags)
        .map(|(child, of, ..)| {
            let mut depth = 0;
            let mut at = child;
            while let Some(up) = world.get::<ChildOf>(at) {
                at = up.parent();
                depth += 1;
            }
            (depth, child, of.parent())
        })
        .collect();
    if list.is_empty() {
        return;
    }
    list.sort();
    let dt = world.resource::<Time>().delta_secs();
    for (_, child, parent) in list {
        follow_point(world, child, parent);
        let Some(place) = world.get::<Attached>(child).map(Attached::place) else { continue };
        let parent_place = world_transform(world, parent);
        let local = match world.get_mut::<AttachLag>(child) {
            None => place,
            Some(mut lag) => {
                let target = parent_place.mul_transform(place);
                let share = |speed: f32| if speed > 0.0 { 1.0 - (-speed * dt).exp() } else { 1.0 };
                let now = match lag.last {
                    None => target,
                    Some(last) => Transform {
                        translation: last.translation.lerp(target.translation, share(lag.location_speed)),
                        rotation: last.rotation.slerp(target.rotation, share(lag.rotation_speed)),
                        scale: target.scale,
                    },
                };
                lag.last = Some(now);
                from(parent_place, now)
            }
        };
        if let Some(mut transform) = world.get_mut::<Transform>(child) {
            transform.set_if_neq(local);
        }
        if let Some(point) = world.get_mut::<Attached>(child).and_then(|a| a.into_inner().point.as_mut()) {
            point.placed = local;
        }
    }
}

/// Notes where the point `child` is attached to is now, if it's attached to one, and
/// whether game code moved it from there.
fn follow_point(world: &mut World, child: Entity, parent: Entity) {
    let Some(point) = world.get::<Attached>(child).and_then(|a| a.point.as_ref()) else { return };
    let seen = |part: Point| Some((part, part.pose(world, parent)?));
    // (Its points may have been changed in the editor since it was found.)
    let version = version(world);
    let known = point.part.filter(|_| point.version == version).and_then(seen);
    let found = known.or_else(|| find_point(world, parent, &point.name).and_then(seen));
    let waits = found.is_none() && is_loading(world, parent);
    let now = world.get::<Transform>(child).copied().unwrap_or_default();
    let parent_place = world_transform(world, parent);
    let lags = world.get::<AttachLag>(child).is_some();
    let Some(attached) = world.get_mut::<Attached>(child).map(Mut::into_inner) else { return };
    if !lags && attached.point.as_ref().is_some_and(|p| p.placed != now) {
        attached.moved(now);
    }
    let Some(point) = &mut attached.point else { return };
    point.version = version;
    if let Some((part, pose)) = found {
        (point.part, point.pose, point.missed) = (Some(part), pose, false);
        if let Some((rules, given)) = point.waiting.take() {
            attached.offset = rules.offset(given, parent_place.mul_transform(pose), parent_place.mul_transform(now));
        }
    } else if !waits && !std::mem::replace(&mut point.missed, true) {
        let name = point.name.clone();
        warn!("{} has no attach point \"{name}\" any more: {} stays where it was", name_of(world, parent), name_of(world, child));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::ActorContext,
        level::{spawn_object, HiddenInGame, LevelObjectData, Shape},
        physics::{ColliderOwner, PhysicsProp, PropBody},
        testing::{floor, run, solid, stop, test_app},
    };

    /// A model's point is waited for until its own parts are there: its components,
    /// there at once, aren't its parts.
    #[test]
    fn a_models_components_are_not_its_loaded_parts() {
        use crate::level::ObjectComponent;
        let mut world = World::new();
        let model = ObjectKind::Model { path: "lamp.glb".into(), animated: false, autoplay: None };
        let lamp = world.spawn(LevelObject(model)).id();
        world.spawn((ObjectComponent { name: "Bulb".into(), kind: ObjectKind::Empty }, ChildOf(lamp)));
        world.spawn((LevelObject(ObjectKind::Empty), ChildOf(lamp)));
        assert!(is_loading(&world, lamp), "neither what's attached nor a component is a part");
        world.spawn((Transform::default(), ChildOf(lamp)));
        assert!(!is_loading(&world, lamp));
    }

    fn cube(size: f32, at: Vec3) -> LevelObjectData {
        solid(Shape::Cuboid { size: [size; 3] }, Transform::from_translation(at))
    }

    fn crate_at(app: &mut App, at: Vec3) -> Entity {
        spawn_object(app.world_mut(), &LevelObjectData { physics: Some(PhysicsProp::default()), ..cube(1.0, at) })
    }

    fn ctx(app: &mut App, entity: Entity) -> ActorContext<'_> {
        ActorContext { ecs: app.world_mut(), entity }
    }

    /// Where it's drawn.
    fn drawn(app: &App, of: Entity) -> Transform {
        app.world().get::<GlobalTransform>(of).unwrap().compute_transform()
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        a.abs_diff_eq(b, 1e-3)
    }

    /// The parts of a robot's model as Blender's files have them, made in centimetres:
    /// Armature > Arm > Hand > Grip (an empty), and its mesh.
    fn rig(app: &mut App, robot: Entity) -> Entity {
        let world = app.world_mut();
        let part = |world: &mut World, name: &str, of: Entity, at: Transform| {
            world.spawn((Name::new(name.to_owned()), at, Visibility::default(), ChildOf(of))).id()
        };
        let scene = world.spawn((Transform::default(), Visibility::default(), ChildOf(robot))).id();
        let armature = part(world, "Armature", scene, Transform::from_scale(Vec3::splat(0.01)));
        let arm = part(world, "Arm", armature, Transform::from_xyz(0.0, 150.0, 0.0));
        let hand = part(world, "Hand", arm, Transform::from_xyz(50.0, 0.0, 0.0));
        part(world, "Grip", hand, Transform::from_xyz(10.0, 0.0, 0.0));
        let mesh = world.resource_mut::<Assets<Mesh>>().add(Cuboid::new(30.0, 30.0, 30.0));
        let body = part(world, "Robot.0", armature, Transform::from_xyz(0.0, 100.0, 0.0));
        world.entity_mut(body).insert(Mesh3d(mesh));
        arm
    }

    /// A model whose file isn't there, so its parts are those [`rig`] gives it.
    fn robot(app: &mut App, at: Transform) -> Entity {
        let kind = ObjectKind::Model { path: "Robot.glb".into(), animated: false, autoplay: None };
        spawn_object(app.world_mut(), &LevelObjectData::new("Robot", at, kind))
    }

    /// Swings the arms [`Swinging`] as an animation would: after the classes ran.
    #[derive(Component)]
    struct Swinging;

    fn swing(mut arms: Query<&mut Transform, With<Swinging>>) {
        for mut arm in &mut arms {
            arm.rotate_y(0.1);
        }
    }

    fn robot_app() -> App {
        let mut app = test_app(60.0);
        app.add_systems(PostUpdate, swing.in_set(bevy::app::Animation).before(TransformSystem::TransformPropagate));
        app
    }

    /// The points of the robot's model, as its settings file has them.
    fn give_points(app: &mut App, model: ModelImport) {
        app.world_mut().get_resource_or_init::<ModelImports>().remember(&"Robot.glb".into(), &model);
    }

    fn added(name: &str, on: &str, at: [f32; 3], turn: [f32; 3]) -> ModelPoint {
        ModelPoint { name: name.into(), on: on.into(), at, turn }
    }

    #[test]
    fn points_added_to_a_model_are_used_as_its_own() {
        let mut app = robot_app();
        let turned = Quat::from_rotation_y(0.5);
        let robot = robot(&mut app, Transform::from_xyz(2.0, 0.0, 0.0).with_rotation(turned));
        let thing = spawn_object(app.world_mut(), &cube(0.2, Vec3::new(-5.0, 0.5, 0.0)));
        let points = vec![
            added("Barrel", "Hand", [0.2, 0.0, 0.0], [0.0, 90.0, 0.0]),
            added("Head", "", [0.0, 1.8, 0.0], [0.0; 3]),
            added("Arm", "", [0.0, 3.0, 0.0], [0.0; 3]),
            added("Tail", "Tail Bone", [0.0; 3], [0.0; 3]),
            added("Head", "Hand", [0.0; 3], [0.0; 3]),
            added("Crown", "Tail Bone", [0.0; 3], [0.0; 3]),
            added("Crown", "Hand", [0.0; 3], [0.0; 3]),
        ];
        give_points(&mut app, ModelImport { points: points.clone(), ..default() });
        run(&mut app, 0.1);
        assert!(ctx(&mut app, thing).transform().attach_points(robot).is_empty(), "not loaded");
        assert_eq!(ctx(&mut app, thing).transform().attach_point(robot, "Head"), None, "nor is its own");
        let arm = rig(&mut app, robot);
        let mut ctx_of_thing = ctx(&mut app, thing);
        let transform = ctx_of_thing.transform();
        assert_eq!(transform.attach_points(robot), ["Armature", "Arm", "Hand", "Grip", "Barrel", "Head"], "not those on a part it hasn't got");
        assert_eq!(ctx(&mut app, thing).transform().attach_point(robot, "Crown"), None, "the first of two is meant, so it isn't listed either");
        let local = |app: &mut App, point: &str| {
            let at = ctx(app, thing).transform().attach_point(robot, point).unwrap();
            turned.inverse() * (at.translation - Vec3::X * 2.0)
        };
        assert!(near(local(&mut app, "Head"), Vec3::Y * 1.8), "the first of two");
        assert!(near(local(&mut app, "Arm"), Vec3::Y * 3.0), "it, not the file's own of that name");
        let hand = local(&mut app, "Hand");
        assert!(near(local(&mut app, "Barrel"), hand + Vec3::X * 0.2), "in metres, whatever the skeleton's size: {hand}");
        assert!(!ctx(&mut app, thing).transform().attach_to(thing, robot, "Tail", Transform::IDENTITY, AttachRules::SNAP));
        assert!(why_no_point(app.world(), robot, "Tail").contains("\"Tail Bone\""));

        // With the bone's pose of that frame, turned as the point is.
        app.world_mut().entity_mut(arm).insert(Swinging);
        let offset = Transform::from_xyz(0.0, 0.0, -0.1);
        assert!(ctx(&mut app, thing).transform().attach_to(thing, robot, "Barrel", offset, AttachRules::SNAP_KEEP_SIZE));
        let follows = |app: &mut App, at: Vec3, turn: f32| {
            let part = find_point(app.world(), robot, "Hand").unwrap().part;
            for _ in 0..5 {
                app.update();
                let (hand, held) = (drawn(app, part), drawn(app, thing));
                let facing = hand.rotation * Quat::from_rotation_y(turn);
                assert!(near(held.translation, hand.translation + hand.rotation * at + facing * offset.translation), "{held:?} {hand:?}");
                assert!(held.rotation.angle_between(facing) < 1e-3 && near(held.scale, Vec3::ONE));
            }
        };
        follows(&mut app, Vec3::X * 0.2, std::f32::consts::FRAC_PI_2);
        // Moved in the editor meanwhile, it goes there.
        let mut moved = points.clone();
        (moved[0].at, moved[0].turn) = ([0.0, 0.4, 0.0], [0.0; 3]);
        give_points(&mut app, ModelImport { points: moved, ..default() });
        follows(&mut app, Vec3::Y * 0.4, 0.0);
        // Taken away, it stays where the point was.
        let last = *app.world().get::<Transform>(thing).unwrap();
        give_points(&mut app, default());
        app.update();
        assert!(near(app.world().get::<Transform>(thing).unwrap().translation, last.translation));
        give_points(&mut app, ModelImport { points, ..default() });
        follows(&mut app, Vec3::X * 0.2, std::f32::consts::FRAC_PI_2);
    }

    /// A model made twice as big, or stood up, by its import settings keeps its points
    /// where they are on it.
    #[test]
    fn an_added_point_stays_where_it_is_on_a_model_of_another_size_or_stood_up() {
        let point = added("Top", "", [1.0, 2.0, 3.0], [0.0; 3]);
        for (model, at, up) in [
            (ModelImport::default(), Vec3::new(1.0, 2.0, 3.0), Vec3::Y),
            (ModelImport { scale: 2.0, ..default() }, Vec3::new(2.0, 4.0, 6.0), Vec3::Y),
            (ModelImport { up_axis: crate::import::UpAxis::Z, ..default() }, Vec3::new(1.0, 3.0, -2.0), Vec3::NEG_Z),
        ] {
            let place = place_of_point(&World::new(), Entity::PLACEHOLDER, &point, &model).unwrap();
            assert!(near(place.translation, at) && near(place.rotation * Vec3::Y, up), "{model:?}: {place:?}");
            let mut back = ModelPoint { turn: [10.0, 20.0, 30.0], ..point.clone() };
            let from_part = back.place(model.scale);
            back.put(from_part, model.scale);
            assert!(near(back.at.into(), point.at.into()) && Vec3::from(back.turn).abs_diff_eq(Vec3::new(10.0, 20.0, 30.0), 1e-3), "{back:?}");
        }
    }

    #[test]
    fn what_a_bone_holds_is_drawn_with_the_pose_of_that_frame() {
        let mut app = robot_app();
        let robot = robot(&mut app, Transform::from_xyz(2.0, 0.0, 0.0).with_rotation(Quat::from_rotation_y(0.5)));
        let arm = rig(&mut app, robot);
        let thing = spawn_object(app.world_mut(), &cube(0.2, Vec3::new(-5.0, 0.5, 0.0)));
        run(&mut app, 0.1);
        assert_eq!(ctx(&mut app, thing).transform().attach_points(robot), ["Armature", "Arm", "Hand", "Grip"], "not the mesh");
        let at = ctx(&mut app, thing).transform().attach_point(robot, "Grip").unwrap();
        assert!(near(at.translation, Vec3::X * 2.0 + Quat::from_rotation_y(0.5) * Vec3::new(0.6, 1.5, 0.0)), "{at:?}");
        assert_eq!(at.scale, Vec3::ONE, "not the skeleton's hundredth");
        assert_eq!(ctx(&mut app, thing).transform().attach_point(robot, "grip"), None);

        app.world_mut().entity_mut(arm).insert(Swinging);
        let offset = Transform::from_xyz(0.1, 0.0, 0.0);
        assert!(ctx(&mut app, thing).transform().attach_to(thing, robot, "Grip", offset, AttachRules::SNAP_KEEP_SIZE));
        assert_eq!(ctx(&mut app, thing).transform().attach_parent(thing), Some(robot));
        assert_eq!(ctx(&mut app, thing).transform().attached_to(robot), [thing]);
        for _ in 0..20 {
            app.update();
            let grip = find_point(app.world(), robot, "Grip").unwrap().part;
            let (grip, held) = (drawn(&app, grip), drawn(&app, thing));
            assert!(near(held.translation, grip.translation + grip.rotation * offset.translation), "{held:?} {grip:?}");
            assert!(held.rotation.angle_between(grip.rotation) < 1e-3 && near(held.scale, Vec3::ONE));
        }

        // Moved by the game, it stays there, from the hand.
        let before = *app.world().get::<Transform>(thing).unwrap();
        ctx(&mut app, thing).transform().set_of(thing, before.with_translation(before.translation + Vec3::Y * 0.5));
        for _ in 0..5 {
            app.update();
            let grip = drawn(&app, find_point(app.world(), robot, "Grip").unwrap().part);
            let held = drawn(&app, thing).translation;
            assert!(near(held, grip.translation + grip.rotation * offset.translation + Vec3::Y * 0.5), "{held} {grip:?}");
        }

        // The robot goes elsewhere: so does what it holds. Let go of, it stays.
        ctx(&mut app, thing).transform().teleport(robot, Transform::from_xyz(0.0, 0.0, 8.0), false);
        app.update();
        let held = drawn(&app, thing);
        assert!(held.translation.distance(Vec3::new(0.0, 1.5, 8.0)) < 1.0, "{held:?}");
        ctx(&mut app, thing).transform().detach(thing);
        run(&mut app, 0.1);
        assert!(near(drawn(&app, thing).translation, held.translation));
        assert_eq!(ctx(&mut app, thing).transform().attach_parent(thing), None);

        ctx(&mut app, thing).transform().attach_to(thing, robot, "Hand", default(), AttachRules::SNAP);
        stop(&mut app);
        assert!(app.world().get::<ChildOf>(thing).is_none());
        assert_eq!(*app.world().get::<Transform>(thing).unwrap(), Transform::from_xyz(-5.0, 0.5, 0.0));
    }

    #[test]
    fn rules_say_what_it_keeps() {
        let mut app = robot_app();
        let robot = robot(&mut app, Transform::from_xyz(0.0, 0.0, 2.0).with_scale(Vec3::splat(2.0)));
        rig(&mut app, robot);
        let start = Transform::from_xyz(3.0, 1.0, 0.0).with_rotation(Quat::from_rotation_x(0.4)).with_scale(Vec3::splat(0.5));
        let thing = spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [0.2; 3] }, start));
        run(&mut app, 0.1);
        let offset = Transform::from_xyz(0.0, 0.0, -0.1).with_scale(Vec3::splat(0.25));
        let hand = Vec3::new(1.0, 3.0, 2.0);
        let turn = AttachRules { rotation: AttachRule::Keep, ..AttachRules::SNAP_KEEP_SIZE };
        for (point, rules, at, rotation, size) in [
            ("Hand", AttachRules::SNAP, hand - Vec3::Z * 0.2, Quat::IDENTITY, 0.5),
            ("Hand", AttachRules::SNAP_KEEP_SIZE, hand - Vec3::Z * 0.2, Quat::IDENTITY, 0.5),
            ("", turn, Vec3::new(0.0, 0.0, 1.8), start.rotation, 0.5),
            ("Hand", AttachRules::KEEP_PLACE, start.translation, start.rotation, 0.5),
        ] {
            ctx(&mut app, thing).transform().teleport(thing, start, false);
            assert!(ctx(&mut app, thing).transform().attach_to(thing, robot, point, offset, rules));
            app.update();
            let held = drawn(&app, thing);
            assert!(near(held.translation, at), "{point} {rules:?}: {held:?}");
            assert!(held.rotation.angle_between(rotation) < 1e-3 && near(held.scale, Vec3::splat(size)), "{point} {rules:?}: {held:?}");
            ctx(&mut app, thing).transform().detach(thing);
        }
        for index in [0, 1] {
            assert_eq!(AttachRule::from_index(index).map(AttachRule::index), Some(index));
        }
        assert_eq!(AttachRule::from_index(2), None);
    }

    #[test]
    fn its_there_once_the_model_is_and_again_when_thats_made_anew() {
        for rules in [AttachRules::SNAP_KEEP_SIZE, AttachRules::KEEP_PLACE] {
            let mut app = robot_app();
            let robot = robot(&mut app, Transform::IDENTITY);
            let thing = spawn_object(app.world_mut(), &cube(0.2, Vec3::new(3.0, 1.0, 0.0)));
            assert!(ctx(&mut app, thing).transform().attach_points(robot).is_empty());
            assert!(ctx(&mut app, thing).transform().attach_to(thing, robot, "Hand", default(), rules), "still loading");
            run(&mut app, 0.1);
            let arm = rig(&mut app, robot);
            app.update();
            let at = if rules == AttachRules::KEEP_PLACE { Vec3::new(3.0, 1.0, 0.0) } else { Vec3::new(0.5, 1.5, 0.0) };
            assert!(near(drawn(&app, thing).translation, at), "{rules:?}: {}", drawn(&app, thing).translation);

            // Its file changed: new parts in place of the old ones, the thing still there.
            let turned = Quat::from_rotation_y(1.0);
            app.world_mut().get_mut::<Transform>(arm).unwrap().rotation = turned;
            app.update();
            let before = drawn(&app, thing).translation;
            let scene = app.world().get::<Children>(robot).unwrap().iter().find(|e| *e != thing).unwrap();
            app.world_mut().entity_mut(scene).despawn();
            run(&mut app, 0.1);
            assert!(near(drawn(&app, thing).translation, before), "waits where it was");
            rig(&mut app, robot);
            app.update();
            assert!(near(drawn(&app, thing).translation, at), "{rules:?}: {}", drawn(&app, thing).translation);
        }
    }

    /// The player turned this frame, which the view and its arm follow after the actors.
    #[test]
    fn its_turn_is_kept_though_the_view_turns_that_frame() {
        for arm_length in [0.0, 3.0] {
            let mut app = robot_app();
            app.world_mut().spawn(crate::testing::player_camera());
            spawn_object(app.world_mut(), &floor());
            let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
            let cup = spawn_object(app.world_mut(), &cube(0.2, Vec3::new(0.0, 1.0, -1.0)));
            run(&mut app, 0.2);
            ctx(&mut app, player).camera().set_arm_length(arm_length);
            run(&mut app, 0.1);
            let view = if arm_length > 0.0 { ctx(&mut app, player).camera().arm_object() } else { ctx(&mut app, player).camera().object() };
            app.world_mut().get_mut::<Pawn>(player).unwrap().yaw += 1.0;
            assert!(ctx(&mut app, player).transform().attach_to(cup, view.unwrap(), "", default(), AttachRules::KEEP_PLACE));
            app.update();
            let held = drawn(&app, cup);
            assert!(near(held.translation, Vec3::new(0.0, 1.0, -1.0)), "{arm_length}: {held:?}");
            assert!(held.rotation.angle_between(Quat::IDENTITY) < 1e-3, "{arm_length}: {held:?}");
        }
    }

    /// Without a player the camera stays where the game attached it.
    #[test]
    fn its_place_is_kept_on_a_view_thats_attached_itself() {
        let mut app = robot_app();
        let camera = app.world_mut().spawn(crate::testing::player_camera()).id();
        let car = spawn_object(app.world_mut(), &cube(1.0, Vec3::new(50.0, 1.0, 0.0)));
        let gun = spawn_object(app.world_mut(), &cube(0.2, Vec3::new(50.0, 2.0, -1.0)));
        run(&mut app, 0.1);
        assert_eq!(ctx(&mut app, car).camera().object(), Some(camera));
        assert!(ctx(&mut app, car).transform().attach_to(camera, car, "", Transform::from_xyz(0.0, 1.0, 0.0), AttachRules::SNAP));
        app.update();
        assert!(ctx(&mut app, car).transform().attach_to(gun, camera, "", default(), AttachRules::KEEP_PLACE));
        app.update();
        assert!(near(drawn(&app, gun).translation, Vec3::new(50.0, 2.0, -1.0)), "{:?}", drawn(&app, gun));
        // And it goes along.
        ctx(&mut app, car).transform().set_of(car, Transform::from_xyz(60.0, 1.0, 0.0));
        app.update();
        assert!(near(drawn(&app, gun).translation, Vec3::new(60.0, 2.0, -1.0)), "{:?}", drawn(&app, gun));
    }

    #[test]
    fn a_body_waits_for_the_model_below_it_though_something_is_on_that() {
        // A lamp attached to the table while that's loading, or the table to a cart.
        for table_is_attached in [false, true] {
            let mut app = robot_app();
            app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
            app.update();
            let table = robot(&mut app, Transform::from_xyz(0.0, 2.0, 0.0));
            // Its file is still being read.
            let scene = app.world().resource::<Assets<Scene>>().reserve_handle();
            app.world_mut().entity_mut(table).insert(SceneRoot(scene));
            let other = spawn_object(app.world_mut(), &cube(0.2, Vec3::new(3.0, 2.0, 0.0)));
            let book = crate_at(&mut app, Vec3::new(0.0, 4.0, 0.0));
            app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
            let (child, parent) = if table_is_attached { (table, other) } else { (other, table) };
            ctx(&mut app, child).transform().attach_to(child, parent, "", default(), AttachRules::KEEP_PLACE);
            run(&mut app, 1.0);
            assert_eq!(drawn(&app, book).translation.y, 4.0, "{table_is_attached}: waits for the table");
            let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::new(3.0, 0.5, 3.0));
            app.world_mut().spawn((Mesh3d(mesh), Transform::default(), Visibility::default(), ChildOf(table)));
            run(&mut app, 2.0);
            let at = drawn(&app, book).translation;
            assert!((at.y - 2.75).abs() < 0.05, "{table_is_attached}: on it: {at}");
        }
    }

    #[test]
    fn what_cant_be_attached_stays_as_it_was() {
        let mut app = robot_app();
        let robot = robot(&mut app, Transform::IDENTITY);
        rig(&mut app, robot);
        let thing = spawn_object(app.world_mut(), &cube(0.2, Vec3::X));
        let person = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        run(&mut app, 0.1);
        let mut ctx = ctx(&mut app, thing);
        for (child, parent, point, offset) in [
            (thing, robot, "Foot", Transform::IDENTITY),
            (thing, robot, "", Transform::from_translation(Vec3::NAN)),
            (thing, thing, "", Transform::IDENTITY),
            (thing, Entity::PLACEHOLDER, "", Transform::IDENTITY),
            (Entity::PLACEHOLDER, robot, "", Transform::IDENTITY),
            (person, robot, "Hand", Transform::IDENTITY),
        ] {
            assert!(!ctx.transform().attach_to(child, parent, point, offset, AttachRules::SNAP), "{point} {offset:?}");
        }
        assert_eq!(ctx.transform().attach_parent(thing), None);
        assert_eq!(ctx.transform().get_of(thing), Some(Transform::from_translation(Vec3::X)));
        assert!(ctx.transform().attached_to(robot).is_empty());
    }

    /// The bug this had: its body stayed, and its place in the world was taken for its
    /// place from what it's attached to.
    #[test]
    fn physics_lets_go_of_whats_attached_and_takes_it_back() {
        let mut app = robot_app();
        spawn_object(app.world_mut(), &floor());
        let tray = spawn_object(app.world_mut(), &cube(0.5, Vec3::new(6.0, 4.0, 0.0)));
        let thing = crate_at(&mut app, Vec3::new(0.0, 5.0, 0.0));
        // Asleep on top of it, later.
        let rests = crate_at(&mut app, Vec3::new(0.0, 6.0, 0.0));
        run(&mut app, 2.5);
        assert!((drawn(&app, rests).translation.y - 1.5).abs() < 0.05, "{:?}", drawn(&app, rests));
        assert!(ctx(&mut app, thing).transform().attach_to(thing, tray, "", Transform::from_xyz(0.0, -1.0, 0.0), AttachRules::SNAP_KEEP_SIZE));
        assert!(!ctx(&mut app, thing).physics().is_simulating(thing));
        for _ in 0..90 {
            app.update();
            assert!(near(drawn(&app, thing).translation, Vec3::new(6.0, 3.0, 0.0)), "{:?}", drawn(&app, thing));
        }
        let bodies = |app: &mut App| app.world_mut().query::<&PropBody>().iter(app.world()).count();
        assert_eq!(bodies(&mut app), 1);
        assert!((drawn(&app, rests).translation.y - 0.5).abs() < 0.05, "fell: {:?}", drawn(&app, rests));
        let hit = ctx(&mut app, tray).physics().cast_ray(Vec3::new(9.0, 3.0, 0.0), Vec3::new(6.0, 3.0, 0.0), &[]).unwrap();
        assert_eq!(hit.object, thing, "still solid");

        // Let go of: it falls from standing still, or as it's thrown.
        ctx(&mut app, thing).transform().detach(thing);
        assert!(ctx(&mut app, thing).physics().is_simulating(thing));
        assert!(ctx(&mut app, thing).physics().set_velocity(thing, Vec3::Z * 2.0));
        app.update();
        assert!(drawn(&app, thing).translation.distance(Vec3::new(6.0, 3.0, 0.0)) < 0.1, "{:?}", drawn(&app, thing));
        run(&mut app, 0.5);
        let at = drawn(&app, thing).translation;
        assert!((1.5..2.2).contains(&at.y) && (at.z - 1.0).abs() < 0.15 && (at.x - 6.0).abs() < 0.01, "{at}");
        let solid = app.world_mut().query::<&ColliderOwner>().iter(app.world()).filter(|o| o.0 == thing).count();
        assert_eq!(solid, 1, "its body only");

        // Attached as play stops: all of it back.
        ctx(&mut app, thing).transform().attach(thing, tray, Transform::IDENTITY);
        run(&mut app, 0.1);
        stop(&mut app);
        assert_eq!(*app.world().get::<Transform>(thing).unwrap(), Transform::from_xyz(0.0, 5.0, 0.0));
        assert!(app.world().get::<PhysicsProp>(thing).is_some() && bodies(&mut app) == 0);
        assert_eq!(app.world_mut().query::<&ColliderOwner>().iter(app.world()).count(), 0);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 2.5);
        assert!((drawn(&app, thing).translation.y - 0.5).abs() < 0.05, "played again: {:?}", drawn(&app, thing));
    }

    #[test]
    fn what_carries_isnt_pushed_by_what_it_carries() {
        // A crate with a solid thing half in it, attached before and after its body is made.
        for after in [0.0, 1.0] {
            let mut app = robot_app();
            spawn_object(app.world_mut(), &floor());
            let crate_ = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
            let handle = spawn_object(app.world_mut(), &cube(0.5, Vec3::new(5.0, 1.1, 0.0)));
            if after > 0.0 {
                run(&mut app, after);
            }
            ctx(&mut app, handle).transform().attach(handle, crate_, Transform::from_xyz(0.0, 0.6, 0.0));
            run(&mut app, 1.5);
            let at = drawn(&app, crate_).translation;
            assert!(at.with_y(0.0).length() < 0.02 && (at.y - 0.5).abs() < 0.02, "{after}: {at}");
            assert!(drawn(&app, handle).translation.distance(at + Vec3::Y * 0.6) < 0.15, "{after}: {:?}", drawn(&app, handle));
            // Its shape is its own only: it weighs what it did, and rays tell the two apart.
            let hit = ctx(&mut app, crate_).physics().cast_ray(Vec3::new(0.0, 4.0, 0.0), Vec3::ZERO, &[]).unwrap();
            assert_eq!(hit.object, handle, "{after}");
        }

        // A character with a shield in front of it walks, and sees past it.
        let mut app = robot_app();
        spawn_object(app.world_mut(), &floor());
        let walker = spawn_object(app.world_mut(), &LevelObjectData::new("Walker", Transform::IDENTITY, ObjectKind::Mannequin));
        app.world_mut().entity_mut(walker).insert(Character::default());
        let shield = spawn_object(app.world_mut(), &cube(1.0, Vec3::new(0.0, 1.2, -5.0)));
        let goal = spawn_object(app.world_mut(), &cube(0.5, Vec3::new(0.0, 1.0, -12.0)));
        run(&mut app, 0.3);
        assert!(!ctx(&mut app, walker).sight().has_line_to(goal), "the shield is in the way");
        ctx(&mut app, walker).transform().attach(shield, walker, Transform::from_xyz(0.0, 1.2, -0.7));
        run(&mut app, 0.1);
        assert!(ctx(&mut app, walker).sight().has_line_to(goal));
        for _ in 0..60 {
            app.world_mut().get_mut::<Pawn>(walker).unwrap().movement = Vec3::NEG_Z;
            app.update();
        }
        let at = drawn(&app, walker).translation;
        assert!(at.z < -2.0 && at.y.abs() < 0.05, "walked: {at}");
        assert!(drawn(&app, shield).translation.distance(at) < 1.5);
    }

    #[test]
    fn whats_attached_is_hidden_and_destroyed_by_itself() {
        let mut app = robot_app();
        let tray = spawn_object(app.world_mut(), &cube(1.0, Vec3::new(0.0, 1.0, 0.0)));
        let cup = spawn_object(app.world_mut(), &cube(0.2, Vec3::ZERO));
        let spoon = spawn_object(app.world_mut(), &cube(0.1, Vec3::ZERO));
        let hidden_before = spawn_object(app.world_mut(), &cube(0.1, Vec3::ZERO));
        run(&mut app, 0.1);
        let shown = |app: &mut App, all: [Entity; 3]| {
            app.update();
            all.map(|e| {
                let asked = ctx(app, e).rendering().is_visible(e);
                assert_eq!(app.world().get::<InheritedVisibility>(e).unwrap().get(), asked);
                asked
            })
        };
        ctx(&mut app, tray).transform().attach(cup, tray, Transform::from_xyz(0.0, 1.0, 0.0));
        ctx(&mut app, tray).transform().attach(spoon, cup, Transform::from_xyz(0.0, 1.0, 0.0));
        let all = [tray, cup, spoon];
        assert_eq!(shown(&mut app, all), [true; 3]);
        assert!(ctx(&mut app, tray).rendering().set_visible(tray, false, false));
        assert_eq!(shown(&mut app, all), [false, true, true], "what's attached stays");
        ctx(&mut app, tray).rendering().set_visible(tray, false, true);
        assert_eq!(shown(&mut app, all), [false; 3]);
        assert!(app.world().get::<HiddenInGame>(spoon).is_some(), "as Properties shows it");
        ctx(&mut app, tray).rendering().set_visible(cup, true, true);
        assert_eq!(shown(&mut app, all), [false, true, true]);
        assert!(!ctx(&mut app, tray).rendering().set_visible(Entity::PLACEHOLDER, true, true));
        assert!(!ctx(&mut app, tray).rendering().is_visible(Entity::PLACEHOLDER));

        // Hidden, then attached and let go of: still hidden.
        ctx(&mut app, tray).rendering().set_visible(hidden_before, false, true);
        ctx(&mut app, tray).transform().attach(hidden_before, cup, default());
        assert!(!ctx(&mut app, tray).rendering().is_visible(hidden_before));
        ctx(&mut app, tray).transform().detach(hidden_before);
        assert!(!ctx(&mut app, tray).rendering().is_visible(hidden_before));

        // The tray goes: the cup stays where it is, with the spoon on it.
        ctx(&mut app, tray).world().despawn(tray);
        run(&mut app, 0.1);
        assert!(near(drawn(&app, cup).translation, Vec3::new(0.0, 2.0, 0.0)) && near(drawn(&app, spoon).translation, Vec3::new(0.0, 3.0, 0.0)));
        assert_eq!(ctx(&mut app, cup).transform().attach_parent(cup), None);
        assert_eq!(ctx(&mut app, cup).transform().attach_parent(spoon), Some(cup));
        ctx(&mut app, cup).world().despawn(spoon);
        assert!(ctx(&mut app, cup).transform().attached_to(cup).is_empty());
        assert!(!ctx(&mut app, cup).rendering().set_visible(tray, true, true), "it's gone");
        assert!(!ctx(&mut app, cup).rendering().is_visible(tray));
        stop(&mut app);
        for e in [tray, cup, spoon, hidden_before] {
            assert!(app.world().get::<ChildOf>(e).is_none() && app.world().get::<HiddenInGame>(e).is_none());
        }
        assert_eq!(app.world().get::<Visibility>(cup), Some(&Visibility::Inherited));
    }

    #[test]
    fn attached_things_follow_and_are_let_go_of() {
        let mut app = test_app(60.0);
        let view = app.world_mut().spawn((Transform::from_xyz(0.0, 1.5, 0.0), PlayerCamera)).id();
        let start = Transform::from_xyz(3.0, 0.5, 0.0);
        let thing = spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [0.2; 3] }, start));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert_eq!(ctx.camera().object(), Some(view));

        ctx.transform().attach(thing, view, Transform::from_xyz(0.0, -0.2, -0.5));
        ctx.transform().attach(view, thing, Transform::IDENTITY);
        assert!(ctx.get::<ChildOf>(view).is_none(), "not attached to what's attached to it");
        ctx.get_mut::<Transform>(view).unwrap().rotate_y(std::f32::consts::FRAC_PI_2);
        let place = world_transform(ctx.ecs, thing);
        assert!(place.translation.abs_diff_eq(Vec3::new(-0.5, 1.3, 0.0), 0.01), "{place:?}");
        run(&mut app, 0.1);
        let global = app.world().get::<GlobalTransform>(thing).unwrap().translation();
        assert!(global.abs_diff_eq(Vec3::new(-0.5, 1.3, 0.0), 0.01), "drawn there: {global}");

        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        ctx.transform().detach(thing);
        assert!(ctx.get::<ChildOf>(thing).is_none());
        assert!(ctx.get::<Transform>(thing).unwrap().translation.abs_diff_eq(Vec3::new(-0.5, 1.3, 0.0), 0.01));

        ctx.transform().attach(thing, view, Transform::IDENTITY);
        stop(&mut app);
        assert!(app.world().get::<ChildOf>(thing).is_none(), "let go of on Stop");
        assert_eq!(app.world().get::<Transform>(thing), Some(&start), "and back where it was");
    }

    #[test]
    fn attached_things_can_catch_up_with_a_lag() {
        let mut app = test_app(60.0);
        let view = app.world_mut().spawn((Transform::from_xyz(0.0, 1.5, 0.0), PlayerCamera)).id();
        let thing = spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [0.2; 3] }, Transform::IDENTITY));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        let hand = Transform::from_xyz(0.2, -0.25, 0.0);
        ctx.transform().attach(thing, view, hand);
        ctx.transform().set_attach_lag(thing, 0.0, 14.0);
        run(&mut app, 0.1);
        let placed = |app: &App| app.world().get::<GlobalTransform>(thing).unwrap().compute_transform();
        let yaw = |app: &App| placed(app).rotation.to_euler(EulerRot::YXZ).0;
        assert!(placed(&app).translation.abs_diff_eq(Vec3::new(0.2, 1.25, 0.0), 1e-4), "{:?}", placed(&app));

        // The view turns: it stays where the hand is at once, but turns after it.
        app.world_mut().get_mut::<Transform>(view).unwrap().rotation = Quat::from_rotation_y(1.0);
        run(&mut app, 0.05);
        let in_hand = Vec3::new(0.0, 1.5, 0.0) + Quat::from_rotation_y(1.0) * hand.translation;
        assert!(placed(&app).translation.abs_diff_eq(in_hand, 1e-4), "{:?}", placed(&app));
        let early = yaw(&app);
        assert!(early > 0.1 && early < 0.95, "lags behind: {early}");
        run(&mut app, 1.0);
        assert!((yaw(&app) - 1.0).abs() < 0.01, "caught up: {}", yaw(&app));

        // Moving with a lag too; without one it's in its place again at once.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        ctx.transform().set_attach_lag(thing, 10.0, 0.0);
        ctx.get_mut::<Transform>(view).unwrap().translation.x = 2.0;
        run(&mut app, 0.05);
        let x = placed(&app).translation.x;
        assert!(x > in_hand.x + 0.2 && x < in_hand.x + 1.9, "on its way: {x}");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        ctx.transform().set_attach_lag(thing, 0.0, 0.0);
        assert_eq!(ctx.get::<Transform>(thing), Some(&hand));
        run(&mut app, 0.05);
        assert!(placed(&app).translation.abs_diff_eq(in_hand + Vec3::X * 2.0, 1e-4));

        // Let go of and attached again, it starts from where it is then.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        ctx.transform().set_attach_lag(thing, 5.0, 5.0);
        run(&mut app, 0.05);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        ctx.transform().detach(thing);
        assert!(ctx.get::<AttachLag>(thing).unwrap().last.is_none());
        stop(&mut app);
        assert!(app.world().get::<AttachLag>(thing).is_none(), "gone on Stop");
    }

    #[test]
    fn the_view_arm_is_at_the_eyes_while_the_view_is_pulled_in() {
        use crate::{
            character::{Character, Pawn},
            level::ObjectKind,
            player::PlayerController,
            testing::{floor, player_camera},
        };
        let mut app = test_app(60.0);
        let view = app.world_mut().spawn(player_camera()).id();
        spawn_object(app.world_mut(), &floor());
        // A wall a metre behind the player.
        spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [4.0, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, 1.0)));
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        run(&mut app, 0.2);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
        let arm = ctx.camera().arm_object().expect("there's a player");
        assert_eq!(ctx.camera().arm_object(), Some(arm), "the same one");
        ctx.camera().set_arm_length(4.5);
        ctx.get_mut::<Pawn>(player).unwrap().yaw = 0.3;
        run(&mut app, 0.1);
        // Every frame, not only those where the wall is in view.
        let mut backs = Vec::new();
        for _ in 0..4 {
            app.update();
            let view = app.world().get::<GlobalTransform>(view).unwrap().translation();
            backs.push(view.distance(Vec3::Y * app.world().get::<Character>(player).unwrap().eye_height));
        }
        assert!(backs.iter().all(|b| *b > 0.2 && *b < 1.0), "pulled in each frame: {backs:?}");

        let eyes = Vec3::Y * app.world().get::<Character>(player).unwrap().eye_height;
        let placed = |e: Entity| app.world().get::<GlobalTransform>(e).unwrap().compute_transform();
        let at = placed(arm);
        assert!(at.translation.abs_diff_eq(eyes, 1e-4), "at the eyes: {at:?}");
        assert!(at.rotation.angle_between(Quat::from_rotation_y(0.3)) < 1e-4, "turned where they look: {:?}", at.rotation.to_euler(EulerRot::YXZ));
        let back = placed(view).translation.distance(eyes);
        assert!(back > 0.2 && back < 1.0, "the view pulled in by the wall: {back}");
        assert!(app.world().get::<PlayerController>(player).is_some());

        // A hidden mesh behind the player doesn't pull the view in.
        let hidden = spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [4.0, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, -1.0)));
        app.world_mut().entity_mut(hidden).insert(Visibility::Hidden);
        app.world_mut().get_mut::<Pawn>(player).unwrap().yaw = std::f32::consts::PI;
        run(&mut app, 0.1);
        for _ in 0..4 {
            app.update();
            let view = app.world().get::<GlobalTransform>(view).unwrap().translation();
            let back = view.distance(Vec3::Y * app.world().get::<Character>(player).unwrap().eye_height);
            assert!((back - 4.5).abs() < 0.01, "not held in by what's hidden: {back}");
        }
        // Shown again, it does.
        app.world_mut().entity_mut(hidden).insert(Visibility::Inherited);
        run(&mut app, 0.1);
        let back = app.world().get::<GlobalTransform>(view).unwrap().translation().distance(eyes);
        assert!(back > 0.2 && back < 1.0, "held in once shown: {back}");

        app.world_mut().despawn(player);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: view };
        assert_eq!(ctx.camera().arm_object(), Some(arm), "made once, then kept");
        app.world_mut().despawn(arm);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: view };
        assert_eq!(ctx.camera().arm_object(), None, "none made without a player");
    }

    #[test]
    fn bounds_and_what_overlaps_a_box() {
        let mut app = test_app(60.0);
        let table = spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [2.0, 1.0, 1.0] }, Transform::from_xyz(0.0, 0.5, 0.0)));
        let mut cup = solid(Shape::Cuboid { size: [0.2; 3] }, Transform::from_xyz(0.5, 1.1, 0.0));
        cup.name = "Cup".into();
        let cup = spawn_object(app.world_mut(), &cup);
        let me = spawn_object(app.world_mut(), &LevelObjectData { name: "Me".into(), ..solid(Shape::Cuboid { size: [0.2; 3] }, Transform::from_xyz(-0.5, 1.1, 0.0)) });
        run(&mut app, 0.2);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };

        let bounds = ctx.transform().bounds_of(table).unwrap();
        assert!(bounds.center.abs_diff_eq(Vec3::new(0.0, 0.5, 0.0), 0.001), "{bounds:?}");
        assert!(bounds.half_size.abs_diff_eq(Vec3::new(1.0, 0.5, 0.5), 0.001), "{bounds:?}");

        // On the table, around the cup and this actor: the cup, then the table under it.
        let over = ctx.physics().overlap_box(Vec3::new(0.3, 1.0, 0.0), Vec3::new(0.4, 0.2, 0.2), Quat::IDENTITY, &[]);
        assert_eq!(over, [cup, table]);
        assert_eq!(ctx.physics().overlap_box(Vec3::new(0.3, 1.0, 0.0), Vec3::splat(0.2), Quat::IDENTITY, &[table, cup]), []);
        assert_eq!(ctx.physics().overlap_box(Vec3::new(0.0, 3.0, 0.0), Vec3::splat(0.5), Quat::IDENTITY, &[]), [], "nothing up there");
        ctx.physics().set_collision_enabled(cup, false);
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
        assert_eq!(ctx.physics().overlap_box(Vec3::new(0.5, 1.25, 0.0), Vec3::splat(0.15), Quat::IDENTITY, &[]), [], "not solid");
    }

    // --- Attached in the level ---

    fn editing(app: &mut App) {
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
        app.update();
    }

    fn named(name: &str, data: LevelObjectData) -> LevelObjectData {
        LevelObjectData { name: name.into(), ..data }
    }

    fn on(to: &str, point: &str, data: LevelObjectData) -> LevelObjectData {
        LevelObjectData { attach: Some(LevelAttach { to: to.into(), point: point.into() }), ..data }
    }

    fn data_of(app: &App, of: Entity) -> LevelObjectData {
        crate::level::object_data(app.world().entity(of)).unwrap()
    }

    /// Attached in the level, it moves with what it's on in the editor, its place kept
    /// from that one, also when that one is spawned after it; not attached, nothing new
    /// is written.
    #[test]
    fn objects_attached_in_the_level_move_with_what_theyre_on() {
        let mut app = test_app(60.0);
        editing(&mut app);
        let lamp = spawn_object(app.world_mut(), &on("Table", "", named("Lamp", cube(0.2, Vec3::Y))));
        app.update();
        assert!(app.world().get::<ChildOf>(lamp).is_none(), "no table yet: it waits");
        assert!(near(drawn(&app, lamp).translation, Vec3::Y));
        let table = spawn_object(app.world_mut(), &named("Table", cube(1.0, Vec3::new(2.0, 0.0, 0.0))));
        app.update();
        assert_eq!(app.world().get::<ChildOf>(lamp).map(ChildOf::parent), Some(table));
        assert!(near(drawn(&app, lamp).translation, Vec3::new(2.0, 1.0, 0.0)), "{:?}", drawn(&app, lamp));

        app.world_mut().get_mut::<Transform>(table).unwrap().translation.z = 3.0;
        app.update();
        assert!(near(drawn(&app, lamp).translation, Vec3::new(2.0, 1.0, 3.0)));
        let saved = data_of(&app, lamp);
        assert_eq!((saved.transform.translation, saved.attach.clone()), ([0.0, 1.0, 0.0], Some(LevelAttach::to("Table"))));
        let level = crate::level::collect_level(app.world_mut(), "Test");
        assert_eq!(level.objects.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["Lamp", "Table"], "both saved");
        let text = ron::to_string(&data_of(&app, table)).unwrap();
        assert!(!text.contains("attach"), "{text}");
        let older: LevelObjectData = ron::from_str(&text).unwrap();
        assert_eq!(older.attach, None);

        // Set loose by its data, it's where its data says, in the level.
        crate::level::apply_object(app.world_mut(), lamp, &LevelObjectData { attach: None, ..saved.clone() });
        app.update();
        assert!(app.world().get::<ChildOf>(lamp).is_none());
        assert!(near(drawn(&app, lamp).translation, Vec3::Y));
        crate::level::apply_object(app.world_mut(), lamp, &saved);
        app.update();
        assert!(near(drawn(&app, lamp).translation, Vec3::new(2.0, 1.0, 3.0)));

        // A level spawned with the lamp first.
        let level = crate::level::collect_level(app.world_mut(), "Test");
        app.init_resource::<crate::bake::BakeCountdown>().init_resource::<crate::level::CurrentLevel>();
        crate::level::replace_level(app.world_mut(), &level);
        let mut names = app.world_mut().query::<(Entity, &Name)>();
        let lamp = names.iter(app.world()).find(|(_, name)| name.as_str() == "Lamp").unwrap().0;
        assert!(app.world().get::<ChildOf>(lamp).is_some(), "attached as the level is spawned");
    }

    /// A to B and B to A: the second is refused (it stays where it is); a character
    /// isn't attached; one renamed to the name something's attached to is then.
    #[test]
    fn loops_and_characters_are_refused() {
        let mut app = test_app(60.0);
        editing(&mut app);
        let a = spawn_object(app.world_mut(), &on("B", "", named("A", cube(0.5, Vec3::X))));
        let b = spawn_object(app.world_mut(), &on("A", "", named("B", cube(0.5, Vec3::Z))));
        run(&mut app, 0.1);
        let parents = [a, b].map(|e| app.world().get::<ChildOf>(e).map(ChildOf::parent));
        assert!(matches!(parents, [Some(_), None] | [None, Some(_)]), "{parents:?}");
        assert_eq!(place_kept_attached(app.world(), b, Some(&LevelAttach::to("A"))).is_none(), parents[0] == Some(b));

        let player = spawn_object(app.world_mut(), &on("A", "", LevelObjectData::new("Player", Transform::default(), ObjectKind::Player)));
        run(&mut app, 0.1);
        assert!(app.world().get::<ChildOf>(player).is_none(), "its movement moves it");

        let shelf = spawn_object(app.world_mut(), &on("Shelf", "", named("Book", cube(0.1, Vec3::Y))));
        app.update();
        assert!(app.world().get::<ChildOf>(shelf).is_none());
        let wall = spawn_object(app.world_mut(), &named("Wall", cube(1.0, Vec3::new(0.0, 0.0, -4.0))));
        app.update();
        app.world_mut().entity_mut(wall).insert(Name::new("Shelf"));
        app.update();
        assert_eq!(app.world().get::<ChildOf>(shelf).map(ChildOf::parent), Some(wall));
    }

    /// At a point of a model: it follows the bone, also once the model is there, and the
    /// level keeps its place from the point.
    #[test]
    fn attached_at_a_point_in_the_level_follows_it() {
        let mut app = robot_app();
        editing(&mut app);
        let robot = robot(&mut app, Transform::from_xyz(2.0, 0.0, 0.0));
        let offset = Transform::from_xyz(0.0, 0.1, 0.0);
        let thing = spawn_object(app.world_mut(), &on("Robot", "Grip", named("Torch", solid(Shape::Cuboid { size: [0.1; 3] }, offset))));
        app.update();
        assert_eq!(data_of(&app, thing).transform, (&offset).into(), "kept while the model loads");
        let arm = rig(&mut app, robot);
        app.update();
        assert_eq!(attach_points_of(app.world(), robot), ["Armature", "Arm", "Hand", "Grip"]);
        let grip = find_point(app.world(), robot, "Grip").unwrap().part;
        assert!(near(drawn(&app, thing).translation, drawn(&app, grip).translation + Vec3::Y * 0.1), "{:?}", drawn(&app, thing));
        app.world_mut().entity_mut(arm).insert(Swinging);
        for _ in 0..5 {
            app.update();
            let (grip, held) = (drawn(&app, grip), drawn(&app, thing));
            assert!(near(held.translation, grip.translation + grip.rotation * Vec3::Y * 0.1), "{held:?} {grip:?}");
        }
        app.world_mut().entity_mut(arm).remove::<Swinging>();
        app.update();
        let saved = data_of(&app, thing);
        assert!(near(Vec3::from(saved.transform.translation), Vec3::Y * 0.1), "from the point: {saved:?}");
        // Where it is now, seen from the robot itself.
        let kept = place_kept_attached(app.world(), thing, Some(&LevelAttach::to("Robot"))).unwrap();
        let robot_at = drawn(&app, robot);
        assert!(near(robot_at.mul_transform(kept).translation, drawn(&app, thing).translation));
    }

    /// While playing, game code sees what's attached in the level; let go of (also as it
    /// simulates physics), it stays so until Stop, which attaches it again.
    #[test]
    fn game_code_lets_go_of_whats_attached_in_the_level_until_stop() {
        let mut app = test_app(60.0);
        editing(&mut app);
        let table = spawn_object(app.world_mut(), &named("Table", cube(1.0, Vec3::new(2.0, 0.5, 0.0))));
        let lamp = spawn_object(app.world_mut(), &on("Table", "", named("Lamp", cube(0.2, Vec3::Y))));
        let crate_ = LevelObjectData { physics: Some(PhysicsProp::default()), ..on("Table", "", named("Crate", cube(0.3, Vec3::new(0.0, 2.0, 0.0)))) };
        let crate_ = spawn_object(app.world_mut(), &crate_);
        spawn_object(app.world_mut(), &floor());
        app.update();
        assert_eq!(app.world().get::<ChildOf>(crate_).map(ChildOf::parent), Some(table));
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.2);
        assert_eq!(ctx(&mut app, lamp).transform().attach_parent(lamp), Some(table));
        assert_eq!(ctx(&mut app, lamp).transform().attached_to(table), [lamp]);
        assert_eq!(ctx(&mut app, lamp).transform().attach_parent(crate_), None, "physics let go of it");

        ctx(&mut app, lamp).transform().detach(lamp);
        app.world_mut().get_mut::<Transform>(table).unwrap().translation.x = 5.0;
        run(&mut app, 0.1);
        assert!(near(drawn(&app, lamp).translation, Vec3::new(2.0, 1.5, 0.0)), "stays let go of");
        stop(&mut app);
        app.update();
        assert_eq!(app.world().get::<ChildOf>(lamp).map(ChildOf::parent), Some(table), "attached again");
        assert_eq!(app.world().get::<ChildOf>(crate_).map(ChildOf::parent), Some(table));
        assert!(near(drawn(&app, lamp).translation, Vec3::new(2.0, 1.5, 0.0)));
        assert_eq!(data_of(&app, crate_).transform.translation, [0.0, 2.0, 0.0]);
    }

    /// Removing what something's attached to doesn't remove that: let go of where it is,
    /// or waiting for one of its name (built anew).
    #[test]
    fn removing_what_its_attached_to_lets_go_of_it_or_waits() {
        let mut app = test_app(60.0);
        editing(&mut app);
        let table = spawn_object(app.world_mut(), &named("Table", cube(1.0, Vec3::new(2.0, 0.5, 0.0))));
        let lamp = spawn_object(app.world_mut(), &on("Table", "", named("Lamp", cube(0.2, Vec3::Y))));
        app.update();
        crate::level::despawn_object(app.world_mut(), table, false);
        app.update();
        assert_eq!(data_of(&app, lamp).attach, Some(LevelAttach::to("Table")), "waits");
        let again = spawn_object(app.world_mut(), &named("Table", cube(1.0, Vec3::new(-2.0, 0.5, 0.0))));
        app.update();
        assert_eq!(app.world().get::<ChildOf>(lamp).map(ChildOf::parent), Some(again));
        assert!(near(drawn(&app, lamp).translation, Vec3::new(-2.0, 1.5, 0.0)));
        crate::level::despawn_object(app.world_mut(), again, true);
        app.update();
        let loose = data_of(&app, lamp);
        assert_eq!((loose.attach, loose.transform.translation), (None, [-2.0, 1.5, 0.0]), "let go of where it was");
    }

    /// Attached at a point, its place is saved as it was put, exactly, however often the
    /// level is saved and loaded again (the way back through the point's pose isn't).
    #[test]
    fn a_place_at_a_point_is_saved_exactly_over_many_saves() {
        let mut app = robot_app();
        editing(&mut app);
        let robot = robot(&mut app, Transform::from_xyz(2.0, 0.0, 0.0).with_rotation(Quat::from_rotation_y(0.7)));
        let arm = rig(&mut app, robot);
        app.world_mut().get_mut::<Transform>(arm).unwrap().rotation = Quat::from_euler(EulerRot::XYZ, 0.3, 1.1, -0.4);
        let offset = Transform::from_xyz(0.013, 0.1, -0.07).with_rotation(Quat::from_euler(EulerRot::XYZ, 0.2, -0.9, 0.05));
        spawn_object(app.world_mut(), &on("Robot", "Grip", named("Torch", solid(Shape::Cuboid { size: [0.1; 3] }, offset))));
        app.update();
        let first = crate::level::collect_level(app.world_mut(), "Test");
        app.init_resource::<crate::bake::BakeCountdown>().init_resource::<crate::level::CurrentLevel>();
        let torch = |level: &crate::level::Level| level.objects.iter().find(|o| o.name == "Torch").unwrap().transform.clone();
        assert!(Vec3::from(torch(&first).translation).abs_diff_eq(offset.translation, 1e-6));
        let mut level = first.clone();
        for _ in 0..6 {
            let text = ron::to_string(&level).unwrap();
            crate::level::replace_level(app.world_mut(), &ron::from_str(&text).unwrap());
            let mut names = app.world_mut().query::<(Entity, &Name)>();
            let robot = names.iter(app.world()).find(|(_, name)| name.as_str() == "Robot").unwrap().0;
            let arm = rig(&mut app, robot);
            app.world_mut().get_mut::<Transform>(arm).unwrap().rotation = Quat::from_euler(EulerRot::XYZ, 0.3, 1.1, -0.4);
            app.update();
            app.update();
            level = crate::level::collect_level(app.world_mut(), "Test");
            assert_eq!(torch(&level), torch(&first), "the same, to the last bit");
        }
    }

    /// A component on another of its object's, also at a point of that one's model, moves
    /// with it; game code puts one on another and back, refused across objects and in a
    /// loop, and Stop puts them back as the level has them.
    #[test]
    fn components_go_on_components_in_the_level_and_from_game_code() {
        use crate::level::{components::component_entities, ObjectComponentData};
        let mut app = robot_app();
        editing(&mut app);
        let mut cart = named("Cart", cube(1.0, Vec3::new(1.0, 0.0, 0.0)));
        let mut arm = ObjectComponentData::new("Model", "Arm").unwrap();
        arm.kind = ObjectKind::Model { path: "Robot.glb".into(), animated: false, autoplay: None };
        arm.transform = (&Transform::from_xyz(0.0, 1.0, 0.0)).into();
        let mut lamp = ObjectComponentData::new("Point Light", "Lamp").unwrap();
        lamp.transform = (&Transform::from_xyz(0.0, 0.1, 0.0)).into();
        lamp.attach = Some(LevelAttach { to: "Arm".into(), point: "Grip".into() });
        let mut buzz = ObjectComponentData::new("Sound", "Buzz").unwrap();
        buzz.attach = Some(LevelAttach::to("Lamp"));
        // Listed before what it's on, and one on what isn't there.
        let mut lost = ObjectComponentData::new("Sound", "Lost").unwrap();
        lost.attach = Some(LevelAttach::to("Nothing"));
        cart.components = vec![buzz, arm, lamp, lost];
        let placed = cart.clone();
        let cart = spawn_object(app.world_mut(), &cart);
        let other = spawn_object(app.world_mut(), &named("Other", cube(1.0, Vec3::new(5.0, 0.0, 0.0))));
        app.update();
        let [buzz, arm, lamp, lost] = component_entities(app.world(), cart)[..] else { panic!("four") };
        let parent = |app: &App, e: Entity| app.world().get::<ChildOf>(e).map(ChildOf::parent);
        assert_eq!([buzz, arm, lamp, lost].map(|e| parent(&app, e)), [Some(lamp), Some(cart), Some(arm), Some(cart)]);
        assert_eq!(crate::level::components::owner_of(app.world(), buzz), Some(cart));
        assert_eq!(data_of(&app, cart), placed, "saved as placed while the arm's model loads");

        // The arm's model comes: the lamp is at its grip.
        let rigged = rig(&mut app, arm);
        app.update();
        assert_eq!(attach_points_of(app.world(), arm), ["Armature", "Arm", "Hand", "Grip"]);
        assert!(attach_points_of(app.world(), cart).is_empty(), "the cart's own model has none: its components' aren't its");
        let grip = find_point(app.world(), arm, "Grip").unwrap().part;
        assert!(near(drawn(&app, lamp).translation, drawn(&app, grip).translation + Vec3::Y * 0.1), "{:?}", drawn(&app, lamp));
        app.world_mut().entity_mut(rigged).insert(Swinging);
        for _ in 0..3 {
            app.update();
            let (grip, at) = (drawn(&app, grip), drawn(&app, buzz));
            assert!(near(at.translation, grip.translation + grip.rotation * Vec3::Y * 0.1), "{at:?} {grip:?}");
        }
        app.world_mut().entity_mut(rigged).remove::<Swinging>();
        assert_eq!(data_of(&app, cart), placed, "still");

        // Game code.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.1);
        let snap = AttachRules::SNAP;
        let up = Transform::from_xyz(0.0, 0.5, 0.0);
        assert_eq!(ctx(&mut app, cart).components().attach_parent(lamp), Some(arm));
        assert_eq!(ctx(&mut app, cart).components().attach_parent(cart), None, "an object is no component");
        assert!(ctx(&mut app, cart).components().attach_to(lost, arm, "Hand", up, snap));
        assert_eq!(parent(&app, lost), Some(arm));
        assert!(!ctx(&mut app, cart).components().attach_to(arm, buzz, "", up, snap), "a loop");
        assert!(!ctx(&mut app, cart).components().attach_to(buzz, other, "", up, snap), "another object's");
        assert!(!ctx(&mut app, cart).components().attach_to(buzz, arm, "Elbow", up, snap), "no such point");
        assert!(ctx(&mut app, cart).components().attach_to(buzz, cart, "", up, snap), "on the object itself");
        assert_eq!(parent(&app, buzz), Some(cart));
        app.update();
        assert!(near(drawn(&app, buzz).translation, drawn(&app, cart).translation + Vec3::Y * 0.5));
        let was = drawn(&app, lamp).translation;
        ctx(&mut app, cart).components().detach(lamp);
        assert_eq!(ctx(&mut app, cart).components().attach_parent(lamp), Some(cart));
        app.world_mut().entity_mut(rigged).insert(Swinging);
        run(&mut app, 0.1);
        assert!(near(drawn(&app, lamp).translation, was), "where it was, on the cart");
        assert!(ctx(&mut app, cart).transform().attached_to(cart).is_empty(), "components aren't objects attached");
        stop(&mut app);
        app.world_mut().entity_mut(rigged).remove::<Swinging>();
        app.update();
        assert_eq!([buzz, arm, lamp, lost].map(|e| parent(&app, e)), [Some(lamp), Some(cart), Some(arm), Some(cart)], "as the level has them");
        assert_eq!(data_of(&app, cart), placed);
        assert!(near(drawn(&app, lamp).translation, drawn(&app, grip).translation + drawn(&app, grip).rotation * Vec3::Y * 0.1));
    }

    /// A component removed by game code: the ones on it go on what it was on, at its
    /// point, where they are, and stay; Stop puts all back as the level has them.
    #[test]
    fn whats_on_a_component_removed_by_game_code_goes_on_what_it_was_on() {
        use crate::level::{components::component_entities, ObjectComponentData};
        use bevy::ecs::entity_disabling::Disabled;
        let mut app = robot_app();
        editing(&mut app);
        let mut cart = named("Cart", cube(1.0, Vec3::new(1.0, 0.0, 0.0)));
        let mut arm = ObjectComponentData::new("Model", "Arm").unwrap();
        arm.kind = ObjectKind::Model { path: "Robot.glb".into(), animated: false, autoplay: None };
        arm.transform = (&Transform::from_xyz(0.0, 1.0, 0.0)).into();
        let mut lamp = ObjectComponentData::new("Point Light", "Lamp").unwrap();
        lamp.transform = (&Transform::from_xyz(0.0, 0.1, 0.0).with_rotation(Quat::from_rotation_x(0.4))).into();
        lamp.attach = Some(LevelAttach { to: "Arm".into(), point: "Grip".into() });
        let mut buzz = ObjectComponentData::new("Sound", "Buzz").unwrap();
        buzz.transform = (&Transform::from_xyz(0.3, 0.0, 0.0)).into();
        buzz.attach = Some(LevelAttach::to("Lamp"));
        let mut hum = ObjectComponentData::new("Sound", "Hum").unwrap();
        hum.attach = Some(LevelAttach::to("Buzz"));
        cart.components = vec![arm, lamp, buzz, hum];
        let placed = cart.clone();
        let cart = spawn_object(app.world_mut(), &cart);
        app.update();
        let [arm, lamp, buzz, hum] = component_entities(app.world(), cart)[..] else { panic!("four") };
        let rigged = rig(&mut app, arm);
        app.update();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.1);
        let parent = |app: &App, e: Entity| app.world().get::<ChildOf>(e).map(ChildOf::parent);
        let was = drawn(&app, buzz);

        assert!(ctx(&mut app, cart).components().remove(lamp));
        assert_eq!(parent(&app, buzz), Some(arm), "on what the lamp was on");
        assert_eq!(ctx(&mut app, cart).components().attach_parent(buzz), Some(arm));
        assert_eq!(parent(&app, hum), Some(buzz), "what's on it stays on it");
        app.update();
        let now = drawn(&app, buzz);
        assert!(near(now.translation, was.translation) && now.rotation.abs_diff_eq(was.rotation, 1e-4), "where it was: {now:?} {was:?}");
        assert!(app.world().get::<Disabled>(lamp).is_some());
        assert!([buzz, hum].iter().all(|e| app.world().get::<Disabled>(*e).is_none()), "they stay");
        assert_eq!(ctx(&mut app, cart).components().list(cart), [arm, buzz, hum]);
        // At the lamp's point of the arm: they swing with its grip.
        let grip = find_point(app.world(), arm, "Grip").unwrap().part;
        let from_grip = from(drawn(&app, grip), drawn(&app, buzz));
        app.world_mut().entity_mut(rigged).insert(Swinging);
        for _ in 0..3 {
            app.update();
            let (grip, at) = (drawn(&app, grip), drawn(&app, buzz));
            assert!(near(at.translation, grip.mul_transform(from_grip).translation), "{at:?} {grip:?}");
        }
        stop(&mut app);
        app.world_mut().entity_mut(rigged).remove::<Swinging>();
        app.update();
        assert_eq!([arm, lamp, buzz, hum].map(|e| parent(&app, e)), [Some(cart), Some(arm), Some(lamp), Some(buzz)], "as the level has them");
        assert_eq!(data_of(&app, cart), placed);
    }

    /// Static, or a Baked light, attached to something Movable: said; on something Static,
    /// or a Dynamic light, not.
    #[test]
    fn whats_baked_on_something_movable_is_warned_of() {
        use crate::render::LightMobility;
        let mut app = test_app(60.0);
        editing(&mut app);
        let cart = spawn_object(app.world_mut(), &named("Cart", cube(1.0, Vec3::ZERO)));
        let shelf = spawn_object(app.world_mut(), &named("Shelf", cube(1.0, Vec3::X)).with_static());
        let book = spawn_object(app.world_mut(), &named("Book", cube(0.1, Vec3::Y)).with_static());
        let light = |mode| {
            let mut kind = crate::level::ObjectComponentData::new("Point Light", "Bulb").unwrap().kind;
            if let ObjectKind::PointLight { mode: set, .. } = &mut kind {
                *set = mode;
            }
            LevelObjectData::new("Bulb", Transform::IDENTITY, kind)
        };
        let baked = spawn_object(app.world_mut(), &light(LightMobility::Baked));
        let dynamic = spawn_object(app.world_mut(), &light(LightMobility::Dynamic));
        let world = app.world();
        assert!(mobility_warning(world, book, cart).is_some_and(|why| why.contains("is Static")));
        assert!(mobility_warning(world, baked, cart).is_some_and(|why| why.contains("Baked light")));
        assert_eq!([mobility_warning(world, book, shelf), mobility_warning(world, baked, shelf), mobility_warning(world, dynamic, cart)], [None, None, None]);
    }
}
