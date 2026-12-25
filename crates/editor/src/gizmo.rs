//! Viewport selection and transform gizmo (Unreal style).
//!
//! * Left-click in the viewport selects the clicked object's root (hold
//!   **Alt** to select the exact mesh). Clicking empty space deselects. With
//!   **Ctrl** or **Shift** it adds. Dragging selects everything in a box.
//! * **W / E / R**: move / rotate / scale; **Ctrl+`** world / local. The
//!   viewport toolbar has them too, with snapping (`viewport`).
//! * The gizmo is drawn by egui on top of the viewport image
//!   (`transform-gizmo-egui`), and the selection gets a yellow bounding box.

use bevy::{
    picking::mesh_picking::ray_cast::{MeshRayCast, MeshRayCastSettings, RayCastVisibility},
    prelude::*,
    render::{primitives::Aabb, view::RenderLayers},
};
use bevy_egui::egui;
use nos_engine::{copies::world_box, level::ObjectComponent, prelude::*, render::wind::Sways, volume::VOLUME_COLOR};
use transform_gizmo_egui::{
    math::{DMat4, DQuat, DVec3, DVec4, Transform as GizmoTransform},
    config::{GizmoModeKind, GizmoVisuals}, Gizmo, GizmoConfig, GizmoExt, GizmoMode, GizmoOrientation,
};

use crate::{
    camera::EditorCamera,
    object_picker::ObjectPick,
    selection::{adding, Selection},
    theme,
    ui::{EditorHidden, EditorState},
    viewport::{Snapping, ViewportSettings},
};

#[derive(Resource, Clone, Copy, PartialEq)]
pub struct GizmoSettings {
    pub kind: GizmoModeKind,
    pub orientation: GizmoOrientation,
}

impl Default for GizmoSettings {
    fn default() -> Self {
        Self {
            kind: GizmoModeKind::Translate,
            orientation: GizmoOrientation::Global,
        }
    }
}

fn to_dmat4(m: Mat4) -> DMat4 {
    DMat4::from_cols_array(&m.to_cols_array().map(f64::from))
}

/// Where `point` is drawn in `viewport`, or None behind the camera.
fn on_screen(view_projection: DMat4, viewport: egui::Rect, point: DVec3) -> Option<egui::Pos2> {
    let clip = view_projection * DVec4::new(point.x, point.y, point.z, 1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let (x, y) = (clip.x / clip.w, clip.y / clip.w);
    Some(egui::pos2(
        viewport.left() + ((x + 1.0) * 0.5) as f32 * viewport.width(),
        viewport.top() + ((1.0 - y) * 0.5) as f32 * viewport.height(),
    ))
}

/// The move gizmo's middle: a small white dot with a dark edge, grabbed to move
/// freely (the handle around it, bigger than the dot, takes the mouse).
fn free_move_dot(ui: &egui::Ui, viewport: egui::Rect, at: egui::Pos2) {
    ui.painter_at(viewport).circle(at, FREE_MOVE_DOT, egui::Color32::WHITE, egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(160)));
}

/// The radius of the move gizmo's middle dot, in points.
const FREE_MOVE_DOT: f32 = 4.0;

/// What moving the selection moves: not the locked ones, and not the parts of a
/// selected object, which follow it anyway.
pub fn movable(
    selection: &Selection,
    locked: &Query<(), With<Locked>>,
    parents: &Query<&ChildOf>,
) -> Vec<Entity> {
    let moves = |e: &Entity| {
        !locked.contains(*e) && !parents.iter_ancestors(*e).any(|parent| selection.contains(parent))
    };
    selection.all().iter().copied().filter(moves).collect()
}

/// What the gizmo moves: the component chosen in Properties' Components list
/// (`EditorState::component`) when its object alone is selected and isn't locked, as
/// Unreal's moves a component selected in its Details; else what [`movable`] gives.
pub fn moved_by_gizmo(
    selection: &Selection,
    chosen: Option<&(Entity, String)>,
    locked: &Query<(), With<Locked>>,
    parents: &Query<&ChildOf>,
    components: &Query<(Entity, &ObjectComponent)>,
) -> Vec<Entity> {
    let alone = |owner: Entity| selection.all() == [owner] && !locked.contains(owner);
    // Of that object, also on another of its components.
    let owner_of = |e: Entity| nos_engine::level::components::owner_by(e, |e| parents.get(e).ok().map(ChildOf::parent), |e| components.contains(e));
    let component = chosen.filter(|(owner, _)| alone(*owner)).and_then(|(owner, name)| {
        components.iter().find(|(e, c)| c.name == *name && owner_of(*e) == Some(*owner)).map(|(e, _)| e)
    });
    match component {
        Some(component) => vec![component],
        None => movable(selection, locked, parents),
    }
}

/// The viewport's gizmo, and what's dragged by it.
#[derive(Default)]
pub struct GizmoTool {
    gizmo: Gizmo,
    dragged: Vec<Entity>,
}

impl GizmoTool {
    /// Ends a drag, as the gizmo isn't drawn: it doesn't go on when it is again.
    /// Gives whether there was one.
    pub fn end_drag(&mut self) -> bool {
        let dragging = !self.dragged.is_empty();
        if dragging {
            *self = default();
        }
        dragging
    }
}

