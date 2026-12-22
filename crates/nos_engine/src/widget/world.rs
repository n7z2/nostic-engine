//! Widgets in the world: the Panel placed in the level ([`PlacedWidget`]), a
//! flat panel whose picture code-made widgets are drawn into
//! (`widgets.create_on_panel`), and the pointer game code aims at panels
//! ([`WorldPointer`]).

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    image::ImageSampler,
    prelude::*,
    render::{
        camera::RenderTarget,
        render_asset::RenderAssetUsages,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
    },
};
use serde::{Deserialize, Serialize};

use super::WidgetPointer;
use crate::{
    level::{LevelObject, ObjectKind},
    render::NosMaterial,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<WorldPointer>()
        .add_systems(Update, use_world_pointer.before(super::WidgetSet::Controls).run_if(crate::pause::not_held))
        .add_systems(OnExit(crate::EngineMode::Playing), reset_world_pointer)
        .add_systems(PostUpdate, build_panels.before(super::build::show_widgets));
}

/// A Panel placed in the level: a flat panel facing forward (+Z), standing on
/// the object's origin, that game code fills with widgets
/// (`widgets.create_on_panel`). A sign, a screen, a keypad on a wall. Older
/// level files may still name a widget file in it (`path`); that's skipped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlacedWidget {
    /// Metres across and high.
    pub size: [f32; 2],
    /// Pixels from top to bottom; across follows from the size.
    pub lines: u32,
    /// Shows its full colour whatever the lighting, like a screen. Otherwise
    /// the room's lights light it, like a poster.
    pub glow: bool,
}

impl Default for PlacedWidget {
    fn default() -> Self {
        Self { size: [0.8, 0.6], lines: 240, glow: true }
    }
}

impl PlacedWidget {
    /// The picture's size in pixels, the panel's shape.
    pub fn picture(&self) -> UVec2 {
        let [w, h] = self.size.map(|s| s.max(0.01));
        let lines = self.lines.clamp(16, 1024);
        UVec2::new(((lines as f32 * w / h).round() as u32).clamp(16, 2048), lines)
    }
}

/// On a Panel's child camera: what it was built from.
#[derive(Component)]
pub struct WidgetPanel {
    pub image: Handle<Image>,
    pub settings: PlacedWidget,
}

/// The panel's mesh, a child of a Panel.
#[derive(Component)]
pub struct WidgetFace;

