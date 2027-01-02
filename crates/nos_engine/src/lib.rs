//! `nos_engine` – a small runtime layer on top of Bevy for PS2-era looking
//! first / third person games.
//!
//! * [`render`]  – vertex-lit (Gouraud) material, baked vertex-colour lighting,
//!   per-vertex fog, 16-bit colour + ordered dither, low-res render target.
//! * [`bake`]    – in-engine vertex lighting baker (sun, point lights, AO).
//! * [`shadows`] – dynamic blob shadows (the classic PS2 approach).
//! * [`video`]   – video textures: play a video on any mesh (e.g. a TV).
//! * [`anim`]    – glTF / Mixamo animation playback and a keyframe sequencer.
//! * [`physics`] – collision for level geometry (`avian3d`).
//! * [`volume`]  – collision volumes that block nothing and notice what's in them.
//! * [`actor`]   – game code: actor classes with on_begin / on_tick / on_event / on_end and the engine grouped by system.
//! * [`character`] – pawns and walking characters, for players and AI.
//! * [`nav`]     – sending characters to a place or an object.
//! * [`pause`]   – pausing the game.
//! * [`detached_view`] – a tool's own view of a playing game.
//! * [`player`]  – first / third person controller.
//! * [`input_actions`] – the game's input actions and mapping contexts (Unreal: Enhanced Input).
//! * [`sound`]   – 3D sound, ambience and footsteps.
//! * [`demo`]    – a test level built from primitives.
//! * [`widget`]  – a game's own interface, made of building blocks.
//! * [`project`] – the game's own settings, `project.ron` (Unreal: Project Settings).
//! * [`settings`] – each player's screen settings over the project's (Unreal: `UGameUserSettings`).
//! * [`console`] – what the log said, console commands and stats over the screen (Unreal: the Output Log, console, `stat`).

// So `#[derive(ClassFields)]`, which names `::nos_engine`, works in the engine's
// own code and tests too.
extern crate self as nos_engine;

pub mod actor;
pub mod anim;
pub mod asset_names;
pub mod bake;
pub mod cctv;
pub mod character;
pub mod collision;
pub mod console;
pub mod copies;
pub mod crash;
pub mod curve;
pub mod demo;
pub mod detached_view;
pub mod export;
pub mod frame_timing;
pub mod game_icon;
pub mod game_window;
pub mod import;
pub mod input_actions;
pub mod level;
pub mod lightmap;
pub mod look;
pub mod material;
pub mod models;
pub mod nav;
pub mod object_light;
pub mod particles;
pub mod pause;
pub mod physics;
pub mod player;
pub mod prefab;
pub mod project;
pub mod render;
pub mod saves;
pub mod settings;
pub mod shadows;
pub mod sound;
pub mod teleport;
pub mod standalone;
pub mod testing;
pub mod video;
pub mod volume;
pub mod widget;
pub mod world_rules;

use bevy::{
    app::PluginGroupBuilder,
    image::{ImageAddressMode, ImageSamplerDescriptor},
    prelude::*,
};

/// Asset folder, in the game's own: each game keeps its assets in an `assets/`
/// folder beside its `project.ron`, like Unreal's `Content/`.
pub const ASSET_DIR: &str = "assets";

/// Whether the world is being edited or played.
#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EngineMode {
    #[default]
    Editing,
    Playing,
}

/// There when the game plays on its own, not in the editor's Play: a level opened while
/// playing removes the old one for good, as there's no Stop to bring it back
/// (`level::opening`), and `world.quit` ends the program. Unreal: a game world, not
/// Play In Editor's.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct PlayingOnItsOwn;

/// The settings of the project in the folder `dir` (its `project.ron`) and its surface types
/// (the file beside it), as the game opens, unless something put them in before.
fn read_project_files(app: &mut App, dir: &std::path::Path) {
    if !app.world().contains_resource::<project::ProjectSettings>() {
        app.insert_resource(project::ProjectSettings::load(&dir.join(project::PROJECT_FILE)));
    }
    // The game's surface types, from their own file beside `project.ron`.
    if !app.world().contains_resource::<physics::material::SurfaceTypes>() {
        use physics::material::{SurfaceTypes, SURFACE_TYPES_FILE};
        app.insert_resource(SurfaceTypes::load(&dir.join(SURFACE_TYPES_FILE)));
    }
}

