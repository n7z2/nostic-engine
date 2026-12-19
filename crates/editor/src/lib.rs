//! Unreal-style editor for nos_engine.
//!
//! The engine's own editor (`main.rs`, [`start`]) opens any project, like
//! `UnrealEditor.exe Game.uproject`: `cargo run --bin editor -- --project my_game`.
//! Without one it has no game classes, and is on `crates/editor/assets/`. A game
//! with classes in Rust makes an editor of its own with them:
//!
//! ```ignore
//! fn main() { editor::run(my_game::GamePlugin) }
//! ```
//!
//! Layout, as Unreal's (`layout`): menu bar (`menu`), main toolbar (`toolbar`), then
//! tabs that dock, float and close: Viewport 1 (the real game image, with its
//! toolbar: `viewport`) · Outliner (top right) · Details and World Settings
//! (below it) · Content Browser and Sequencer (under the viewport); the status
//! bar along the bottom (`status_bar`) and toasts above its right end (`toast`). A game's widgets are made by its code
//! (`widgets.create_on_screen`...), as UMG widgets built in C++.

mod array_field;
mod asset_picker;
mod autosave;
mod build_cpp;
mod camera;
mod colour_picker;
mod content;
mod cpp_classes;
mod data_assets;
mod add;
mod detach;
mod details;
mod details_view;
mod gizmo;
mod history;
mod keep;
mod layout;
mod live_move;
mod menu;
mod new_window;
mod number_field;
mod object_picker;
mod outliner;
mod own_program;
mod play_pause;
mod preferences;
mod project_collision;
mod project_input;
mod project_rendering;
mod project_settings;
mod project_sound;
mod property_menu;
mod references;
mod screenshot;
mod selection;
mod shortcuts;
mod sound_ui;
mod start_here;
mod status_bar;
mod theme;
mod thumbs;
mod toast;
mod toolbar;
mod ui;
mod viewport;

use bevy::{app::Plugins, prelude::*};
use bevy_egui::{EguiContextPass, EguiContexts, EguiPlugin};
use nos_engine::{prelude::*, window_plugin};

use camera::{EditorCamera, EditorCameraPose, SavedEditorCamera};
use ui::{EditorHidden, EditorState, ViewportTexture};

/// The project's settings and the editor's screen settings from them.
fn editor_settings() -> nos_engine::settings::UserSettings {
    let project = nos_engine::project::ProjectSettings::load(&nos_engine::project::ProjectSettings::file());
    nos_engine::settings::UserSettings::for_editor(&project)
}

/// The game's `assets/`, watched: a file saved while the editor runs is
/// loaded again, so a screen effect's shader is checked and drawn again at
/// once (Unreal recompiles a material the same way, in the editor only).
fn editor_asset_plugin() -> AssetPlugin {
    AssetPlugin { watch_for_changes_override: Some(true), ..nos_engine::asset_plugin() }
}

/// The engine's own editor, as its exe runs it: opens the project the command
/// line names (`--project folder`, [`nos_engine::project::open_project_in_args`])
/// with its C++, or no game without one. A project that can't be opened is
/// said, and nothing opens. Gives the program's exit code.
pub fn start() -> std::process::ExitCode {
    if let Err(why) = nos_engine::project::open_project_in_args(&screenshot::args()) {
        eprintln!("{}: {why}", status_bar::EDITOR_TITLE);
        return std::process::ExitCode::FAILURE;
    }
    run(nos_engine::actor::cpp::ProjectCppPlugin);
    std::process::ExitCode::SUCCESS
}

