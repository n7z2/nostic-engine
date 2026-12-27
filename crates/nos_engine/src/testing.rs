//! Run levels and actors without a window, for `#[test]`s of game code.

use std::time::Duration;

use bevy::{
    app::Plugins,
    input::{
        keyboard::{Key, KeyboardInput},
        ButtonState, InputPlugin,
    },
    prelude::*,
    render::view::{update_frusta, VisibilityPlugin, VisibilitySystems},
    state::app::StatesPlugin,
    time::TimeUpdateStrategy,
    window::CursorMoved,
};

use crate::{
    actor::ActorPlugin,
    character::CharacterPlugin,
    detached_view::DetachedViewPlugin,
    game_window::GameWindowPlugin,
    level::{LevelObjectData, ObjectKind, Shape},
    nav::NavPlugin,
    pause::PausePlugin,
    physics::PhysicsPlugin,
    input_actions::InputActionsPlugin,
    player::{PlayerCamera, PlayerPlugin},
    sound::SoundPlugin,
    render::{NosEnvironment, NosMaterial},
    EngineMode,
};

/// An empty level in Play mode, with physics, characters and actors, where
/// every `update` is exactly one frame at `fps`.
pub fn test_app(fps: f64) -> App {
    test_app_with(fps, |_: &mut App| {})
}

/// [`test_app`] with extra plugins, such as your game's.
pub fn test_app_with<M>(fps: f64, plugins: impl Plugins<M>) -> App {
    // As a game's: the open project's files, not watched.
    test_app_of(App::new(), crate::asset_plugin(), fps, plugins)
}

/// [`test_app_with`] whose files count as watched, as the editor's
/// ([`AssetServer::watching_for_changes`]): what only the editor does with a changed
/// file runs. (Bevy's own watcher, there when built with the editor, isn't started.)
#[cfg(test)]
pub(crate) fn test_app_watched<M>(fps: f64, plugins: impl Plugins<M>) -> App {
    use bevy::asset::io::{AssetSourceBuilder, AssetSourceId};
    let assets = AssetPlugin { watch_for_changes_override: Some(true), ..crate::asset_plugin() };
    let mut app = App::new();
    app.register_asset_source(AssetSourceId::Default, AssetSourceBuilder::platform_default(&assets.file_path, None).with_watcher(|_| None));
    test_app_of(app, assets, fps, plugins)
}

pub(crate) fn test_app_of<M>(mut app: App, assets: AssetPlugin, fps: f64, plugins: impl Plugins<M>) -> App {
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        assets,
        StatesPlugin,
        InputPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<Scene>()
    .init_asset::<NosMaterial>()
    .init_resource::<NosEnvironment>()
    .add_event::<CursorMoved>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / fps)))
    .insert_state(EngineMode::Playing)
    // What Bevy's renderer would draw (`rendering().was_drawn`), without a GPU:
    // its visibility check, and each camera's view from its projection.
    .add_plugins(VisibilityPlugin)
    .add_systems(
        PostUpdate,
        update_frusta.in_set(VisibilitySystems::UpdateFrusta).after(TransformSystem::TransformPropagate),
    )
    .add_plugins((ActorPlugin, PausePlugin, DetachedViewPlugin, GameWindowPlugin, PhysicsPlugin, CharacterPlugin, NavPlugin, PlayerPlugin, InputActionsPlugin))
    .add_plugins(crate::world_rules::WorldRulesPlugin)
    .add_plugins(SoundPlugin { silent: true })
    .add_plugins(crate::console::ConsolePlugin)
    .add_plugins(plugins);
    app.finish();
    app.cleanup();
    app
}

/// A player camera like the game's (60 degrees across, square), which the
/// test app really culls with, so `rendering().was_drawn` works in tests. The
/// player's view moves it, as in the game.
pub fn player_camera() -> impl Bundle {
    let lens = PerspectiveProjection { fov: 60f32.to_radians(), near: 0.1, far: 500.0, ..default() };
    (Name::new("Player Camera"), PlayerCamera, Camera3d::default(), Projection::from(lens))
}

/// A 40 m floor at height 0.
pub fn floor() -> LevelObjectData {
    solid(Shape::Plane { size: [40.0; 2], subdivisions: 9 }, Transform::IDENTITY)
}