/// What the gizmo did this frame.
#[derive(Default)]
pub struct Dragged {
    /// Where to put what's dragged (its `Transform`).
    pub moves: Vec<(Entity, Transform)>,
    /// A drag ended.
    pub ended: bool,
    /// The gizmo is under the mouse, or dragged.
    pub over: bool,
}

/// Draws `gizmo` for things at `places` in `viewport`, seen through a camera's view and
/// lens (`clip_from_view`), and gives where a drag puts them.
pub(crate) fn gizmo_at(
    ui: &egui::Ui,
    gizmo: &mut Gizmo,
    settings: &GizmoSettings,
    snapping: &Snapping,
    viewport: egui::Rect,
    (view, lens): (Mat4, Mat4),
    places: &[Transform],
) -> Option<Vec<Transform>> {
    let (view, lens) = (to_dmat4(view), to_dmat4(lens));
    let moving = settings.kind == GizmoModeKind::Translate;
    gizmo.update_config(GizmoConfig {
        view_matrix: view.into(),
        projection_matrix: lens.into(),
        viewport: transform_gizmo_egui::math::Rect::from_min_max(
            transform_gizmo_egui::math::Pos2::new(viewport.min.x, viewport.min.y),
            transform_gizmo_egui::math::Pos2::new(viewport.max.x, viewport.max.y),
        ),
        modes: GizmoMode::all_from_kind(settings.kind),
        orientation: settings.orientation,
        snapping: snapping.on_for(settings.kind),
        snap_angle: snapping.rotate_step.to_radians(),
        snap_distance: snapping.move_step,
        snap_scale: snapping.scale_step,
        // The move gizmo's "move freely" handle stays grabbable but isn't drawn
        // as the library's big ring: a small dot is drawn instead (below).
        visuals: GizmoVisuals {
            // (the library's own colour type: see-through clears it.)
            s_color: GizmoVisuals::default().s_color.linear_multiply(if moving { 0.0 } else { 1.0 }),
            ..gizmo.config().visuals
        },
        ..*gizmo.config()
    });
    let current: Vec<GizmoTransform> = places
        .iter()
        .map(|place| {
            // (The library has a `glam` of its own.)
            let wide = |v: Vec3| DVec3::from_array(v.to_array().map(f64::from));
            let turn = DQuat::from_array(place.rotation.to_array().map(f64::from));
            GizmoTransform::from_scale_rotation_translation(wide(place.scale), turn, wide(place.translation))
        })
        .collect();
    if moving {
        let middle = places.iter().map(|place| place.translation).sum::<Vec3>() / places.len() as f32;
        let middle = DVec3::from_array(middle.to_array().map(f64::from));
        if let Some(at) = on_screen(lens * view, viewport, middle) {
            free_move_dot(ui, viewport, at);
        }
    }
    let (_, moved) = gizmo.interact(ui, &current)?;
    let place = |new: GizmoTransform| Transform {
        translation: Vec3::from_array(DVec3::from(new.translation).to_array().map(|n| n as f32)),
        rotation: Quat::from_array(DQuat::from(new.rotation).to_array().map(|n| n as f32)).normalize(),
        scale: Vec3::from_array(DVec3::from(new.scale).to_array().map(|n| n as f32)),
    };
    Some(moved.into_iter().map(place).collect())
}

/// Draws the gizmo for `objects` inside `viewport`, and says where a drag puts them.
#[allow(clippy::too_many_arguments)]
pub fn viewport_gizmo(
    ui: &egui::Ui,
    tool: &mut GizmoTool,
    settings: &GizmoSettings,
    snapping: &Snapping,
    viewport: egui::Rect,
    camera: (&Camera, &GlobalTransform),
    objects: &[Entity],
    globals: &Query<&GlobalTransform>,
    parents: &Query<&ChildOf>,
) -> Dragged {
    let placed = |e: &Entity| Some((*e, globals.get(*e).ok()?));
    let objects: Vec<(Entity, &GlobalTransform)> = objects.iter().filter_map(placed).collect();
    // One of them is gone (the game destroyed it), or others are selected, or it's
    // another tool: the drag was of those, each from its own start.
    let mut dragged = Dragged::default();
    let same = tool.gizmo.config().modes == GizmoMode::all_from_kind(settings.kind);
    if !(same && tool.dragged.iter().eq(objects.iter().map(|(e, _)| e))) {
        dragged.ended = tool.end_drag();
    }
    if objects.is_empty() {
        return dragged;
    }
    let (cam, cam_global) = camera;
    let seen = (cam_global.compute_matrix().inverse(), cam.clip_from_view());
    let current: Vec<Transform> = objects.iter().map(|(_, global)| global.compute_transform()).collect();
    if let Some(moved) = gizmo_at(ui, &mut tool.gizmo, settings, snapping, viewport, seen, &current) {
        tool.dragged = objects.iter().map(|(e, _)| *e).collect();
        for ((entity, _), world) in objects.iter().zip(moved) {
            // Gizmo works in world space; convert back to the parent's space.
            let local = match parents.get(*entity).ok().and_then(|p| globals.get(p.parent()).ok()) {
                Some(parent) => GlobalTransform::from(world).reparented_to(parent),
                None => world,
            };
            dragged.moves.push((*entity, local));
        }
    } else if !(tool.gizmo.is_focused() && ui.input(|i| i.pointer.primary_down())) {
        // (Not where the mouse is off the plane it drags along, for a moment.)
        dragged.ended |= !std::mem::take(&mut tool.dragged).is_empty();
    }
    dragged.over = tool.gizmo.is_focused();
    dragged
}