/// Adds every runtime system of the engine.
#[derive(Default)]
pub struct NosEnginePlugin {
    pub start_mode: EngineMode,
}

impl Plugin for NosEnginePlugin {
    fn build(&self, app: &mut App) {
        read_project_files(app, &project::project_dir());
        if settings::is_unattended() {
            // At full speed though its window never has the focus.
            use bevy::winit::{UpdateMode, WinitSettings};
            app.insert_resource(WinitSettings { focused_mode: UpdateMode::Continuous, unfocused_mode: UpdateMode::Continuous });
        }
        app.insert_state(self.start_mode).add_plugins((
            (settings::SettingsPlugin, saves::SavesPlugin, render::NosRenderPlugin, frame_timing::FrameTimingPlugin),
            (bake::BakePlugin, lightmap::LightmapPlugin),
            shadows::BlobShadowPlugin,
            video::VideoTexturePlugin,
            anim::AnimPlugin,
            (physics::PhysicsPlugin, world_rules::WorldRulesPlugin),
            (actor::ActorPlugin, pause::PausePlugin, detached_view::DetachedViewPlugin, game_window::GameWindowPlugin),
            character::CharacterPlugin,
            nav::NavPlugin,
            player::PlayerPlugin,
            input_actions::InputActionsPlugin,
            object_light::ObjectLightPlugin,
            (level::LevelPlugin, look::LookPlugin, import::ImportPlugin, models::ModelsPlugin, copies::CopiesPlugin, particles::ParticlesPlugin, cctv::CctvPlugin, volume::VolumePlugin),
            console::ConsolePlugin,
        ))
        .add_plugins((sound::SoundPlugin::default(), widget::WidgetPlugin));
        // A game started on its own opens its start level (the editor opens
        // its own: the last one, or the project's editor start level).
        if self.start_mode == EngineMode::Playing {
            app.insert_resource(PlayingOnItsOwn);
            app.add_systems(Startup, level::open_start_level);
            // Now: play starts, and reads them, before any startup system runs.
            let args: Vec<String> = std::env::args().collect();
            standalone::read_data_instead(&args, &mut app.world_mut().resource_mut::<actor::DataAssets>());
        }
    }
}

/// Absolute path of the `assets/` folder: the [open project's](project::open_project),
/// else resolved the same way Bevy's asset server does (`BEVY_ASSET_ROOT`, else
/// `CARGO_MANIFEST_DIR`, else the exe dir: a finished game's, beside its exe).
pub fn asset_root() -> std::path::PathBuf {
    if let Some(project) = project::opened_project() {
        return project.join(ASSET_DIR);
    }
    std::env::var_os("BEVY_ASSET_ROOT")
        .or_else(|| std::env::var_os("CARGO_MANIFEST_DIR"))
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        })
        .unwrap_or_default()
        .join(ASSET_DIR)
}

/// Bevy's default plugins configured for the PS2 look (nearest filtering)
/// and the game's `assets/` folder ([`asset_root`]).
pub fn default_plugins(title: &str) -> PluginGroupBuilder {
    DefaultPlugins
        .build()
        .disable::<bevy::audio::AudioPlugin>() // see `sound`
        .disable::<bevy::gltf::GltfPlugin>()
        .add(models::ModelLoaderPlugin)
        .set(ImagePlugin {
            // Textures repeat, so walls and floors can tile them.
            default_sampler: ImageSamplerDescriptor {
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                ..ImageSamplerDescriptor::nearest()
            },
        })
        .set(asset_plugin())
        // Not Bevy's warning, in builds with debug checks only, "Too many
        // textures in mesh pipeline view layout": it counts more than 10, for
        // WebGL's and WebGPU's sake, which allow 16 in all. With what ambient
        // occlusion reads there are 11, on graphics cards that can have arrays
        // of textures (one is for Bevy's decals, only there), which allow far
        // more. Hides any other warning from that file too: recheck on
        // upgrading Bevy.
        .set(bevy::log::LogPlugin {
            filter: format!("{},bevy_pbr::render::mesh_view_bindings=error", bevy::log::DEFAULT_FILTER),
            // Each system's time, for a hitch's log line (`frame_timing`),
            // every line kept for the Console (`console::log`), and the last ones
            // for a crash report (`crash`).
            custom_layer: log_layers,
            ..default()
        })
        .set(window_plugin(title))
        .set(bevy::render::RenderPlugin {
            // Edges drawn as lines: `DrawMode::Wireframe`.
            render_creation: bevy::render::settings::WgpuSettings {
                features: bevy::render::settings::WgpuFeatures::POLYGON_MODE_LINE,
                ..default()
            }
            .into(),
            // Nothing missing from a picture as its pipeline is still compiled.
            synchronous_pipeline_compilation: settings::draws_all_at_once(&std::env::args().collect::<Vec<_>>()),
            ..default()
        })
        .add(bevy::pbr::wireframe::WireframePlugin::default())
}

