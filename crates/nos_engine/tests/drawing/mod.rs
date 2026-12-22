//! Small pictures lit per pixel and drawn for real: rendered on the graphics
//! card, with no window, and read back. Such tests need a graphics card, as the
//! engine does.

use bevy::{
    asset::RenderAssetUsages,
    core_pipeline::tonemapping::Tonemapping,
    log::LogPlugin,
    prelude::*,
    render::{
        batching::gpu_preprocessing::{GpuPreprocessingMode, GpuPreprocessingSupport},
        camera::RenderTarget,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages, WgpuLimits},
        settings::{WgpuFeatures, WgpuSettings},
        view::screenshot::{Screenshot, ScreenshotCaptured},
        RenderApp, RenderPlugin,
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use nos_engine::{
    level::{LevelObject, ObjectKind},
    prelude::*,
    project::ProjectSettings,
    render::{picture::PictureSettings, post_process_volume::PostProcessVolume},
    render::{lighting::LightingMethodOverride, NosRenderPlugin},
    settings::UserSettings,
};

pub const SIZE: UVec2 = UVec2::new(160, 120);

#[derive(Resource, Default)]
struct Taken(Option<Image>);

/// A view from the middle of nothing along -Z, on black.
pub struct Drawing {
    pub app: App,
    #[allow(dead_code)] // not every test file's
    pub camera: Entity,
    #[allow(dead_code)] // not every test file's
    picture: Handle<Image>,
    /// The Effect Volume set to Everywhere with the level's picture, once there's one.
    everywhere: Option<Entity>,
}

/// What a test's level gives: its light, fog and colour levels, and the picture
/// of an Effect Volume set to Everywhere (none when nothing's set).
pub struct TestLevel(pub NosEnvironment, pub PictureSettings);

impl From<NosEnvironment> for TestLevel {
    fn from(environment: NosEnvironment) -> Self {
        Self(environment, PictureSettings::default())
    }
}

impl From<(NosEnvironment, PictureSettings)> for TestLevel {
    fn from((environment, picture): (NosEnvironment, PictureSettings)) -> Self {
        Self(environment, picture)
    }
}

/// A picture without bloom or ambient occlusion, which most tests leave out.
#[allow(dead_code)] // not every test file's
pub fn no_effects() -> PictureSettings {
    PictureSettings { bloom: Some(0.0), ambient_occlusion: Some(0.0), ..default() }
}

impl Drawing {
    #[allow(dead_code)] // not every test file's
    pub fn new(level: impl Into<TestLevel>) -> Self {
        Self::made(level.into(), None, false, |_| {})
    }

    /// With more plugins, and what else `more` does to the app.
    #[allow(dead_code)] // not every test file's
    pub fn with(level: impl Into<TestLevel>, more: impl FnOnce(&mut App)) -> Self {
        Self::made(level.into(), None, false, more)
    }

    /// On a graphics card that allows no more than `limits`, however much this
    /// one does.
    #[allow(dead_code)] // not every test file's
    pub fn with_limits(level: impl Into<TestLevel>, limits: WgpuLimits) -> Self {
        Self::made(level.into(), Some(limits), false, |_| {})
    }

    /// [`Drawing::with_limits`] and [`Drawing::with`] together.
    #[allow(dead_code)] // not every test file's
    pub fn with_limits_and(level: impl Into<TestLevel>, limits: WgpuLimits, more: impl FnOnce(&mut App)) -> Self {
        Self::made(level.into(), Some(limits), false, more)
    }

    /// With what each mesh needs for drawing worked out here, as Bevy does where the
    /// graphics card can't.
    #[allow(dead_code)] // not every test file's
    pub fn with_meshes_sent_whole(level: impl Into<TestLevel>) -> Self {
        Self::made(level.into(), None, true, |_| {})
    }

    fn made(TestLevel(environment, look): TestLevel, constrained_limits: Option<WgpuLimits>, meshes_sent_whole: bool, more: impl FnOnce(&mut App)) -> Self {
        // With what `default_plugins` asks for.
        let render_creation = WgpuSettings { constrained_limits, features: WgpuFeatures::POLYGON_MODE_LINE, ..default() }.into();
        let mut app = App::new();
        let plugins = default_plugins("test")
            .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, close_when_requested: false })
            .set(RenderPlugin { render_creation, synchronous_pipeline_compilation: true, ..default() })
            .disable::<PipelinedRenderingPlugin>()
            .disable::<LogPlugin>()
            .disable::<WinitPlugin>();
        app.add_plugins(plugins)
            .insert_state(EngineMode::Editing)
            .insert_resource(LightingMethodOverride(Some(LightingMethod::PerPixel)))
            .insert_resource(ProjectSettings::default())
            .insert_resource(UserSettings::for_editor(&ProjectSettings::default()))
            .init_resource::<Taken>()
            .add_plugins(NosRenderPlugin);
        more(&mut app);
        while app.plugins_state() == bevy::app::PluginsState::Adding {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if meshes_sent_whole {
            // Before Bevy looks what the graphics card can do.
            app.sub_app_mut(RenderApp).insert_resource(GpuPreprocessingSupport { max_supported_mode: GpuPreprocessingMode::None });
        }
        app.finish();
        app.cleanup();
        *app.world_mut().resource_mut::<NosEnvironment>() = environment;

        let size = Extent3d { width: SIZE.x, height: SIZE.y, depth_or_array_layers: 1 };
        let mut image =
            Image::new_fill(size, TextureDimension::D2, &[0, 0, 0, 255], TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
        image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        let world = app.world_mut();
        let picture = world.resource_mut::<Assets<Image>>().add(image);
        let camera = world.spawn((
            Camera3d::default(),
            Camera { target: RenderTarget::Image(picture.clone().into()), clear_color: ClearColorConfig::Custom(Color::BLACK), ..default() },
            Projection::from(PerspectiveProjection { fov: 60f32.to_radians(), near: 0.05, far: 100.0, ..default() }),
            Msaa::Off,
            Tonemapping::None,
        )).id();
        let mut drawing = Self { app, camera, picture, everywhere: None };
        if !look.is_empty() {
            drawing.look(|picture| *picture = look);
        }
        drawing
    }

    #[allow(dead_code)] // not every test file's
    pub fn solid(&mut self, size: Vec3, at: Vec3, material: NosMaterial) -> Entity {
        let world = self.app.world_mut();
        let mesh = world.resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(size));
        let material = world.resource_mut::<Assets<NosMaterial>>().add(material);
        world.spawn((Mesh3d(mesh), MeshMaterial3d(material), Transform::from_translation(at))).id()
    }

    /// Changes the picture of the level's Effect Volume set to Everywhere,
    /// made the first time.
    #[allow(dead_code)] // not every test file's
    pub fn look(&mut self, change: impl FnOnce(&mut PictureSettings)) {
        let world = self.app.world_mut();
        let everywhere = *self.everywhere.get_or_insert_with(|| {
            let volume = PostProcessVolume { unbound: true, ..default() };
            world.spawn((LevelObject(ObjectKind::PostProcessVolume(volume)), Transform::default())).id()
        });
        let mut object = world.get_mut::<LevelObject>(everywhere).unwrap();
        let ObjectKind::PostProcessVolume(volume) = &mut object.0 else { unreachable!() };
        change(&mut volume.picture);
    }

    /// The picture once what changed is drawn.
    #[allow(dead_code)] // not every test file's
    pub fn draw(&mut self) -> Image {
        for _ in 0..4 {
            self.app.update();
        }
        self.next_frame()
    }

    /// The very next frame, whatever isn't ready in it.
    #[allow(dead_code)] // not every test file's
    pub fn next_frame(&mut self) -> Image {
        self.next_frame_of(self.picture.clone())
    }

    /// The same of another picture cameras draw into.
    pub fn next_frame_of(&mut self, picture: Handle<Image>) -> Image {
        self.app.world_mut().resource_mut::<Taken>().0 = None;
        self.app.world_mut().spawn(Screenshot::image(picture)).observe(
            |shot: Trigger<ScreenshotCaptured>, mut taken: ResMut<Taken>| taken.0 = Some(shot.event().0.clone()),
        );
        for _ in 0..200 {
            self.app.update();
            if let Some(image) = self.app.world_mut().resource_mut::<Taken>().0.take() {
                return image;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no picture came back");
    }
}

/// The colour (linear) the picture has there, in shares of it from its top left.
#[allow(dead_code)] // not every test file's
pub fn color_at(image: &Image, x: f32, y: f32) -> Vec3 {
    let color = image.get_color_at((x * SIZE.x as f32) as u32, (y * SIZE.y as f32) as u32).unwrap().to_linear();
    Vec3::new(color.red, color.green, color.blue)
}