/// Resolves a click queued by the viewport (`EditorState::pending_pick`): selects
/// what was clicked, or while an object picker's eyedropper is on
/// (`EditorState::object_pick`), picks it for the picker; then also finds what's
/// under the mouse, for the hint beside it.
#[allow(clippy::too_many_arguments)]
pub fn process_viewport_pick(
    mut state: ResMut<EditorState>,
    mut ray_cast: MeshRayCast,
    cameras: Query<(&Camera, &GlobalTransform), With<EditorCamera>>,
    parents: Query<&ChildOf>,
    lights: Query<(Entity, &GlobalTransform, &LevelObject, Has<Locked>), Without<HiddenInEditor>>,
    locked: Query<&Name, With<Locked>>,
    names: Query<&Name>,
    keys: Res<ButtonInput<KeyCode>>,
    ignore: Query<(), Or<(With<Effect>, With<EditorHidden>)>>,
    level: Query<(), With<LevelObject>>,
) {
    // Only while it waits for a click: a pick being handed over to Details
    // leaves clicks to select again.
    let picking = ObjectPick::waiting(&state.object_pick);
    let pointer = state.object_pick.as_mut().filter(|_| picking).and_then(|pick| pick.pointer.take());
    if state.pending_pick.is_none() && pointer.is_none() {
        return;
    }
    let Ok((camera, cam_global)) = cameras.single() else {
        return;
    };
    let game_view = state.game_view;
    // Alt picks a part of a model, not the whole (not for the eyedropper).
    let exact = !picking && (keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight));
    let mut object_at = |pixel: Vec2| -> Option<Entity> {
        // These have no mesh: click their shape (not a locked one, nor in game
        // view where there are no shapes; the eyedropper takes any, as Unreal's).
        let light = lights
            .iter()
            .filter(|(_, _, object, locked)| (picking || (!game_view && !locked)) && only_lines(&object.0))
            .filter_map(|(light, at, ..)| {
                let on_screen = camera.world_to_viewport(cam_global, at.translation()).ok()?;
                Some((light, on_screen.distance(pixel)))
            })
            .filter(|(_, distance)| *distance < 12.0)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((light, _)) = light {
            return Some(light);
        }
        let ray = camera.viewport_to_world(cam_global, pixel).ok()?;
        let filter = |e: Entity| !ignore.contains(e);
        let settings = MeshRayCastSettings::default()
            .with_filter(&filter)
            .with_visibility(RayCastVisibility::Visible);
        let mut entity = ray_cast.cast_ray(ray, &settings).first().map(|(e, _)| *e)?;
        if !exact {
            entity = object_of(entity, &parents, &level);
        }
        // (While playing, something only the engine or the editor has.)
        (!ignore.contains(entity)).then_some(entity)
    };
    if picking {
        let hovered = pointer.and_then(&mut object_at);
        let click = state.pending_pick.take().map(&mut object_at);
        let pick = &mut state.object_pick;
        if let Some(on) = pick.as_mut() {
            on.hovered = hovered.map(|e| {
                let name = names.get(e).map_or_else(|_| format!("Object {}", e.index()), |n| n.to_string());
                (name, on.choices.contains(&e))
            });
        }
        if let Some(clicked) = click {
            ObjectPick::click(pick, clicked);
        }
        return;
    }
    let Some(pixel) = state.pending_pick.take() else {
        return;
    };
    let select = |state: &mut EditorState, entity: Option<Entity>| match entity {
        Some(entity) if adding(&keys) => state.selected.toggle(entity),
        None if adding(&keys) => {}
        entity => state.selected.set(entity),
    };
    let hit = object_at(pixel);
    // A locked wall isn't selected, and neither is what's behind it.
    let blocked = hit.map(|hit| object_of(hit, &parents, &level)).and_then(|root| locked.get(root).ok());
    if let Some(name) = blocked {
        state.toasts.fail(format!("{name} is locked"));
    }
    select(&mut state, hit.filter(|_| blocked.is_none()));
}

/// The level object `entity` is part of, a model's mesh say, or the topmost thing
/// it's on if there's none. Not further up: while playing, an object can be
/// attached to another, or to the player's view.
fn object_of(entity: Entity, parents: &Query<&ChildOf>, level: &Query<(), With<LevelObject>>) -> Entity {
    let mut up = std::iter::once(entity).chain(parents.iter_ancestors(entity));
    up.find(|e| level.contains(*e)).unwrap_or_else(|| parents.root_ancestor(entity))
}