/// Opens the editor with `game`: the game's plugins (its actor classes), or `()`.
/// Assets come from the open project's `assets/`, else from the crate being run's.
pub fn run<M>(game: impl Plugins<M>) {
    App::new()
        .add_plugins(default_plugins(status_bar::EDITOR_TITLE).set(WindowPlugin {
            // `ui::leave_level` asks about unsaved work first.
            close_when_requested: false,
            ..window_plugin(status_bar::EDITOR_TITLE)
        }).set(editor_asset_plugin()))
        .add_plugins(EguiPlugin {
            enable_multipass_for_primary_context: true,
        })
        // The editor's own screen settings: the project's, never a player's file
        // (Unreal keeps the editor's apart too); Play's changes go at Stop.
        .insert_resource(editor_settings())
        .add_plugins((NosEnginePlugin::default(), DemoPlugin, screenshot::ScreenshotPlugin, history::HistoryPlugin, autosave::AutosavePlugin, thumbs::ThumbnailPlugin))
        // Light is baked while the editor goes on (a game waits for it).
        .insert_resource(nos_engine::bake::BakeSettings { in_background: true, ..default() })
        .add_plugins(game)
        .init_resource::<EditorState>()
        .insert_resource(colour_picker::SavedColours::load())
        // The user's own, as Unreal's per-user editor settings.
        .insert_resource(details_view::DetailsViewOptions::load())
        // Each person's Preferences (Unreal's Editor Preferences), in `.editor/`.
        .insert_resource(preferences::Preferences::load())
        .insert_resource(new_window::KeptWindow::load())
        .init_resource::<colour_picker::ColourSample>()
        .init_resource::<colour_picker::PickedNow>()
        // The user's own layout (Unreal's EditorLayout.ini), not the project's.
        .insert_resource(layout::startup_layout())
        .init_resource::<theme::ThemeReady>()
        .init_resource::<EditorCameraPose>()
        .init_resource::<SavedEditorCamera>()
        .init_resource::<viewport::ShownView>()
        .init_resource::<gizmo::GizmoSettings>()
        .init_gizmo_group::<gizmo::LightShapes>()
        .init_gizmo_group::<viewport::GridLines>()
        .add_systems(Startup, (setup_editor, (viewport::setup_grid, gizmo::setup_light_shapes).chain(), viewport::load_settings))
        .add_systems(Update, (ui::remember_last_level, ui::leave_level, content::look_for_new_files))
        .add_systems(Update, (toast::report_work, toast::report_game_code, status_bar::update_window_title, colour_picker::save_colours, details_view::save_options))
        // Hot Reload: the game's C++ watched, what each reload did said and kept in the undo history.
        .add_event::<nos_engine::actor::cpp::CppHotReloadReport>()
        .add_systems(Startup, toast::watch_game_code)
        // After the reload (Update), before the history looks again (PreUpdate).
        .add_systems(Update, toast::report_hot_reload)
        // Build C++: the build followed, and as the editor starts, asked about;
        // whether the game has C++, and its code editor looked for off the UI's thread.
        .add_systems(Update, (build_cpp::follow_build, build_cpp::ask_to_build, build_cpp::note_project_cpp))
        .add_systems(Startup, build_cpp::find_code_editor_soon)
        .add_systems(PostUpdate, history::follow_hot_reload)
        .add_systems(Update, (viewport::save_settings, viewport::apply_draw_settings.before(nos_engine::render::lighting::ChooseLightingMethod), viewport::fit_picture, layout::save_layout))
        .add_systems(Update, (preferences::save_preferences, preferences::apply_interface))
        // Project Settings' Screen rows and Render Scale used at once.
        .add_systems(Update, project_rendering::follow_project_screen.before(viewport::fit_picture).run_if(in_state(EngineMode::Editing)))
        .add_systems(
            EguiContextPass,
            (
                theme::apply_theme,
                (
                    ui::ui_menu_bar,
                    // Before the panels, so a colour picked shows in its row at once.
                    colour_picker::ui_colour_picker,
                    layout::ui_dock,
                    toast::ui_toasts,
                    ui::ui_unsaved,
                    build_cpp::ui_build_question,
                    cpp_classes::ui_new_cpp_class,
                    autosave::ui_recover,
                    object_picker::end_eyedropper,
                    colour_picker::end_colour_picker,
                    array_field::end_array_menus,
                    menu::note_open_menus,
                )
                    .chain()
                    .run_if(theme::ready),
            )
                .chain(),
        )
        .add_systems(
            Update,
            (
                (
                    viewport::viewport_shortcuts,
                    viewport::wheel_in_view,
                    viewport::apply_view,
                    camera::editor_fly_camera,
                )
                    .chain(),
                camera::editor_shortcuts,
                gizmo::gizmo_hotkeys,
                viewport::draw_grid,
                gizmo::process_viewport_pick,
                gizmo::process_viewport_box,
                gizmo::draw_selection_bounds,
                (gizmo::draw_lights, gizmo::draw_markers, gizmo::draw_volumes),
                sound_ui::draw_sounds,
                menu::menu_shortcuts,
            )
                // While editing, and playing with the view detached from the player.
                .run_if(detach::view_is_the_editors),
        )
        .add_systems(Update, (gizmo::drop_to_floor, content::place_assets).run_if(in_state(EngineMode::Editing)))
        .add_plugins((camera::play_in_editor_keys, play_pause::build, detach::build, details::build, keep::build, live_move::build, start_here::build, own_program::build, new_window::build, data_assets::build))
        .add_systems(OnEnter(EngineMode::Playing), (camera::save_editor_camera, viewport::game_projection, ui::close_save_as))
        .add_systems(OnExit(EngineMode::Playing), (camera::restore_editor_camera, viewport::after_play))
        .run();
}

