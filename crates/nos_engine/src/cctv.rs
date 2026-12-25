//! Security cameras: a camera placed in the level whose picture shows live on
//! the TVs that are tuned to it (`ObjectKind::Tv { camera: Some(name) }`).
//!
//! Each Camera object gets a child `Lens` that renders the scene into a small
//! image. A lens only renders while some screen shows it. Game code can draw
//! widgets over its picture (`widgets.create_on_camera`). Its screen effects
//! (its Post Process Materials, set in Details and saved with it, changed from
//! code with `screen.add_effect`) are kept on the Camera object and passed to
//! its lens.

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    prelude::*,
    render::{
        camera::RenderTarget,
        render_asset::RenderAssetUsages,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
        view::RenderLayers,
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    level::{LevelObject, ObjectKind},
    render::{
        screen_effect::{ScreenEffect, ScreenEffects, ScreenEffectsFromPlay},
        sky::SKY_LAYER,
        NosEnvironment, NosMaterial,
    },
};

pub struct CctvPlugin;

impl Plugin for CctvPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (apply_saved_effects, build_lenses, show_feeds, pass_effects_to_lenses)
                .chain()
                .before(TransformSystem::TransformPropagate),
        );
    }
}

/// Settings of a placed camera. It looks along its forward direction (-Z).
/// Older level files may still name a widget file for its picture (`widget`)
/// or give it the engine's old VHS look (`vhs`, removed: a game makes that
/// look with a screen effect); both are skipped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityCamera {
    /// Degrees, from top to bottom.
    pub fov: f32,
    /// Pixels across; the picture is 4:3.
    pub width: u32,
    /// Metres it can see.
    pub far: f32,
    /// Its Post Process Materials: screen effects run over its picture in this
    /// order, each with its weight and settings, in the editor and while
    /// playing (game code changes them with `screen.add_effect` and the
    /// others until play stops). Unreal: a camera's
    /// `PostProcessSettings.WeightedBlendables`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<ScreenEffect>,
    /// When the player sees through it (`camera.see_through`, a sequence's camera
    /// cut), the screen shows its picture at [`aspect_ratio`](Self::aspect_ratio) with
    /// black bars where the screen is wider or taller: a film's letterbox. Not on a
    /// TV. Unreal: `UCameraComponent::bConstrainAspectRatio`.
    #[serde(skip_serializing_if = "is_off")]
    pub letterbox: bool,
    /// Width over height, with Letterbox: 2.39 for wide film, 1.78 for 16:9. Left out
    /// of the file at its default, so a level saved before it reads and saves the same
    /// (its navigation mesh's fingerprint too). Unreal: `UCameraComponent::AspectRatio`.
    #[serde(skip_serializing_if = "is_film_ratio")]
    pub aspect_ratio: f32,
}

fn is_off(on: &bool) -> bool {
    !*on
}

/// The aspect ratio a camera has unless given another: wide film.
const FILM_RATIO: f32 = 2.39;

fn is_film_ratio(ratio: &f32) -> bool {
    *ratio == FILM_RATIO
}

impl Default for SecurityCamera {
    fn default() -> Self {
        Self { fov: 70.0, width: 192, far: 80.0, effects: Vec::new(), letterbox: false, aspect_ratio: FILM_RATIO }
    }
}

impl SecurityCamera {
    /// What its lens is built from: everything but its effects, which are
    /// passed to the lens as they change (`pass_effects_to_lenses`), so a lens
    /// isn't built again while one is edited.
    fn lens_settings(&self) -> SecurityCamera {
        SecurityCamera { effects: Vec::new(), letterbox: false, aspect_ratio: 0.0, ..self.clone() }
    }

    /// The width over height its picture is held to when the player sees through it;
    /// none if it doesn't hold it ([`letterbox`](Self::letterbox)),
    /// or for a ratio that isn't one.
    pub fn held_aspect_ratio(&self) -> Option<f32> {
        (self.letterbox && self.aspect_ratio.is_finite() && self.aspect_ratio > 0.01).then_some(self.aspect_ratio)
    }