/// Selects what fits in the box that was dragged in the viewport and isn't
/// behind something else. Only touching it isn't enough: indoors there's always
/// a wall behind things.
#[allow(clippy::type_complexity)]
pub fn process_viewport_box(
    mut state: ResMut<EditorState>,
    mut ray_cast: MeshRayCast,
    cameras: Query<(&Camera, &GlobalTransform), With<EditorCamera>>,
    objects: Query<
        (Entity, &GlobalTransform, Has<NosPointLight>, Has<SoundSource>),
        (With<LevelObject>, Without<HiddenInEditor>, Without<Locked>),
    >,
    level: Query<(), With<LevelObject>>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    bounds: Query<(&Aabb, &GlobalTransform, Option<&Sways>)>,
    keys: Res<ButtonInput<KeyCode>>,
    ignore: Query<(), Or<(With<Effect>, With<EditorHidden>)>>,
) {
    let Some(area) = state.pending_box.take() else { return };
    let Ok((camera, cam_global)) = cameras.single() else { return };
    let filter = |e: Entity| !ignore.contains(e);
    let settings =
        MeshRayCastSettings::default().with_filter(&filter).with_visibility(RayCastVisibility::Visible);
    let mut found = Vec::new();
    for (entity, at, light, sound) in &objects {
        let mut corners = corners_of(entity, &children, &bounds);
        if corners.is_empty() {
            if !(light || sound) || state.game_view {
                continue; // nothing to see
            }
            corners.push(at.translation());
        }
        let inside =
            |p: &Vec3| camera.world_to_viewport(cam_global, *p).is_ok_and(|p| area.contains(p));
        if !corners.iter().all(inside) {
            continue;
        }
        let middle = corners.iter().sum::<Vec3>() / corners.len() as f32;
        let eye = cam_global.translation();
        let (Ok(direction), distance) = (Dir3::new(middle - eye), eye.distance(middle)) else { continue };
        let hit = ray_cast.cast_ray(Ray3d::new(eye, direction), &settings).first();
        // A lamp is inside its shade, and a cup leans on the wall: allow a bit.
        let in_front = hit.is_some_and(|(mesh, hit)| {
            hit.distance < distance - 0.3 && object_of(*mesh, &parents, &level) != entity
        });
        if !in_front {
            found.push(entity);
        }
    }
    if !adding(&keys) {
        state.selected.clear();
    }
    state.selected.add(found);
}

/// Moves the selection down, or up out of the floor, until it stands on what's
/// below it. Everything stays in the same place to each other, so a lamp stays
/// on its table.
pub fn drop_to_floor(
    mut state: ResMut<EditorState>,
    mut ray_cast: MeshRayCast,
    mut transforms: Query<&mut Transform>,
    globals: Query<&GlobalTransform>,
    locked: Query<(), With<Locked>>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    bounds: Query<(&Aabb, &GlobalTransform, Option<&Sways>)>,
    ignore: Query<(), Or<(With<Effect>, With<EditorHidden>)>>,
) {
    if !std::mem::take(&mut state.drop_to_floor) {
        return;
    }
    let objects = movable(&state.selected, &locked, &parents);
    let filter = |e: Entity| {
        !ignore.contains(e)
            && !objects.contains(&e)
            && !parents.iter_ancestors(e).any(|parent| objects.contains(&parent))
    };
    let settings =
        MeshRayCastSettings::default().with_filter(&filter).with_visibility(RayCastVisibility::Any);
    let mut gap = f32::INFINITY;
    for &object in &objects {
        let mut corners = corners_of(object, &children, &bounds);
        if corners.is_empty() {
            // Lights and sounds only come along, unless there's nothing else.
            if objects.iter().any(|o| !corners_of(*o, &children, &bounds).is_empty()) {
                continue;
            }
            corners.extend(globals.get(object).map(|at| at.translation()));
        }
        let Some((low, high)) = corners.iter().fold(None, |range: Option<(Vec3, Vec3)>, p| {
            let (low, high) = range.unwrap_or((*p, *p));
            Some((low.min(*p), high.max(*p)))
        }) else {
            continue;
        };
        // From its middle, so it's also found if the object is partly in it. Not
        // quite from the sides, where it may touch a wall.
        let (middle, side) = ((low + high) / 2.0, (high - low) * 0.4);
        for (x, z) in [(0.0, 0.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let from = middle + Vec3::new(x * side.x, 0.001, z * side.z);
            let hit = ray_cast.cast_ray(Ray3d::new(from, Dir3::NEG_Y), &settings).first();
            gap = hit.map_or(gap, |(_, hit)| gap.min(low.y - hit.point.y));
        }
    }
    if !gap.is_finite() {
        state.toasts.fail("Nothing to stand on below it");
        return;
    }
    if gap.abs() < 1e-3 {
        return;
    }
    for object in objects {
        let Ok(global) = globals.get(object) else { continue };
        let world = global.compute_transform();
        let world = world.with_translation(world.translation - Vec3::Y * gap);
        let parent = parents.get(object).ok().and_then(|p| globals.get(p.parent()).ok());
        if let Ok(mut transform) = transforms.get_mut(object) {
            transform.translation = match parent {
                Some(parent) => GlobalTransform::from(world).reparented_to(parent).translation,
                None => transform.translation - Vec3::Y * gap,
            };
        }
    }
}

/// Corners of the boxes around everything that's drawn of an object, at rest.
fn corners_of(
    entity: Entity,
    children: &Query<&Children>,
    bounds: &Query<(&Aabb, &GlobalTransform, Option<&Sways>)>,
) -> Vec<Vec3> {
    let parts = std::iter::once(entity).chain(children.iter_descendants(entity));
    let corners = |(aabb, global, sways): (&Aabb, &GlobalTransform, Option<&Sways>)| {
        let aabb = Sways::at_rest(sways, aabb);
        let (middle, half, global) = (Vec3::from(aabb.center), Vec3::from(aabb.half_extents), *global);
        (0..8).map(move |i| {
            let side = |bit: usize| if i >> bit & 1 == 0 { -1.0 } else { 1.0 };
            global.transform_point(middle + half * Vec3::new(side(0), side(1), side(2)))
        })
    };
    parts.filter_map(|part| bounds.get(part).ok()).flat_map(corners).collect()
}

/// Lines that show where lights and sounds are, drawn over everything.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct LightShapes;

pub fn setup_light_shapes(mut store: ResMut<GizmoConfigStore>) {
    store.config_mut::<LightShapes>().0.depth_bias = -1.0;
    // Only the editor's view shows lines, not security cameras.
    for (_, config, _) in store.iter_mut() {
        config.render_layers = RenderLayers::layer(EDITOR_LAYER);
    }
}

/// The colour a light's shape is drawn in: what it shines, so with Colour from
/// warmth its Warmth shows too, kept as bright as the screen can show (a
/// Warmth's red or blue can be more) in the same hue.
fn shape_colour(light: &NosPointLight) -> Color {
    let shining = light.shining_colour().to_linear();
    let most = shining.red.max(shining.green).max(shining.blue).max(1.0);
    LinearRgba::rgb(shining.red / most, shining.green / most, shining.blue / most).into()
}

/// Shape of every light; the selected one also shows how far it reaches.
pub fn draw_lights(
    state: Res<EditorState>,
    settings: Res<ViewportSettings>,
    mut gizmos: Gizmos<LightShapes>,
    lights: Query<(Entity, &NosPointLight, &GlobalTransform), Without<HiddenInEditor>>,
) {
    if state.game_view || !settings.show.lights {
        return;
    }
    for (entity, light, global) in &lights {
        let (_, rotation, at) = global.to_scale_rotation_translation();
        let alpha = if state.selected.contains(entity) { 1.0 } else { 0.6 };
        let selected = state.selected.main() == Some(entity);
        let color = shape_colour(light).with_alpha(alpha);
        let end = rotation * Vec3::X * light.length / 2.0;
        gizmos.sphere(Isometry3d::from_translation(at), 0.06, color);
        if light.length > 0.0 {
            gizmos.line(at - end, at + end, color);
        }
        if let Some(angle) = light.angle {
            let reach = if selected { light.range } else { 0.4 };
            let (sin, cos) = angle.to_radians().sin_cos();
            let middle = at + rotation * Vec3::NEG_Z * reach * cos;
            gizmos.circle(Isometry3d::new(middle, rotation), reach * sin, color);
            for side in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y] {
                gizmos.line(at, middle + rotation * side * reach * sin, color);
            }
        } else if selected {
            for place in [at - end, at + end] {
                gizmos.sphere(Isometry3d::from_translation(place), light.range, color.with_alpha(0.25));
            }
        }
    }
}