/// A plain solid shape.
pub fn solid(shape: Shape, transform: Transform) -> LevelObjectData {
    let kind = ObjectKind::Primitive {
        shape,
        color: [1.0; 4],
        texture: None,
        vertex_color_is_lighting: true,
        glow: false,
        glow_brightness: 1.0,
    };
    LevelObjectData::new("Solid", transform, kind)
}

/// Bevy's full-screen vertex shader's module as screen effects import it
/// (`FullscreenVertexOutput`), for [`screen_effect_app`]: what it gives the
/// fragment shader is the same.
const FULLSCREEN_STAND_IN: &str = "
    #define_import_path bevy_core_pipeline::fullscreen_vertex_shader
    struct FullscreenVertexOutput {
        @builtin(position) position: vec4<f32>,
        @location(0) uv: vec2<f32>,
    };
";

/// An app that loads and checks screen effects' shaders as the engine does
/// (`EffectShaders`, `check_effect_shader`), without a GPU: with the engine's
/// `nos::screen_effect` and Bevy's full-screen vertex shader module to import.
/// Files come from the game's `assets/` ([`asset_root`](crate::asset_root)) and
/// aren't watched.
pub fn screen_effect_app() -> App {
    screen_effect_app_with(crate::asset_plugin())
}

/// [`screen_effect_app`] with files from where `assets` says, watched if it
/// says so.
pub fn screen_effect_app_with(assets: AssetPlugin) -> App {
    use bevy::core_pipeline::fullscreen_vertex_shader::FULLSCREEN_SHADER_HANDLE;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, assets))
        .init_asset::<Shader>()
        .init_asset_loader::<bevy::render::render_resource::ShaderLoader>()
        .add_plugins(crate::render::screen_effect::ScreenEffectPlugin);
    let fullscreen = Shader::from_wgsl(FULLSCREEN_STAND_IN, "fullscreen_vertex_shader.wgsl");
    app.world_mut().resource_mut::<Assets<Shader>>().insert(FULLSCREEN_SHADER_HANDLE.id(), fullscreen);
    app
}

/// Runs for this long, for an app made with 60 fps.
pub fn run(app: &mut App, seconds: f32) {
    for _ in 0..(seconds * 60.0) as u32 {
        app.update();
    }
}

/// Frames go on until the level's light is baked: counted down to and baked
/// in the background ([`crate::bake::BakeStatus`]), for at most a minute.
pub fn until_baked(app: &mut App) {
    let start = std::time::Instant::now();
    app.update();
    let busy = |app: &mut App| app.world_mut().run_system_cached(|status: crate::bake::BakeStatus| status.is_busy());
    while busy(app).unwrap_or(false) {
        assert!(start.elapsed() < crate::bake::LIGHT_WAIT, "the light was never baked");
        std::thread::sleep(Duration::from_millis(1));
        app.update();
    }
}

/// Frames go on until the open level's files are read and its play has begun (in the
/// frame that read the last, [`crate::level::opening::LevelLoading`]): at most its
/// 10 s, as frames count them.
/// A test app can't read models, so a level with some waits all of it.
pub fn until_loaded(app: &mut App) {
    let loading = |app: &App| app.world().get_resource::<crate::level::opening::LevelLoading>().is_some_and(|l| l.is_loading());
    let most = ((crate::level::opening::MAX_LOADING_SECONDS + 1.0) * 60.0) as u32;
    for _ in 0..most {
        if !loading(app) {
            break;
        }
        app.update();
    }
    assert!(!loading(app), "the level was never read");
}

/// Presses Stop.
pub fn stop(app: &mut App) {
    app.world_mut()
        .resource_mut::<NextState<EngineMode>>()
        .set(EngineMode::Editing);
    app.update();
}

/// Presses or releases a key.
pub fn key(app: &mut App, key_code: KeyCode, state: ButtonState) {
    app.world_mut().send_event(KeyboardInput {
        key_code,
        logical_key: Key::Dead(None),
        state,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
}

/// Opens every sound file in `dir` and its folders, and panics at the first one
/// that can't be played or is under 0.05 s. Gives back how many there were.
/// For a game's tests: `check_sounds(&asset_root().join("Sounds"))`.
pub fn check_sounds(dir: &std::path::Path) -> usize {
    let mut count = 0;
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            count += check_sounds(&path);
        } else if crate::sound::is_sound_file(&path.to_string_lossy()) {
            let data = kira::sound::static_sound::StaticSoundData::from_file(&path);
            let data = data.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(data.duration().as_secs_f32() > 0.05, "{}", path.display());
            count += 1;
        }
    }
    count
}
