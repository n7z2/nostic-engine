//! The navigation mesh while editing, as Unreal's editor keeps a level's
//! navigation mesh up to date as it's changed (its Update Navigation
//! Automatically setting, the navigation system's dirty areas): a moment after
//! the level last changed in a way that may change the mesh (something solid
//! moved, placed or removed, an object's or component's settings (whether it
//! affects navigation among them), its collision filter, its class, a class
//! itself (game code built again), a model's import settings or a Navigation
//! Bounds changed, another level opened, the project's walker changed), it's
//! built again in the background, the one before shown meanwhile
//! ([`Navigation::shown`]). Only if the editor asks for it
//! ([`UpdateNavigationWhileEditing`]); a game never edits.
//!
//! While editing there are no colliders: what's solid is the meshes physics will
//! make colliders of, asked as character placement asks them
//! ([`crate::physics::SolidMeshes`]), and objects whose class makes them pawns
//! as play starts are left out as play leaves them out. Each mesh built is kept
//! beside the level ([`super::saved`]); play starts with that one when it's of
//! the level as it is, else builds its own once all is solid.
//!
//! While playing, Navigation Bounds placed, changed or removed (by game code) have
//! the mesh built again for them.

use bevy::{math::Affine3A, prelude::*, render::primitives::Aabb};

use super::{
    build::{bounds_of, box_round, BuildInput, NavState, Navigation, ProjectNavigation},
    left_out, AffectsNoNavigation,
};
use crate::{
    actor::{ActorData, ActorRegistry},
    collision::ResolvedCollision,
    import::{ModelCollision, ModelImports},
    level::{CurrentLevel, LevelObject, ObjectComponent, ObjectKind},
    physics::{simple_triangles, triangles_of, CollisionPart, SolidMeshes},
    project::ProjectSettings,
    EngineMode,
};

/// Asks for the level's navigation mesh to be kept up to date while editing (the
/// editor inserts it; Show > Navigation draws the mesh). Unreal: the editor's
/// Update Navigation Automatically.
#[derive(Resource, Default)]
pub struct UpdateNavigationWhileEditing;

/// How long after the last change the mesh is built again, in seconds: not while
/// something is dragged.
pub const QUIET_SECONDS: f64 = 0.3;

/// Each frame: notes what changes the mesh. While editing, anything solid, any
/// object's settings or class, a class or a model's import settings (or the
/// bounds) changed; while playing, only the bounds.
#[allow(clippy::type_complexity)]
pub(crate) fn notice_changes(
    (mode, time, asked, mut navigation): (Res<State<EngineMode>>, Res<Time<Real>>, Option<Res<UpdateNavigationWhileEditing>>, ResMut<Navigation>),
    (objects, mut removed_objects, components): (Query<&LevelObject, Changed<LevelObject>>, RemovedComponents<LevelObject>, Query<(), Changed<ObjectComponent>>),
    meshes: Query<Entity, (Or<(Changed<GlobalTransform>, Changed<Mesh3d>, Changed<CollisionPart>)>, Or<(With<Mesh3d>, With<CollisionPart>)>)>,
    (filters, mut removed_meshes, solid): (Query<(), Changed<ResolvedCollision>>, RemovedComponents<Mesh3d>, SolidMeshes),
    (classes, mut removed_classes, registry): (Query<(), Changed<ActorData>>, RemovedComponents<ActorData>, Option<Res<ActorRegistry>>),
    (files, mut files_seen): (Option<Res<ModelImports>>, Local<Option<u32>>),
    (set_off, mut put_back): (Query<(), Changed<AffectsNoNavigation>>, RemovedComponents<AffectsNoNavigation>),
) {
    let bounds_changed = objects.iter().any(|object| matches!(object.0, ObjectKind::NavigationBounds(_)));
    let known = navigation.bounds.clone();
    let bounds_removed = removed_objects.read().any(|e| known.contains(&e));
    let files_version = files.map(|files| files.version());
    let files_changed = std::mem::replace(&mut *files_seen, files_version) != files_version;
    let asked = asked.is_some() && *mode.get() == EngineMode::Editing;
    if !asked {
        removed_meshes.clear();
        removed_classes.clear();
        put_back.clear();
    }
    match mode.get() {
        EngineMode::Playing => {
            if (bounds_changed || bounds_removed) && !matches!(navigation.state, NavState::Unknown) {
                navigation.state = NavState::Unknown;
                // Not the level the mesh beside it was built for any more.
                navigation.at_start = None;
            }
        }
        EngineMode::Editing if asked => {
            let solid_moved = meshes.iter().any(|mesh| solid.shape_for_characters(mesh) != ModelCollision::None);
            // (Read through: each is noticed once.)
            let gone = removed_meshes.read().count() + removed_classes.read().count() > 0;
            // Set to affect navigation, or not to (play's own changes are game code's: `nav::set_affects_navigation`).
            let navigation_setting = !set_off.is_empty() || put_back.read().count() > 0;
            // An object's settings (what it's solid as among them), its class or
            // a class (built on Pawn now, or no longer).
            let settings = !objects.is_empty() || !components.is_empty() || !classes.is_empty() || registry.is_some_and(|r| r.is_changed());
            if bounds_changed || bounds_removed || solid_moved || gone || settings || navigation_setting || !filters.is_empty() || files_changed {
                navigation.edited_at = Some(time.elapsed_secs_f64());
            }
        }
        EngineMode::Editing => {}
    }
}