/// Has no mesh, only lines in the editor.
fn only_lines(kind: &ObjectKind) -> bool {
    matches!(
        kind,
        ObjectKind::PointLight { .. }
            | ObjectKind::SpotLight { .. }
            | ObjectKind::Sound(_)
            | ObjectKind::SoundZone(_)
            | ObjectKind::PostProcessVolume(_)
            | ObjectKind::BakeBounds(_)
            | ObjectKind::NavigationBounds(_)
            | ObjectKind::Particles(_)
            | ObjectKind::Camera(_)
            | ObjectKind::SequencePlayer(_)
            | ObjectKind::DirectionalLight(_)
            | ObjectKind::AmbientLight(_)
            | ObjectKind::HeightFog(_)
            | ObjectKind::Empty
    )
}

/// A world light's colour as its shape is drawn: the hue, as bright as the
/// screen shows.
fn hue_of(color: [f32; 3]) -> Color {
    let most = color.into_iter().fold(0.05, f32::max);
    Color::srgb(color[0] / most, color[1] / most, color[2] / most)
}

/// A Directional Light: a small sun, and an arrow the way it shines (longer
/// selected), as an editor shows one.
fn draw_sun(gizmos: &mut Gizmos<LightShapes>, global: &GlobalTransform, color: Color, selected: bool) {
    let (_, rotation, at) = global.to_scale_rotation_translation();
    let along = rotation * Vec3::NEG_Z;
    gizmos.circle(Isometry3d::new(at, rotation), 0.2, color);
    for i in 0..8 {
        let around = Quat::from_axis_angle(along, i as f32 * std::f32::consts::FRAC_PI_4) * (rotation * Vec3::X);
        gizmos.line(at + around * 0.28, at + around * 0.4, color);
    }
    let length = if selected { 3.0 } else { 1.0 };
    gizmos.arrow(at, at + along * length, color);
}

/// An Ambient Light: a small ball with light going out all ways.
fn draw_ambient(gizmos: &mut Gizmos<LightShapes>, at: Vec3, color: Color) {
    gizmos.sphere(Isometry3d::from_translation(at), 0.15, color);
    for axis in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
        gizmos.line(at + axis * 0.2, at + axis * 0.35, color);
    }
}