fn setup_editor(
    mut commands: Commands,
    target: Res<NosRenderTarget>,
    env: Res<NosEnvironment>,
    mut contexts: EguiContexts,
    mut levels: EventWriter<LevelCommand>,
    project: Res<nos_engine::project::ProjectSettings>,
    preferences: Res<preferences::Preferences>,
) {
    // Window camera: clears the window; egui draws on top of it.
    commands.spawn((Name::new("Editor UI Camera"), Camera2d, EditorHidden));

    // The game camera, rendering into the low-res target shown in the viewport.
    let args: Vec<String> = std::env::args().collect();
    let value_after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    // `--camera x,y,z,turn,tilt`, in metres and degrees.
    let place: Option<Vec<f32>> =
        value_after("--camera").and_then(|v| v.split(',').map(|n| n.trim().parse().ok()).collect());
    let transform = match place.as_deref() {
        Some(&[x, y, z, turn, tilt]) => Transform::from_xyz(x, y, z)
            .with_rotation(Quat::from_euler(EulerRot::YXZ, turn.to_radians(), tilt.to_radians(), 0.0)),
        _ => Transform::from_xyz(0.0, 6.0, 16.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
    };
    commands.spawn((
        Name::new("Editor Camera"),
        nos_camera(&target, &env),
        EditorCamera::from_transform(&transform),
        PlayerCamera,
        EditorHidden,
        transform,
    ));

    // The viewport shows the screen: the 3D picture, and the game's screen
    // widgets over it at the viewport's own size.
    let texture = contexts.add_image(target.screen.clone_weak());
    commands.insert_resource(ViewportTexture(texture));

    // Open `--level <file>`, else the level Preferences > Startup chooses:
    // the one from last session or the project's editor start level (Project
    // Settings > Levels), the other if it isn't there; else the first one in
    // `assets/levels/`, else an empty one.
    let from_args = value_after("--level").map(std::path::PathBuf::from);
    let first = || ui::level_files().into_iter().next();
    let from_project = project.editor_start_level().filter(|path| path.exists());
    let chosen = || preferences.startup_level.choose(ui::last_level(), from_project);
    match from_args.or_else(chosen).or_else(first) {
        Some(path) => levels.write(LevelCommand::Load(path)),
        None => levels.write(LevelCommand::Replace(Level::empty("Untitled"))),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::actor::{DataAssets, DataPlugin};
    use nos_engine::render::screen_effect::{EffectShaders, ScreenEffect, ScreenEffects};
    use std::time::{Duration, Instant};

    /// A screen effect's shader whose `Settings` has one setting, `name`.
    fn source(name: &str) -> String {
        format!(
            "#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput\n\
             #import nos::screen_effect::screen_colour\n\
             struct Settings {{ {name}: f32 }}\n\
             @group(0) @binding(3) var<uniform> settings: Settings;\n\
             @fragment\n\
             fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {{\n return screen_colour(in.uv) * settings.{name};\n}}\n"
        )
    }

    /// Runs `app` until `done`, for up to 20 s (the file watcher waits a
    /// moment for a file to be written whole).
    fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(app) {
            let problem = app.world().resource::<EffectShaders>().problem("Shaders/Test.wgsl").map(str::to_owned);
            assert!(start.elapsed() < Duration::from_secs(20), "{what}: not seen in 20 s ({problem:?})");
            app.update();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Hot reload: with the editor's asset settings, a shader saved on disk
    /// while it runs is checked and drawn again without restarting (Bevy's
    /// file watcher, on Windows); a game doesn't watch its files.
    #[test]
    fn a_shader_saved_while_the_editor_runs_is_read_again() {
        assert_eq!(nos_engine::asset_plugin().watch_for_changes_override, Some(false), "a game doesn't watch");
        let dir = std::env::temp_dir().join(format!("editor_hot_reload_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Shaders")).unwrap();
        std::fs::write(dir.join("Shaders/Test.wgsl"), source("amount")).unwrap();
        let assets = AssetPlugin { file_path: dir.to_string_lossy().into_owned(), ..editor_asset_plugin() };
        let mut app = nos_engine::testing::screen_effect_app_with(assets);
        let effect = ScreenEffect { shader: "Shaders/Test.wgsl".into(), ..default() };
        app.world_mut().spawn((Camera3d::default(), ScreenEffects(vec![effect])));
        let has = |name: &'static str| {
            move |app: &App| app.world().resource::<EffectShaders>().settings("Shaders/Test.wgsl").is_some_and(|s| s.get(name).is_some())
        };
        until(&mut app, "loaded", has("amount"));
        // Saved with another setting.
        std::fs::write(dir.join("Shaders/Test.wgsl"), source("grain")).unwrap();
        until(&mut app, "saved", has("grain"));
        // Saved with a mistake: said, the last one that worked kept.
        std::fs::write(dir.join("Shaders/Test.wgsl"), source("grain").replace("settings.grain;", "settings.grain")).unwrap();
        until(&mut app, "a mistake", |app| app.world().resource::<EffectShaders>().problem("Shaders/Test.wgsl").is_some());
        assert!(has("grain")(&app));
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[derive(Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Item {
        name: String,
    }
    impl GameData for Item {}

    /// A data asset saved while playing in the editor is read again at once.
    #[test]
    fn a_data_asset_saved_while_playing_is_read_again() {
        let dir = std::env::temp_dir().join(format!("editor_data_reload_{}", std::process::id()));
        let file = dir.join("Items/Old Tape.data.ron");
        let save = |name: &str| {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, format!(r#"(kind: "Item", fields: {{"name": "{name}"}})"#)).unwrap();
        };
        save("Tape");
        let assets = AssetPlugin { file_path: dir.to_string_lossy().into_owned(), ..editor_asset_plugin() };
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, assets, bevy::state::app::StatesPlugin))
            .insert_state(EngineMode::Playing)
            .add_plugins(DataPlugin)
            .add_data::<Item>();
        app.world_mut().resource_mut::<DataAssets>().read_from(&dir);
        app.update();
        let name = |app: &App| {
            let data = app.world().resource::<DataAssets>().get::<Item>("Items/Old Tape.data.ron");
            data.map(|item| item.name.clone()).unwrap_or_default()
        };
        assert_eq!(name(&app), "Tape");
        let start = Instant::now();
        // Saved once Bevy watches it, so after its own first read.
        while start.elapsed() < Duration::from_millis(300) {
            app.update();
            std::thread::sleep(Duration::from_millis(20));
        }
        save("Video Tape");
        while name(&app) != "Video Tape" {
            assert!(start.elapsed() < Duration::from_secs(20), "not seen in 20 s");
            app.update();
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