    pub fn size(&self) -> UVec2 {
        let w = self.width.clamp(32, 1024);
        UVec2::new(w, (w * 3 / 4).max(24))
    }
}

/// The child of a Camera object that does the rendering.
#[derive(Component)]
pub struct Lens {
    pub image: Handle<Image>,
    settings: SecurityCamera,
}

/// On a TV screen: the name of the camera it shows.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct CameraFeed(pub String);

/// The lens a screen is showing now, if it found one.
#[derive(Component)]
struct Showing(Option<Entity>);

fn build_lenses(
    mut commands: Commands,
    cameras: Query<(Entity, &LevelObject, Option<&Children>), Changed<LevelObject>>,
    lenses: Query<&Lens>,
    env: Res<NosEnvironment>,
    mut images: ResMut<Assets<Image>>,
) {
    for (entity, object, children) in &cameras {
        let ObjectKind::Camera(settings) = &object.0 else { continue };
        let old: Vec<Entity> = children.into_iter().flatten().copied().filter(|c| lenses.contains(*c)).collect();
        let settings = settings.lens_settings();
        if old.len() == 1 && lenses.get(old[0]).is_ok_and(|l| l.settings == settings) {
            continue;
        }
        for lens in old {
            commands.entity(lens).despawn();
        }
        let size = settings.size();
        let mut image = Image::new_fill(
            Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0, 0, 0, 255],
            TextureFormat::Bgra8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage =
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        let image = images.add(image);
        let lens = commands
            .spawn((
                Name::new("Lens"),
                Lens { image: image.clone(), settings: settings.clone() },
                Camera3d::default(),
                Camera {
                    target: RenderTarget::Image(image.into()),
                    clear_color: ClearColorConfig::Custom(env.fog_color),
                    // Before the game camera, so screens show this frame.
                    order: -1,
                    is_active: false,
                    ..default()
                },
                Projection::from(PerspectiveProjection {
                    fov: settings.fov.clamp(5.0, 170.0).to_radians(),
                    near: 0.05,
                    far: settings.far.max(1.0),
                    aspect_ratio: size.x as f32 / size.y as f32,
                }),
                Msaa::Off,
                Tonemapping::None,
                RenderLayers::from_layers(&[0, SKY_LAYER]),
            ))
            .id();
        commands.entity(entity).add_child(lens);
    }
}

/// Puts each camera's picture on the screens tuned to it, and only lets
/// cameras render that someone can see.
fn show_feeds(
    mut commands: Commands,
    mut screens: Query<(Entity, &CameraFeed, Option<&mut Showing>)>,
    objects: Query<(&Name, &LevelObject, &Children)>,
    mut lenses: Query<(Entity, &Lens, &mut Camera)>,
    mut materials: ResMut<Assets<NosMaterial>>,
) {
    let find = |name: &str| {
        objects
            .iter()
            .filter(|(n, object, _)| n.as_str() == name && matches!(object.0, ObjectKind::Camera(_)))
            .flat_map(|(_, _, children)| children.iter())
            .find(|child| lenses.contains(*child))
    };
    let mut watched = Vec::new();
    for (screen, feed, showing) in &mut screens {
        let lens = find(&feed.0);
        watched.extend(lens);
        if showing.as_ref().is_some_and(|s| s.0 == lens) {
            continue;
        }
        let image = lens.and_then(|l| lenses.get(l).ok()).map(|(_, l, _)| l.image.clone());
        let material = materials.add(NosMaterial {
            // No signal: a dark blue screen.
            base_color: if image.is_some() { Color::linear_rgb(1.3, 1.3, 1.3) } else { Color::srgb(0.02, 0.03, 0.12) },
            texture: image,
            unlit: true,
            ..default()
        });
        commands.entity(screen).insert((MeshMaterial3d(material), Showing(lens)));
        if let Some(mut showing) = showing {
            showing.0 = lens;
        }
    }
    for (entity, _, mut camera) in &mut lenses {
        let active = watched.contains(&entity);
        if camera.is_active != active {
            camera.is_active = active;
        }
    }
}