/// A Height Fog: flat squares at its height, where it starts to thin out;
/// wider ones selected.
fn draw_fog(gizmos: &mut Gizmos<LightShapes>, at: Vec3, color: Color, selected: bool) {
    let flat = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let sizes: &[f32] = if selected { &[0.5, 4.0, 12.0] } else { &[0.5] };
    for size in sizes {
        gizmos.rect(Isometry3d::new(at, flat), Vec2::splat(*size), color);
    }
}

/// Where particles come from, and where objects without any shape are.
pub fn draw_markers(
    state: Res<EditorState>,
    settings: Res<ViewportSettings>,
    mut gizmos: Gizmos<LightShapes>,
    objects: Query<(Entity, &LevelObject, &GlobalTransform), Without<HiddenInEditor>>,
) {
    if state.game_view {
        return;
    }
    let show = settings.show;
    for (entity, object, global) in &objects {
        let selected = state.selected.contains(entity);
        let alpha = if selected { 1.0 } else { 0.5 };
        let (color, area) = match &object.0 {
            ObjectKind::Particles(particles) if show.volumes => (theme::shape::PARTICLES.with_alpha(alpha), Some(particles.area)),
            ObjectKind::SoundZone(zone) if show.volumes => (theme::shape::SOUND_ZONE.with_alpha(alpha), Some(zone.size)),
            // Its box always, as Unreal draws a volume's brush.
            ObjectKind::PostProcessVolume(volume) if show.volumes => {
                let color = theme::shape::EFFECT_VOLUME.with_alpha(alpha);
                let size = Transform::from_scale(Vec3::from(volume.size).abs().max(Vec3::splat(0.01)));
                gizmos.cuboid(global.mul_transform(size), color);
                (color, None)
            }
            // Its box always too (Unreal draws a Lightmass Importance Volume's brush).
            ObjectKind::BakeBounds(bounds) if show.volumes => {
                let color = theme::shape::BAKE_BOUNDS.with_alpha(alpha);
                let size = Transform::from_scale(Vec3::from(bounds.size).abs().max(Vec3::splat(0.01)));
                gizmos.cuboid(global.mul_transform(size), color);
                (color, None)
            }
            // And a Navigation Bounds' (Unreal draws a Nav Mesh Bounds Volume's brush).
            ObjectKind::NavigationBounds(bounds) if show.volumes => {
                let color = theme::shape::NAVIGATION_BOUNDS.with_alpha(alpha);
                let size = Transform::from_scale(Vec3::from(bounds.size).abs().max(Vec3::splat(0.01)));
                gizmos.cuboid(global.mul_transform(size), color);
                (color, None)
            }
            ObjectKind::Empty | ObjectKind::SequencePlayer(_) if show.helpers => (theme::shape::EMPTY.with_alpha(alpha), None),
            ObjectKind::DirectionalLight(sun) if show.lights => {
                draw_sun(&mut gizmos, global, hue_of(sun.color).with_alpha(alpha), selected);
                continue;
            }
            ObjectKind::AmbientLight(ambient) if show.lights => {
                draw_ambient(&mut gizmos, global.translation(), hue_of(ambient.color).with_alpha(alpha));
                continue;
            }
            ObjectKind::HeightFog(_) if show.volumes => {
                draw_fog(&mut gizmos, global.translation(), theme::shape::HEIGHT_FOG.with_alpha(alpha), selected);
                continue;
            }
            ObjectKind::Camera(camera) if show.cameras => {
                draw_view(&mut gizmos, global, camera, theme::shape::CAMERA.with_alpha(alpha), selected);
                continue;
            }
            _ => continue,
        };
        let at = global.translation();
        for axis in Vec3::AXES {
            gizmos.line(at - axis * 0.12, at + axis * 0.12, color);
        }
        if let Some(area) = area.filter(|_| selected) {
            let area = Transform::from_scale(Vec3::from(area).max(Vec3::splat(0.01)));
            gizmos.cuboid(global.mul_transform(area), color);
        }
    }
}

/// Show > Navigation: the edges of the level's navigation mesh's polygons, a
/// little above them, as Unreal's Show > Navigation draws the mesh (kept up to
/// date as the level is edited: `nos_engine::nav::editing`).
pub fn draw_navigation(
    state: Res<EditorState>,
    settings: Res<ViewportSettings>,
    navigation: Option<Res<nos_engine::nav::Navigation>>,
    mut gizmos: Gizmos<LightShapes>,
) {
    if state.game_view || !settings.show.navigation {
        return;
    }
    let Some(mesh) = navigation.and_then(|navigation| navigation.shown()) else { return };
    let color = theme::shape::NAVIGATION.with_alpha(0.8);
    for corners in mesh.outlines() {
        let lifted = |i: usize| corners[i % corners.len()] + Vec3::Y * NAVIGATION_LIFT;
        for i in 0..corners.len() {
            gizmos.line(lifted(i), lifted(i + 1), color);
        }
    }
}

/// How far above the navigation mesh its edges are drawn, so the floor doesn't hide them.
const NAVIGATION_LIFT: f32 = 0.05;