/// The engine's own layers of the log: [`frame_timing::system_times_layer`],
/// [`console::log::log_layer`] and [`crash::log_layer`].
fn log_layers(app: &mut App) -> Option<bevy::log::BoxedLayer> {
    let layers: Vec<bevy::log::BoxedLayer> =
        [frame_timing::system_times_layer(app), console::log::log_layer(app), crash::log_layer(app)].into_iter().flatten().collect();
    Some(Box::new(layers))
}

/// Assets from the game's `assets/` folder ([`asset_root`]), its files not
/// watched: a game doesn't see its files change. The editor watches them (hot reload:
/// a shader saved is drawn again at once), as Unreal recompiles shaders in
/// its editor, not in a packaged game.
pub fn asset_plugin() -> AssetPlugin {
    // An open project's is given whole, which Bevy takes as it is.
    let folder = match project::opened_project() {
        Some(_) => asset_root().to_string_lossy().into_owned(),
        None => ASSET_DIR.to_string(),
    };
    AssetPlugin { file_path: folder, watch_for_changes_override: Some(false), ..default() }
}

/// The window, made before anything knows the monitor's scale: 1600 by 900
/// points, or `--window`'s size. [`settings::SettingsPlugin`] then sets it to
/// `--window`'s size in real pixels (Unreal's `-ResX -ResY`), and a standalone
/// game's to the player's settings.
///
/// Hidden, without the focus, when the run is
/// [unattended](settings::is_unattended): a window without the focus can't take
/// the mouse either. Shown but still without the focus with `--show-window`
/// ([`settings::shows_window`]).
pub fn window_plugin(title: &str) -> WindowPlugin {
    let shown = !settings::is_unattended();
    let args: Vec<String> = std::env::args().collect();
    let visible = shown || settings::shows_window(&args);
    let size = settings::window_size_arg(&args).map_or(Vec2::new(1600.0, 900.0), |size| size.as_vec2());
    WindowPlugin {
        primary_window: Some(Window {
            title: title.to_string(),
            resolution: size.into(),
            visible,
            focused: shown,
            ..default()
        }),
        ..default()
    }
}