/// Each frame while editing, if the editor asks for it: builds the mesh again once
/// the level has been left alone for [`QUIET_SECONDS`], and takes it when built.
pub(crate) fn update_while_editing(world: &mut World) {
    if !world.contains_resource::<UpdateNavigationWhileEditing>() {
        return;
    }
    let now = world.resource::<Time<Real>>().elapsed_secs_f64();
    let level = world.get_resource::<CurrentLevel>().map_or(0, |level| level.generation);
    let walker = world.get_resource::<ProjectSettings>().map(|p| p.navigation.clamped()).unwrap_or_default();
    let mut navigation = world.resource_mut::<Navigation>();
    if navigation.level != level {
        // Another level: the mesh shown was the one before's.
        navigation.state = NavState::Unknown;
        navigation.last = None;
    }
    if navigation.level != level || !navigation.walker.same_walker(&walker) {
        navigation.level = level;
        navigation.walker = walker;
        navigation.edited_at = Some(now);
    }
    navigation.poll();
    super::saved::write_beside_level(world);
    let mut navigation = world.resource_mut::<Navigation>();
    let due = match navigation.edited_at {
        Some(at) => now - at >= QUIET_SECONDS,
        None => matches!(navigation.state, NavState::Unknown),
    };
    if !due || matches!(navigation.state, NavState::Building(_)) {
        return;
    }
    navigation.edited_at = None;
    // (Without bounds, nothing else is looked at: most levels have none.)
    if bounds_of(world).is_empty() {
        world.resource_mut::<Navigation>().state = NavState::Unbounded;
        return;
    }
    let objects = super::saved::objects_fingerprint(world);
    let input = world.run_system_cached(gather_meshes).unwrap_or_default();
    world.resource_mut::<Navigation>().start(BuildInput { objects: Some(objects), ..input });
}

/// As play starts: notes the fingerprint of the level's objects as they are (for
/// the mesh kept beside the level, `nav::saved`); else play builds its own once
/// all is solid, never the one from editing. So it does when the editor hadn't
/// built the mesh again for a change yet: some leave the objects as they were (a
/// model read again, its import settings, the collision filters, a class built
/// again on another base), and the mesh kept beside the level may be older.
pub(crate) fn start_play(world: &mut World) {
    let at_start = super::saved::objects_fingerprint(world);
    let mut navigation = world.resource_mut::<Navigation>();
    let behind = navigation.edited_at.is_some() || matches!(navigation.state, NavState::Building(_));
    navigation.state = NavState::Unknown;
    navigation.edited_at = None;
    navigation.at_start = (!behind).then_some(at_start);
}

/// What the mesh is built from while editing: the bounds, and the triangles of
/// what physics will make block characters in or near them, where they are (not
/// objects whose class makes them pawns as play starts: they're left out in play;
/// nor what doesn't affect navigation, [`AffectsNoNavigation`]).
#[allow(clippy::type_complexity)]
fn gather_meshes(
    world: &mut World,
    params: &mut bevy::ecs::system::SystemState<(
        Res<Assets<Mesh>>,
        Query<(Entity, &Mesh3d, &GlobalTransform, Option<&Aabb>)>,
        Query<(Entity, &CollisionPart, &GlobalTransform)>,
        SolidMeshes,
        Option<Res<ProjectSettings>>,
        Query<&ActorData>,
        Option<Res<ActorRegistry>>,
        Query<(), With<AffectsNoNavigation>>,
        Query<&ChildOf>,
    )>,
) -> BuildInput {
    let bounds = bounds_of(world);
    let (assets, meshes, parts, solid, project, actors, registry, offs, parents) = params.get(world);
    let off = |e: Entity| left_out(e, |e| offs.contains(e), |e| parents.get(e).ok().map(ChildOf::parent));
    // What will be a pawn once play starts isn't one yet: left out (as in play,
    // where a pawn's collision is a character's, which `gather` leaves out).
    let becomes_pawn = |object: Entity| {
        actors.get(object).is_ok_and(|actor| registry.as_ref().and_then(|r| r.0.get(&actor.class)).is_some_and(|class| class.pawn))
    };
    let walker: ProjectNavigation = project.map(|p| p.navigation.clamped()).unwrap_or_default();
    let (min, max) = box_round(&bounds, &walker);
    let mut triangles = Vec::new();
    let near = |at: &GlobalTransform, aabb: Option<&Aabb>| {
        aabb.is_none_or(|aabb| {
            let middle = at.transform_point(aabb.center.into());
            let half = Vec3::from(at.affine().matrix3.abs() * aabb.half_extents);
            (middle - half).cmple(max).all() && (middle + half).cmpge(min).all()
        })
    };
    let drawn = meshes.iter().filter(|(_, _, at, aabb)| near(at, *aabb)).map(|(entity, mesh, at, _)| (entity, &mesh.0, at));
    for (entity, mesh, at) in drawn.chain(parts.iter().map(|(entity, part, at)| (entity, &part.mesh, at))) {
        let collision = solid.shape_for_characters(entity);
        if collision == ModelCollision::None || becomes_pawn(solid.object(entity)) || off(entity) {
            continue;
        }
        let Some(mesh) = assets.get(mesh) else { continue };
        let at = at.compute_transform();
        // A simple shape has its scale in its corners, as physics has it.
        let (corners, place) = match collision.is_simple() {
            true => (simple_triangles(mesh, collision, at.scale), at.with_scale(Vec3::ONE)),
            false => (triangles_of(mesh), at),
        };
        let Some(corners) = corners else { continue };
        let place = Affine3A::from_scale_rotation_translation(place.scale, place.rotation, place.translation);
        triangles.extend(corners.chunks_exact(3).map(|c| [c[0], c[1], c[2]].map(|corner| place.transform_point3(corner))));
    }
    BuildInput { bounds, triangles, walker, objects: None }
}