/// Collision volumes, as Unreal draws shape components: their edges, while
/// editing. In the Collision view mode the engine draws them (also while playing).
pub fn draw_volumes(
    state: Res<EditorState>,
    settings: Res<ViewportSettings>,
    mode: Res<DrawMode>,
    mut gizmos: Gizmos<LightShapes>,
    volumes: Query<(Entity, &CollisionVolume, &GlobalTransform), Without<HiddenInEditor>>,
) {
    if state.game_view || !settings.show.volumes || *mode == DrawMode::Collision {
        return;
    }
    for (entity, volume, global) in &volumes {
        let alpha = if state.selected.contains(entity) { 1.0 } else { 0.6 };
        volume.placed(&global.compute_transform()).draw(&mut gizmos, VOLUME_COLOR.with_alpha(alpha));
    }
}

/// A security camera: a small box and the edges of what it sees (further when
/// selected).
fn draw_view(gizmos: &mut Gizmos<LightShapes>, global: &GlobalTransform, camera: &SecurityCamera, color: Color, selected: bool) {
    let body = Transform::from_xyz(0.0, 0.0, 0.12).with_scale(Vec3::new(0.16, 0.14, 0.3));
    gizmos.cuboid(global.mul_transform(body), color);
    let size = camera.size().as_vec2();
    let length = if selected { 2.0 } else { 0.5 };
    let up = (camera.fov.to_radians() / 2.0).tan() * length;
    let side = up * size.x / size.y;
    let at = global.translation();
    let corners = [(-side, -up), (side, -up), (side, up), (-side, up)]
        .map(|(x, y)| global.transform_point(Vec3::new(x, y, -length)));
    for i in 0..4 {
        gizmos.line(at, corners[i], color);
        gizmos.line(corners[i], corners[(i + 1) % 4], color);
    }
}

/// The transform tools' keys (W / E / R, Ctrl+` world or local), and G
/// hiding the editor's shapes, the person's (Preferences > Shortcuts); not
/// while flying the camera or typing.
pub fn gizmo_hotkeys(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut contexts: bevy_egui::EguiContexts,
    preferences: Res<crate::preferences::Preferences>,
    mut settings: ResMut<GizmoSettings>,
    mut state: ResMut<EditorState>,
) {
    use crate::shortcuts::Command;
    if mouse.pressed(MouseButton::Right)
        || contexts.try_ctx_mut().is_none_or(|c| crate::colour_picker::holds_keys(c))
        || state.asset_tab_has_keys()
    {
        return; // (The Model tab reads its own.)
    }
    let pressed = |command| preferences.shortcuts.pressed(command, &keys);
    if pressed(Command::WorldOrLocal) {
        settings.orientation = match settings.orientation {
            GizmoOrientation::Global => GizmoOrientation::Local,
            _ => GizmoOrientation::Global,
        };
    }
    if pressed(Command::HideEditorShapes) {
        state.game_view = !state.game_view;
    }
    if pressed(Command::MoveTool) {
        settings.kind = GizmoModeKind::Translate;
    } else if pressed(Command::RotateTool) {
        settings.kind = GizmoModeKind::Rotate;
    } else if pressed(Command::ScaleTool) {
        settings.kind = GizmoModeKind::Scale;
    }
}