pub mod prelude {
    pub use crate::actor::{
        Actor, ActorAppExt, ActorContext, ActorData, ActorRegistry, AnyObject, AssetKind, AttachRule, AttachRules, Bounds, ClassFields, DataAppExt, DataAsset,
        AnyRow, DataRef, EventCall, EventList, FieldInfo, Fields, GameData, Hearing, Hit, Noise, ObjectRef, Routine, RoutineHandle, RowRef, Subtitle, TimerHandle, Unit,
    };
    pub use crate::actor::cpp::{CppActor, CppAppExt};
    pub use crate::character::{Character, Pawn};
    pub use crate::nav::{MoveEnd, MoveResult, MoveStatus};
    pub use crate::anim::{
        sequence::{ActiveSequence, AnimationKey, CameraCut, EventKey, Interp, Sequence, SoundKey, SubtitleKey, TransformKey, TransformTrack},
        AnimatedModel, AnimationLibrary, PlayAnimation, SkeletonBakeJob,
    };
    pub use crate::cctv::{CameraFeed, SecurityCamera};
    pub use crate::copies::{CopyChoices, CopySettings, HideBeyond, HideDistance, ModelCopies, ModelCopy};
    pub use crate::widget::{Align, Anchor, PlacedWidget, WidgetType};
    pub use crate::bake::{BakeLightingRequest, BakeReport, BakeSettings, StaticGeometry};
    pub use crate::demo::{demo_level, spawn_demo_level, DemoPlugin};
    pub use crate::look::{Look, SwayProblem, TextureLayer, TextureLayers};
    pub use crate::prefab::{Prefab, PREFAB_EXTENSION};
    pub use crate::level::{
        Folder, HiddenInEditor, HiddenInGame, LevelFolders, ListOrder, Locked, NoCollision,
        level_path, spawn_object, CurrentLevel, Level, LevelCommand, LevelObject, LevelObjectData,
        ObjectKind, Shape, LEVEL_EXTENSION,
    };
    pub use crate::particles::{ParticleSpawnOptions, Particles};
    pub use crate::physics::PhysicsProp;
    pub use crate::input_actions::{InputKey, MouseAxis};
    pub use crate::player::{InputMode, PlayerCamera, PlayerController, PlayerViewArm};
    pub use crate::render::{
        nos_camera, KeepStandardMaterial, EDITOR_LAYER, LightMobility, NosCamera, NosEnvironment, NosMaterial,
        LightHidden, NosPointLight, NosPresentPlugin, NosRenderSettings, NosRenderTarget, NosScreenCamera, NosSpotLight,
    };
    pub use crate::render::draw_mode::{DrawMode, ShowFlag, ShowFlags};
    pub use crate::render::lighting::{ActiveLightingMethod, LightingMethod, LightingMethodOverride};
    pub use crate::render::picture::{EffectQuality, Picture, PictureSetting, PictureSettings};
    pub use crate::render::post_process_volume::PostProcessVolume;
    pub use crate::render::screen_effect::{ScreenEffect, ScreenEffects};
    pub use crate::render::sky::{Clouds, Sky};
    pub use crate::render::wind::{Sway, Wind};
    pub use crate::shadows::{BlobShadow, BlobShadowDecal, Effect};
    pub use crate::settings::WindowMode;
    pub use crate::sound::{
        zone::SoundZone, Attenuation, FalloffCurve, Footsteps, SoundPlace, SoundShape, SoundSource,
    };
    pub use crate::video::{VideoScreen, VideoSource};
    pub use crate::collision::{CollisionFilter, CollisionResponse, ObjectCollision};
    pub use crate::volume::{CollisionVolume, VolumeShape};
    pub use crate::{asset_root, default_plugins, EngineMode, NosEnginePlugin, ASSET_DIR};
}

#[cfg(test)]
mod tests {
    use super::*;
    use physics::material::{SurfaceTypes, SURFACE_TYPES_FILE};

    /// As the game opens, its surface types are read from the file beside its `project.ron`
    /// (none without one); what was put in before is kept.
    #[test]
    fn the_surface_types_are_read_as_the_project_opens() {
        let dir = std::env::temp_dir().join(format!("nos_project_files_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        read_project_files(&mut app, &dir);
        assert_eq!(app.world().get_resource::<SurfaceTypes>(), Some(&SurfaceTypes::default()), "no file: none but Default");
        assert!(app.world().contains_resource::<project::ProjectSettings>());

        let listed = SurfaceTypes { names: vec!["Wood".into(), "Tile".into()] };
        listed.save(&dir.join(SURFACE_TYPES_FILE)).unwrap();
        let mut app = App::new();
        read_project_files(&mut app, &dir);
        assert_eq!(app.world().get_resource::<SurfaceTypes>(), Some(&listed));

        let mut app = App::new();
        let before = SurfaceTypes { names: vec!["Metal".into()] };
        app.insert_resource(before.clone());
        read_project_files(&mut app, &dir);
        assert_eq!(app.world().get_resource::<SurfaceTypes>(), Some(&before), "kept");
        let _ = std::fs::remove_dir_all(dir);
    }
}