fn build_panels(
    mut commands: Commands,
    objects: Query<(Entity, &LevelObject, Option<&Children>), Changed<LevelObject>>,
    panels: Query<&WidgetPanel>,
    faces: Query<(), With<WidgetFace>>,
    mut images: ResMut<Assets<Image>>,
    // Not there in an app without 3D drawing, where nothing is placed.
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<NosMaterial>>>,
) {
    let (Some(mut meshes), Some(mut materials)) = (meshes, materials) else { return };
    for (entity, object, children) in &objects {
        let ObjectKind::Panel(settings) = &object.0 else { continue };
        let children: Vec<Entity> = children.into_iter().flatten().copied().collect();
        let old: Vec<Entity> = children.iter().copied().filter(|c| panels.contains(*c) || faces.contains(*c)).collect();
        if children.iter().any(|c| panels.get(*c).is_ok_and(|p| p.settings == *settings)) {
            continue;
        }
        for child in old {
            commands.entity(child).despawn();
        }
        let size = settings.picture();
        let mut image = Image::new_fill(
            Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0; 4],
            TextureFormat::Bgra8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage =
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        image.sampler = ImageSampler::nearest();
        let image = images.add(image);
        commands.spawn((
            Name::new("Widget Camera"),
            WidgetPanel { image: image.clone(), settings: settings.clone() },
            Camera2d,
            Camera {
                target: RenderTarget::Image(image.clone().into()),
                clear_color: ClearColorConfig::Custom(Color::NONE),
                // Before the cameras that film the level.
                order: -2,
                ..default()
            },
            Msaa::Off,
            Tonemapping::None,
            ChildOf(entity),
        ));
        let [w, h] = settings.size.map(|s| s.max(0.01));
        let material = materials.add(NosMaterial {
            texture: Some(image),
            unlit: settings.glow,
            vertex_color_is_lighting: false,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        commands.spawn((
            Name::new("Widget Face"),
            WidgetFace,
            Mesh3d(meshes.add(Rectangle::new(w, h))),
            MeshMaterial3d(material),
            Transform::from_xyz(0.0, h / 2.0, 0.0),
            ChildOf(entity),
        ));
    }
}

/// Where a ray from `eye` along `forward` meets a Panel: how far,
/// and where in its picture (pixels from the top left). `None` if it misses, or
/// comes from behind.
pub(crate) fn aim_at_panel(eye: Vec3, forward: Vec3, panel: &GlobalTransform, settings: &PlacedWidget) -> Option<(f32, Vec2)> {
    // The panel's middle is half its height above the object's origin.
    let [w, h] = settings.size.map(|s| s.max(0.01));
    let to_panel = panel.affine().inverse();
    let middle = Vec3::Y * h / 2.0;
    let from = to_panel.transform_point3(eye) - middle;
    let along = to_panel.transform_vector3(forward);
    if along.z >= 0.0 || from.z <= 0.0 {
        return None;
    }
    let distance = -from.z / along.z;
    let at = from + along * distance;
    if at.x.abs() > w / 2.0 || at.y.abs() > h / 2.0 {
        return None;
    }
    let uv = Vec2::new(at.x / w + 0.5, 0.5 - at.y / h);
    Some((distance * forward.length(), uv * settings.picture().as_vec2()))
}

/// The pointer that game code aims at panels in the level and presses, like
/// Unreal's `UWidgetInteractionComponent`: [`aim_pointer`] each frame it's
/// meant to be there, [`press_pointer`] and [`release_pointer`] as the game's
/// key goes down and up. While it's on a panel, the [`WidgetPointer`] is there
/// instead of on the screen; there is one, shared.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct WorldPointer {
    /// Where it was aimed since the controls last looked: the panel's camera,
    /// and the point in its picture's pixels.
    aimed: Option<(Entity, Vec2)>,
    held: bool,
    pressed: bool,
    released: bool,
    /// The panel camera it was on when the controls last looked.
    pub(crate) on: Option<Entity>,
}

/// Where the line from `start` to `end` first meets a panel's picture, if
/// nothing solid is in front of it (the wall it hangs on doesn't count): the
/// panel's object, its camera and the point in its pixels. Objects in `ignore`
/// don't block it. A hidden panel (it or what it's on hidden) isn't met, as
/// Unreal's hidden widget components get no hits.
pub(crate) fn panel_on_line(world: &mut World, start: Vec3, end: Vec3, ignore: &[Entity]) -> Option<(Entity, Entity, Vec2)> {
    let line = end - start;
    let length = line.length();
    if length <= 0.0 {
        return None;
    }
    // Each panel's camera, with the settings its picture was built from.
    let mut panels = world.query::<(Entity, &WidgetPanel, &ChildOf)>();
    let panels: Vec<(Entity, Entity, PlacedWidget)> = panels
        .iter(world)
        .map(|(camera, panel, of)| (of.parent(), camera, panel.settings.clone()))
        .filter(|(object, ..)| !is_hidden(world, *object))
        .collect();
    let mut best: Option<(f32, Entity, Entity, Vec2)> = None;
    for (object, camera, settings) in panels {
        let at = GlobalTransform::from(crate::actor::world_transform(world, object));
        let Some((distance, point)) = aim_at_panel(start, line, &at, &settings) else { continue };
        if distance <= length && best.is_none_or(|b| distance < b.0) {
            best = Some((distance, object, camera, point));
        }
    }
    let (distance, object, camera, point) = best?;
    let hidden = crate::actor::cast(world, start, line, distance, ignore, crate::collision::SIGHT_LAYER).is_some_and(|hit| hit.distance < distance - 0.02);
    (!hidden).then_some((object, camera, point))
}

/// Whether `object`, or anything it's on, is hidden (`Visibility::Hidden`),
/// as it is this moment, not as last drawn. What an object is attached to doesn't
/// hide it.
pub(crate) fn is_hidden(world: &World, mut object: Entity) -> bool {
    loop {
        match world.get::<Visibility>(object) {
            Some(Visibility::Hidden) => return true,
            Some(Visibility::Visible) => return false,
            _ => {}
        }
        match world.get::<ChildOf>(object) {
            Some(parent) => object = parent.parent(),
            None => return false,
        }
    }
}

/// Points the world pointer along the line from `start` to `end` for this
/// frame; the panel object it's on, if any.
pub(crate) fn aim_pointer(world: &mut World, start: Vec3, end: Vec3, ignore: &[Entity]) -> Option<Entity> {
    let found = panel_on_line(world, start, end, ignore);
    let mut pointer = world.get_resource_or_init::<WorldPointer>();
    pointer.aimed = found.map(|(_, camera, point)| (camera, point));
    found.map(|(object, ..)| object)
}

/// The world pointer's button goes down, on what it's aimed at.
pub(crate) fn press_pointer(world: &mut World) {
    let mut pointer = world.get_resource_or_init::<WorldPointer>();
    if !pointer.held {
        pointer.held = true;
        pointer.pressed = true;
    }
}

/// The world pointer's button comes up: a button it went down on and is still
/// over is clicked.
pub(crate) fn release_pointer(world: &mut World) {
    let mut pointer = world.get_resource_or_init::<WorldPointer>();
    if pointer.held {
        pointer.held = false;
        pointer.released = true;
    }
}

/// Puts the widget pointer where game code aimed the world pointer, with its
/// button. Aimed nowhere since: it leaves the panel it was on, letting go there.
fn use_world_pointer(mut world_pointer: ResMut<WorldPointer>, pointer: Option<ResMut<WidgetPointer>>) {
    let Some(mut pointer) = pointer else { return };
    let wp = &mut *world_pointer;
    match wp.aimed.take() {
        Some((camera, point)) => {
            *pointer = WidgetPointer {
                camera: Some(camera),
                position: Some(point),
                held: wp.held,
                pressed: wp.pressed,
                released: wp.released,
                scroll: 0.0,
            };
            wp.on = Some(camera);
        }
        None => {
            if let Some(was) = wp.on.take() {
                *pointer = WidgetPointer { camera: Some(was), position: None, released: true, ..default() };
            }
        }
    }
    (wp.pressed, wp.released) = (false, false);
}

fn reset_world_pointer(mut pointer: ResMut<WorldPointer>) {
    *pointer = WorldPointer::default();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData},
        testing::test_app_with,
        widget::WidgetPlugin,
    };
    use std::f32::consts::FRAC_PI_2;

    fn sign(app: &mut App, settings: PlacedWidget) -> Entity {
        let data = LevelObjectData::new("Sign", Transform::IDENTITY, ObjectKind::Panel(settings));
        spawn_object(app.world_mut(), &data)
    }

    fn part<C: Component>(app: &App, of: Entity) -> Option<Entity> {
        app.world().get::<Children>(of)?.iter().find(|c| app.world().get::<C>(*c).is_some())
    }

    #[test]
    fn aiming_finds_the_point_on_the_panel() {
        let settings = PlacedWidget { size: [1.0, 0.5], lines: 100, ..default() };
        let panel = GlobalTransform::IDENTITY;
        let hit = aim_at_panel(Vec3::new(0.0, 0.25, 2.0), Vec3::NEG_Z, &panel, &settings);
        assert_eq!(hit, Some((2.0, Vec2::new(100.0, 50.0))), "the middle, 2 m away");
        let (_, corner) = aim_at_panel(Vec3::new(-0.4, 0.45, 1.0), Vec3::NEG_Z, &panel, &settings).unwrap();
        assert!(corner.distance(Vec2::new(20.0, 10.0)) < 0.01, "{corner}");
        assert_eq!(aim_at_panel(Vec3::new(0.0, 0.25, -2.0), Vec3::Z, &panel, &settings), None, "from behind");
        assert_eq!(aim_at_panel(Vec3::new(0.8, 0.25, 2.0), Vec3::NEG_Z, &panel, &settings), None, "beside it");
        // Turned and moved with its object.
        let turned = GlobalTransform::from(Transform::from_xyz(5.0, 0.0, 0.0).with_rotation(Quat::from_rotation_y(-FRAC_PI_2)));
        let (distance, middle) = aim_at_panel(Vec3::new(3.0, 0.25, 0.0), Vec3::X, &turned, &settings).unwrap();
        assert!((distance - 2.0).abs() < 1e-4 && middle.distance(Vec2::new(100.0, 50.0)) < 0.01);
    }

    #[test]
    fn the_world_pointer_points_at_panels_and_presses() {
        let mut app = test_app_with(60.0, WidgetPlugin);
        // 2 m wide and high, 1.5 m ahead, from the floor up; looked at from 1.6 m up.
        let settings = PlacedWidget { size: [2.0, 2.0], lines: 100, ..default() };
        let at = Transform::from_xyz(0.0, 0.0, -1.5);
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Sign", at, ObjectKind::Panel(settings)));
        app.update();
        let camera = part::<WidgetPanel>(&app, object).unwrap();
        let eye = Vec3::new(0.0, 1.6, 0.0);
        let aim = |app: &mut App, end: Vec3| aim_pointer(app.world_mut(), eye, end, &[]);

        assert_eq!(aim(&mut app, eye + Vec3::NEG_Z * 2.5), Some(object));
        press_pointer(app.world_mut());
        app.update();
        let pointer = app.world().resource::<WidgetPointer>().clone();
        assert_eq!((pointer.camera, pointer.held), (Some(camera), true));
        let point = pointer.position.unwrap();
        assert!((point.x - 50.0).abs() < 1.0 && (point.y - 20.0).abs() < 2.0, "{point}");
        assert!(app.world().resource::<WorldPointer>().on == Some(camera));

        // Still aimed, let go: released there.
        aim(&mut app, eye + Vec3::NEG_Z * 2.5);
        release_pointer(app.world_mut());
        let pointer = app.world().resource::<WorldPointer>().clone();
        assert!(pointer.released && !pointer.held);

        // Too short a line, or aimed elsewhere: not on it, and the pointer leaves.
        app.update();
        assert_eq!(aim(&mut app, eye + Vec3::NEG_Z * 1.0), None);
        assert_eq!(aim(&mut app, eye + Vec3::Z * 2.5), None);
        app.update();
        let left = app.world().resource::<WidgetPointer>().clone();
        assert_eq!((left.camera, left.position, left.held), (Some(camera), None, false), "let go, off the panel");
        assert_eq!(app.world().resource::<WorldPointer>().on, None);

        // Something solid in front hides it; the wall right behind it doesn't.
        let wall = crate::testing::solid(crate::level::Shape::Cuboid { size: [3.0, 3.0, 0.1] }, Transform::from_xyz(0.0, 1.5, -1.56));
        spawn_object(app.world_mut(), &wall);
        app.update();
        app.update();
        assert_eq!(aim(&mut app, eye + Vec3::NEG_Z * 2.5), Some(object), "the wall it hangs on");
        let screen = crate::testing::solid(crate::level::Shape::Cuboid { size: [3.0, 3.0, 0.1] }, Transform::from_xyz(0.0, 1.5, -0.8));
        let screen = spawn_object(app.world_mut(), &screen);
        app.update();
        app.update();
        assert_eq!(aim(&mut app, eye + Vec3::NEG_Z * 2.5), None, "hidden");
        assert_eq!(aim_pointer(app.world_mut(), eye, eye + Vec3::NEG_Z * 2.5, &[screen]), Some(object), "unless ignored");

        // A hidden panel isn't aimed at (as Unreal's hidden widget components get no hits).
        app.world_mut().entity_mut(object).insert(Visibility::Hidden);
        assert_eq!(aim_pointer(app.world_mut(), eye, eye + Vec3::NEG_Z * 2.5, &[screen]), None, "a hidden panel");
        app.world_mut().entity_mut(object).insert(Visibility::Inherited);
        assert_eq!(aim_pointer(app.world_mut(), eye, eye + Vec3::NEG_Z * 2.5, &[screen]), Some(object), "shown again");
    }

    #[test]
    fn picture_follows_the_panels_shape() {
        let wide = PlacedWidget { size: [2.0, 1.0], lines: 100, ..default() };
        assert_eq!(wide.picture(), UVec2::new(200, 100));
        assert_eq!(PlacedWidget { size: [0.0, 0.0], lines: 0, ..default() }.picture(), UVec2::new(16, 16));
    }

    #[test]
    fn older_level_files_call_a_panel_a_widget_and_name_a_file() {
        // Before part 5 of roadmap item 16 a panel could show a widget file
        // (`path`); that's skipped now, the rest still read.
        let old: ObjectKind = ron::from_str(r#"Widget((path: "w.widget.ron", lines: 100))"#).unwrap();
        let panel = PlacedWidget { lines: 100, ..default() };
        assert_eq!(old, ObjectKind::Panel(panel.clone()));
        let saved = ron::to_string(&ObjectKind::Panel(panel)).unwrap();
        assert!(saved.starts_with("Panel(") && !saved.contains("path"), "{saved}");
    }

    #[test]
    fn a_panel_is_drawn_in_the_level() {
        let mut app = test_app_with(60.0, WidgetPlugin);
        let settings = PlacedWidget { size: [1.0, 0.5], lines: 120, glow: true };
        let object = sign(&mut app, settings.clone());
        app.update();
        app.update();

        let camera = part::<WidgetPanel>(&app, object).expect("a camera draws its widgets");
        let image = app.world().get::<WidgetPanel>(camera).unwrap().image.clone();
        assert_eq!(app.world().resource::<Assets<Image>>().get(&image).unwrap().size(), UVec2::new(240, 120));
        let face = part::<WidgetFace>(&app, object).expect("a panel to show it on");
        let material = app.world().get::<MeshMaterial3d<NosMaterial>>(face).unwrap().0.clone();
        let material = app.world().resource::<Assets<NosMaterial>>().get(&material).unwrap();
        assert_eq!(material.texture.as_ref(), Some(&image));
        assert!(material.unlit, "it glows");

        // Lit by the room instead: built again, the old one gone.
        let lit = PlacedWidget { glow: false, ..settings };
        app.world_mut().entity_mut(object).insert(LevelObject(ObjectKind::Panel(lit)));
        app.update();
        app.update();
        let face = part::<WidgetFace>(&app, object).unwrap();
        let material = app.world().get::<MeshMaterial3d<NosMaterial>>(face).unwrap().0.clone();
        assert!(!app.world().resource::<Assets<NosMaterial>>().get(&material).unwrap().unlit);
        assert_eq!(app.world().get::<Children>(object).unwrap().len(), 2, "one camera, one panel");
        assert!(app.world().get_entity(camera).is_err());
    }
}