/// Yellow bounding boxes around every mesh of the selection, and grey ones
/// around everything else when Show > Bounds is on; of what sways, at rest.
pub fn draw_selection_bounds(
    state: Res<EditorState>,
    settings: Res<ViewportSettings>,
    mut gizmos: Gizmos,
    children: Query<&Children>,
    bounds: Query<(&Aabb, &GlobalTransform, Option<&ModelCopy>, Option<&Sways>)>,
    objects: Query<Entity, (With<LevelObject>, Without<HiddenInEditor>, Without<ChildOf>)>,
) {
    let show = settings.show;
    let all: Vec<Entity> = if show.bounds && !state.game_view { objects.iter().collect() } else { Vec::new() };
    let selected = if show.selection { state.selected.all() } else { &[] };
    let others = all.iter().filter(|e| !selected.contains(e));
    let boxes = selected.iter().map(|e| (*e, true)).chain(others.map(|e| (*e, false)));
    for (selected, chosen) in boxes {
        let main = state.selected.main() == Some(selected);
        let color = match (chosen, main) {
            (false, _) => theme::shape::BOUNDS,
            (true, true) => theme::shape::SELECTED_MAIN,
            (true, false) => theme::shape::SELECTED_OTHER,
        };
        // One around all copies of a mesh: thousands would be a tangle.
        let mut around: Vec<Option<(Vec3, Vec3)>> = Vec::new();
        for entity in std::iter::once(selected).chain(children.iter_descendants(selected)) {
            let Ok((aabb, global, copy, sways)) = bounds.get(entity) else { continue };
            let aabb = Sways::at_rest(sways, aabb);
            if let Some(copy) = copy {
                let (low, high) = world_box(aabb, global);
                around.resize(around.len().max(copy.kind + 1), None);
                let (all_low, all_high) = around[copy.kind].get_or_insert((low, high));
                (*all_low, *all_high) = (all_low.min(low), all_high.max(high));
            } else {
                let local = Transform::from_translation(Vec3::from(aabb.center))
                    .with_scale(Vec3::from(aabb.half_extents) * 2.0);
                gizmos.cuboid(
                    GlobalTransform::from(global.compute_matrix() * local.compute_matrix()),
                    color,
                );
            }
        }
        for (low, high) in around.into_iter().flatten() {
            gizmos.cuboid(Transform::from_translation((low + high) / 2.0).with_scale(high - low), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::mesh::MeshAabb;

    #[test]
    fn a_lights_shape_is_the_colour_it_shines() {
        let light = NosPointLight { color: Color::srgb(0.2, 0.6, 1.0), warmth: 1900.0, ..default() };
        let (drawn, own) = (shape_colour(&light).to_linear(), light.color.to_linear());
        assert!((drawn.red - own.red).abs() < 1e-5 && (drawn.blue - own.blue).abs() < 1e-5, "its own: {drawn:?}");
        let warm = NosPointLight { color: Color::WHITE, colour_from_warmth: true, ..light };
        let (drawn, shining) = (shape_colour(&warm).to_linear(), warm.shining_colour().to_linear());
        assert!(drawn.red == 1.0 && shining.red > 1.0, "as bright as the screen can show: {drawn:?}");
        assert!((drawn.green - shining.green / shining.red).abs() < 1e-5, "in the same hue: {drawn:?}, {shining:?}");
    }

    #[test]
    fn free_move_dot_is_where_the_object_is_seen() {
        let viewport = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(800.0, 400.0));
        let projection = Mat4::perspective_rh(1.0, 2.0, 0.1, 100.0);
        let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let view_projection = to_dmat4(projection) * to_dmat4(view);
        let middle = on_screen(view_projection, viewport, DVec3::ZERO).unwrap();
        assert!(middle.distance(viewport.center()) < 0.01, "straight ahead: the middle, got {middle:?}");
        let up = on_screen(view_projection, viewport, DVec3::new(0.0, 1.0, 0.0)).unwrap();
        assert!(up.y < middle.y, "up in the world is up on screen");
        assert_eq!(on_screen(view_projection, viewport, DVec3::new(0.0, 0.0, 10.0)), None, "behind the camera");
    }

    #[test]
    fn what_an_object_is_attached_to_isnt_picked_for_it() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let level = |world: &mut World| world.spawn((LevelObject(ObjectKind::Empty), Transform::default())).id();
        let (hand, torch) = (level(&mut world), level(&mut world));
        let view = world.spawn((Transform::default(), EditorHidden)).id();
        let mesh = world.spawn((Transform::default(), ChildOf(torch))).id();
        let loose = world.spawn((Transform::default(), ChildOf(view))).id();
        let picked = |world: &mut World, e: Entity| {
            world.run_system_once(move |parents: Query<&ChildOf>, level: Query<(), With<LevelObject>>| object_of(e, &parents, &level)).unwrap()
        };
        assert_eq!(picked(&mut world, mesh), torch);
        for on in [hand, view] {
            world.entity_mut(torch).insert(ChildOf(on));
            assert_eq!(picked(&mut world, mesh), torch);
        }
        assert_eq!(picked(&mut world, loose), view, "no object: the topmost, which is left out");
    }

    #[test]
    fn drops_to_the_floor_together() {
        let mut app = App::new();
        app.add_plugins((bevy::asset::AssetPlugin::default(), bevy::transform::TransformPlugin))
            .init_asset::<Mesh>()
            .init_resource::<EditorState>()
            .add_systems(Update, drop_to_floor);
        let cube = |app: &mut App, at: Vec3, size: Vec3| {
            let mesh = Mesh::from(Cuboid::from_size(size));
            let aabb = mesh.compute_aabb().unwrap();
            let mesh = Mesh3d(app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh));
            app.world_mut().spawn((mesh, aabb, Transform::from_translation(at), Visibility::default())).id()
        };
        cube(&mut app, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 1.0, 10.0));
        let table = cube(&mut app, Vec3::new(1.0, 2.0, 0.0), Vec3::ONE);
        let vase = cube(&mut app, Vec3::new(1.0, 2.6, 0.0), Vec3::splat(0.2));
        let lamp = app.world_mut().spawn(Transform::from_xyz(1.0, 3.0, 0.0)).id();
        let drop = |app: &mut App, objects: &[Entity]| {
            app.update();
            let mut state = app.world_mut().resource_mut::<EditorState>();
            state.selected.set(objects.iter().copied());
            state.drop_to_floor = true;
            app.update();
            [table, vase, lamp].map(|e| (app.world().get::<Transform>(e).unwrap().translation.y * 100.0).round())
        };
        assert_eq!(drop(&mut app, &[table, vase, lamp]), [50.0, 110.0, 150.0]);
        // Out of the floor, and onto something else.
        app.world_mut().get_mut::<Transform>(table).unwrap().translation.y = 0.2;
        assert_eq!(drop(&mut app, &[table]), [50.0, 110.0, 150.0]);
        app.world_mut().get_mut::<Transform>(vase).unwrap().translation.y = 1.9;
        assert_eq!(drop(&mut app, &[vase]), [50.0, 110.0, 150.0]);
        assert_eq!(drop(&mut app, &[lamp]), [50.0, 110.0, 120.0]);
        app.world_mut().entity_mut(table).insert(Locked);
        app.world_mut().get_mut::<Transform>(table).unwrap().translation.y = 2.0;
        assert_eq!(drop(&mut app, &[table])[0], 200.0);
    }
}