/// A Camera object's own effects (its Post Process Materials, saved in the
/// level) are its `ScreenEffects`, but while game code has changed them: then
/// they're the game's until play stops, and come back after.
fn apply_saved_effects(
    mut commands: Commands,
    cameras: Query<(Entity, &LevelObject, Option<&ScreenEffects>), Without<ScreenEffectsFromPlay>>,
) {
    for (entity, object, has) in &cameras {
        let ObjectKind::Camera(settings) = &object.0 else { continue };
        let saved = &settings.effects;
        match has {
            Some(effects) if effects.0 == *saved => {}
            None if saved.is_empty() => {}
            Some(_) if saved.is_empty() => drop(commands.entity(entity).remove::<ScreenEffects>()),
            _ => drop(commands.entity(entity).insert(ScreenEffects(saved.clone()))),
        }
    }
}

/// A Camera object's screen effects go on its lens, which draws its picture
/// (also a lens built again).
fn pass_effects_to_lenses(
    mut commands: Commands,
    lenses: Query<(Entity, &ChildOf, Option<&ScreenEffects>), With<Lens>>,
    objects: Query<Ref<ScreenEffects>, Without<Lens>>,
) {
    for (lens, parent, has) in &lenses {
        match objects.get(parent.parent()) {
            Ok(effects) if has.is_none() || effects.is_changed() => {
                commands.entity(lens).insert((*effects).clone());
            }
            Err(_) if has.is_some() => {
                commands.entity(lens).remove::<ScreenEffects>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData},
        testing::test_app_with,
    };

    fn object(name: &str, kind: ObjectKind) -> LevelObjectData {
        LevelObjectData::new(name, Transform::IDENTITY, kind)
    }

    #[test]
    fn a_camera_without_a_letterbox_is_written_as_before_it_had_one() {
        let written = ron::to_string(&SecurityCamera::default()).unwrap();
        assert!(!written.contains("aspect"), "{written}");
        let held = SecurityCamera { letterbox: true, aspect_ratio: 1.85, ..default() };
        let read: SecurityCamera = ron::from_str(&ron::to_string(&held).unwrap()).unwrap();
        assert_eq!(read.held_aspect_ratio(), Some(1.85));
        let wide: SecurityCamera = ron::from_str("(letterbox: true)").unwrap();
        assert_eq!(wide.held_aspect_ratio(), Some(FILM_RATIO), "wide film unless given");
    }

    fn screen_of(app: &mut App) -> Option<Entity> {
        app.world_mut().query_filtered::<Entity, With<CameraFeed>>().iter(app.world()).next()
    }

    #[test]
    fn a_tv_shows_the_camera_it_is_tuned_to() {
        let mut app = test_app_with(60.0, CctvPlugin);
        let tv = ObjectKind::Tv { video: None, camera: Some("Hall Camera".into()) };
        spawn_object(app.world_mut(), &object("Monitor", tv));
        app.update();
        let screen = screen_of(&mut app).expect("the TV has a screen for the camera");
        let showing = |app: &App| app.world().get::<Showing>(screen).and_then(|s| s.0);
        assert_eq!(showing(&app), None, "no such camera yet: no signal");

        spawn_object(app.world_mut(), &object("Hall Camera", ObjectKind::Camera(SecurityCamera::default())));
        app.update();
        app.update();
        let lens = showing(&app).expect("it found the camera");
        assert!(app.world().get::<Camera>(lens).unwrap().is_active, "a watched camera renders");
        let image = &app.world().get::<Lens>(lens).unwrap().image;
        let material = app.world().get::<MeshMaterial3d<NosMaterial>>(screen).unwrap();
        let material = app.world().resource::<Assets<NosMaterial>>().get(&material.0).unwrap();
        assert_eq!(material.texture.as_ref(), Some(image));
    }

    #[test]
    fn nobody_watching_means_no_rendering() {
        let mut app = test_app_with(60.0, CctvPlugin);
        spawn_object(app.world_mut(), &object("Cam", ObjectKind::Camera(SecurityCamera::default())));
        app.update();
        app.update();
        let mut cameras = app.world_mut().query_filtered::<&Camera, With<Lens>>();
        let cameras: Vec<_> = cameras.iter(app.world()).collect();
        assert_eq!(cameras.len(), 1);
        assert!(!cameras[0].is_active);
    }

    #[test]
    fn a_cameras_screen_effects_go_on_its_lens() {
        use crate::{actor::ActorContext, testing::stop};
        let mut app = test_app_with(60.0, CctvPlugin);
        let cam = spawn_object(app.world_mut(), &object("Cam", ObjectKind::Camera(SecurityCamera::default())));
        app.update();
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: cam };
        assert!(ctx.screen().add_effect(cam, "Shaders/Tape.wgsl", 1.0));
        app.update();
        let lens_effects = |app: &mut App| {
            let mut lenses = app.world_mut().query_filtered::<Option<&ScreenEffects>, With<Lens>>();
            lenses.single(app.world()).unwrap().map(|e| e.0.iter().map(|e| e.shader.clone()).collect::<Vec<_>>())
        };
        assert_eq!(lens_effects(&mut app).unwrap(), ["Shaders/Tape.wgsl"]);

        // A lens built again (other settings) gets them too.
        let wider = SecurityCamera { fov: 90.0, ..default() };
        app.world_mut().get_mut::<LevelObject>(cam).unwrap().0 = ObjectKind::Camera(wider);
        app.update();
        app.update();
        assert_eq!(lens_effects(&mut app).unwrap(), ["Shaders/Tape.wgsl"]);

        let mut ctx = ActorContext { ecs: app.world_mut(), entity: cam };
        assert!(ctx.screen().set_effect_value(cam, "Shaders/Tape.wgsl", "noise", 0.5));
        app.update();
        let mut lenses = app.world_mut().query_filtered::<&ScreenEffects, With<Lens>>();
        assert_eq!(lenses.single(app.world()).unwrap().0[0].value("noise"), Some(0.5), "changes follow");

        stop(&mut app);
        app.update();
        let mut with_effects = app.world_mut().query_filtered::<(), With<ScreenEffects>>();
        assert_eq!(with_effects.iter(app.world()).count(), 0, "gone when play stops, from the lens too");
    }

    #[test]
    fn a_cameras_post_process_materials_are_its_effects_in_the_editor_and_after_play() {
        use crate::{actor::ActorContext, testing::stop};
        let tape = ScreenEffect { shader: "Shaders/Tape.wgsl".into(), weight: 0.5, values: vec![("noise".into(), 0.2)], ..default() };
        let saved = SecurityCamera { effects: vec![tape.clone()], ..default() };
        let mut app = test_app_with(60.0, CctvPlugin);
        let cam = spawn_object(app.world_mut(), &object("Cam", ObjectKind::Camera(saved)));
        app.update();
        app.update();
        let shaders = |app: &mut App, of: Entity| {
            app.world().get::<ScreenEffects>(of).map(|e| e.0.iter().map(|e| (e.shader.clone(), e.weight)).collect::<Vec<_>>())
        };
        let mut lenses = app.world_mut().query_filtered::<Entity, With<Lens>>();
        let the_lens = lenses.single(app.world()).unwrap();
        let tape_at = |weight| vec![("Shaders/Tape.wgsl".to_owned(), weight)];
        assert_eq!(shaders(&mut app, cam), Some(tape_at(0.5)), "on the camera without playing (the editor)");
        assert_eq!(shaders(&mut app, the_lens), Some(tape_at(0.5)), "and on its lens");

        // Edited in Details: the lens follows, without being built again.
        let edited = SecurityCamera { effects: vec![ScreenEffect { weight: 0.8, ..tape.clone() }], ..default() };
        app.world_mut().get_mut::<LevelObject>(cam).unwrap().0 = ObjectKind::Camera(edited);
        app.update();
        app.update();
        let mut lenses = app.world_mut().query_filtered::<Entity, With<Lens>>();
        assert_eq!(lenses.single(app.world()).unwrap(), the_lens, "the same lens");
        assert_eq!(shaders(&mut app, the_lens), Some(tape_at(0.8)));

        // Game code adds to them while playing; its settings are read as saved.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: cam };
        assert_eq!(ctx.screen().effect_value(cam, "Shaders/Tape.wgsl", "noise"), 0.2, "as the level sets it");
        assert!(ctx.screen().add_effect(cam, "Shaders/Grey.wgsl", 1.0));
        assert!(ctx.screen().set_effect_value(cam, "Shaders/Tape.wgsl", "noise", 0.9));
        app.update();
        let both = vec![("Shaders/Tape.wgsl".to_owned(), 0.8), ("Shaders/Grey.wgsl".to_owned(), 1.0)];
        assert_eq!(shaders(&mut app, cam), Some(both.clone()), "after the saved ones");
        assert_eq!(shaders(&mut app, the_lens), Some(both));

        // Stopped: back to what's saved (the level as play started: the test
        // app plays from the start), the game's changes gone.
        stop(&mut app);
        app.update();
        app.update();
        let cam = app.world_mut().query_filtered::<Entity, With<LevelObject>>().single(app.world()).unwrap();
        assert_eq!(shaders(&mut app, cam), Some(tape_at(0.5)));
        assert_eq!(app.world().get::<ScreenEffects>(cam).unwrap().0[0].value("noise"), Some(0.2));
        let mut lenses = app.world_mut().query_filtered::<Entity, With<Lens>>();
        let the_lens = lenses.single(app.world()).unwrap();
        assert_eq!(shaders(&mut app, the_lens), Some(tape_at(0.5)));

        // None left: none on the camera or its lens.
        app.world_mut().get_mut::<LevelObject>(cam).unwrap().0 = ObjectKind::Camera(SecurityCamera::default());
        app.update();
        app.update();
        assert_eq!(shaders(&mut app, cam), None);
        assert_eq!(shaders(&mut app, the_lens), None);
    }

    #[test]
    fn a_cameras_effects_are_saved_only_when_it_has_some() {
        let plain = ron::to_string(&SecurityCamera::default()).unwrap();
        assert!(!plain.contains("effects"), "{plain}");
        let taped = SecurityCamera { effects: vec![ScreenEffect { shader: "Shaders/Tape.wgsl".into(), ..default() }], ..default() };
        let saved = ron::to_string(&taped).unwrap();
        assert!(saved.contains(r#"effects:[(shader:"Shaders/Tape.wgsl",weight:1.0)]"#), "{saved}");
        assert_eq!(ron::from_str::<SecurityCamera>(&saved).unwrap(), taped);
    }

    #[test]
    fn older_level_files_with_a_camera_widget_still_load() {
        // Before part 5 of roadmap item 16 a camera could show a widget file; skipped now.
        let old: ObjectKind = ron::from_str(r#"Camera((fov: 50.0, widget: Some("widgets/cctv.widget.ron")))"#).unwrap();
        assert_eq!(old, ObjectKind::Camera(SecurityCamera { fov: 50.0, ..default() }));
        let saved = ron::to_string(&old).unwrap();
        assert!(!saved.contains("widget"), "{saved}");
    }

    #[test]
    fn older_level_files_with_a_vhs_look_still_load() {
        // Before part 6 of roadmap item 20 a camera had the engine's own VHS look; skipped now.
        let old: ObjectKind = ron::from_str(
            r#"Camera((fov: 50.0, vhs: Some((scanlines: 0.6, noise: 0.45, rec: true, label: "CAM 2", clock: "03:14:00")), effects: [(shader: "Shaders/Tape.wgsl")]))"#,
        )
        .unwrap();
        let effects = vec![ScreenEffect { shader: "Shaders/Tape.wgsl".into(), ..default() }];
        assert_eq!(old, ObjectKind::Camera(SecurityCamera { fov: 50.0, effects, ..default() }));
        let off: ObjectKind = ron::from_str("Camera((width: 160, vhs: None))").unwrap();
        assert_eq!(off, ObjectKind::Camera(SecurityCamera { width: 160, ..default() }));
        let saved = ron::to_string(&old).unwrap();
        assert!(!saved.contains("vhs"), "{saved}");
    }

    #[test]
    fn picture_is_four_by_three() {
        assert_eq!(SecurityCamera { width: 160, ..default() }.size(), UVec2::new(160, 120));
        assert_eq!(SecurityCamera { width: 1, ..default() }.size(), UVec2::new(32, 24));
    }
}
