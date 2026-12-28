//! Unreal-style editor for nos_engine.
//!
//! The engine's own editor (`main.rs`, [`run`] with no game code) opens any project,
//! like `UnrealEditor.exe Game.uproject`: `cargo run --bin editor -- --project my_game`.
//! Without one it has no game, and is on `crates/editor/assets/`. A game with Rust
//! code builds an editor of its own with it, beside its own game program (Unreal: a
//! game's Editor target), and opens its project with `--project` all the same:
//!
//! ```ignore
//! fn main() -> std::process::ExitCode { editor::run(my_game::MyGamePlugin, "my_game") }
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
mod console_tab;
mod profiler_tab;
mod content;
mod cpp_classes;
mod data_assets;
mod add;
mod detach;
mod details;
mod details_view;
mod gizmo;
mod history;
mod import;
mod import_settings;
mod model_tab;
mod keep;
mod layout;
mod live_move;
mod map_field;
mod material_blocks;
mod material_tab;
mod menu;
mod messages_tab;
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
mod project_navigation;
mod project_settings;
mod project_sound;
mod property_menu;
mod references;
mod screenshot;
mod selection;
mod shortcuts;
mod sound_tab;
mod sound_ui;
mod start_here;
mod states_tab;
mod status_bar;
mod texture_tab;
mod theme;
mod thumbs;
mod timeline;
mod timeline_view;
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

/// Where the game saves in the editor's Play: a folder of its own beside the
/// players' saves (`EditorSaveGames`), so testing never touches them.
fn editor_save_folder() -> nos_engine::saves::SaveFolder {
    let project = nos_engine::project::ProjectSettings::load(&nos_engine::project::ProjectSettings::file());
    nos_engine::saves::SaveFolder::for_editor(&project, &std::env::args().collect::<Vec<_>>())
}

/// The game's `assets/`, watched: a file saved while the editor runs is
/// loaded again, so a screen effect's shader is checked and drawn again at
/// once (Unreal recompiles a material the same way, in the editor only).
/// Added to the app by [`watch_assets`] first.
fn editor_asset_plugin() -> AssetPlugin {
    AssetPlugin { watch_for_changes_override: Some(true), ..nos_engine::asset_plugin() }
}

/// Before Bevy's asset plugin is added: the assets in `folder` are watched by Bevy except
/// for models, textures, sounds and their settings, which Bevy would read while they're
/// still being written. The engine reads those again itself (`nos_engine::import::reimport`).
fn watch_assets(app: &mut App, folder: &str) {
    use bevy::asset::io::{file::FileWatcher, AssetSourceBuilder, AssetSourceEvent, AssetSourceId, AssetWatcher};
    use nos_engine::import::reimport::looks_after;
    let base = bevy::asset::io::file::FileAssetReader::get_base_path().join(folder);
    let source = AssetSourceBuilder::platform_default(folder, None).with_watcher(move |sender| {
        let (all, seen) = crossbeam_channel::unbounded();
        let watcher = FileWatcher::new(base.clone(), all, std::time::Duration::from_millis(300))
            .inspect_err(|why| warn!("{} isn't watched for changes: {why}", base.display()))
            .ok()?;
        // Ends with the watcher.
        std::thread::spawn(move || {
            for event in seen {
                let ours = match &event {
                    AssetSourceEvent::AddedAsset(path) | AssetSourceEvent::ModifiedAsset(path) | AssetSourceEvent::RemovedAsset(path) => looks_after(path),
                    AssetSourceEvent::RenamedAsset { new, .. } => looks_after(new),
                    _ => false,
                };
                if !ours && sender.send(event).is_err() {
                    return;
                }
            }
        });
        Some(Box::new(watcher) as Box<dyn AssetWatcher>)
    });
    app.register_asset_source(AssetSourceId::Default, source);
}

/// Opens the editor on the project the command line names (`--project folder`,
/// [`nos_engine::project::open_project_in_args`]), or no game without one, with
/// `game`: the game's own plugins, its components, resources and systems (`()` for
/// none), beside the project's C++. `game_program` is the name of the game program
/// built with it, beside this exe, that Play > In Its Own Program starts: the game's
/// own (its package's `src/main.rs`, `nos_game::run` with the same plugins), or
/// [`nos_engine::standalone::ENGINE_GAME_PROGRAM`]. A project that can't be opened
/// is said, and nothing opens. Assets come from the open project's `assets/`, else
/// from the crate being run's. Gives the program's exit code. Unreal: a game's
/// Editor target, the engine's editor with the game's modules in it.
pub fn run<M>(game: impl Plugins<M>, game_program: &str) -> std::process::ExitCode {
    if let Err(why) = nos_engine::project::open_project_in_args(&screenshot::args()) {
        eprintln!("{}: {why}", status_bar::EDITOR_TITLE);
        return std::process::ExitCode::FAILURE;
    }
    open(game, nos_engine::standalone::game_program(game_program));
    std::process::ExitCode::SUCCESS
}

/// The editor's app with `game`, whose game program is `game_program`, run until
/// it's closed.
fn open<M>(game: impl Plugins<M>, game_program: std::path::PathBuf) {
    let mut app = App::new();
    watch_assets(&mut app, &editor_asset_plugin().file_path);
    app.add_plugins(default_plugins(status_bar::EDITOR_TITLE).set(WindowPlugin {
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
        .insert_resource(editor_save_folder())
        .add_plugins((NosEnginePlugin::default(), DemoPlugin, screenshot::ScreenshotPlugin, history::HistoryPlugin, autosave::AutosavePlugin, thumbs::ThumbnailPlugin))
        // Light is baked while the editor goes on (a game waits for it).
        .insert_resource(nos_engine::bake::BakeSettings { in_background: true, ..default() })
        // The open level's navigation mesh kept up to date as it's edited (Show > Navigation).
        .init_resource::<nos_engine::nav::UpdateNavigationWhileEditing>()
        // The game's C++, until its classes are all in Rust (roadmap item 49).
        .add_plugins(nos_engine::actor::cpp::ProjectCppPlugin)
        .add_plugins(game)
        .insert_resource(own_program::GameProgram(game_program))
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
        .init_resource::<timeline_view::TimelineView>()
        .init_resource::<gizmo::GizmoSettings>()
        // The Console tab and the status bar's command line; the stats over the
        // viewport are the editor's to draw (`console_tab::draw_stats`).
        .insert_resource(console_tab::ConsoleView::from_args(&screenshot::args()))
        // The Profiler tab's (Window > Profiler).
        .insert_resource(profiler_tab::ProfilerView::from_args(&screenshot::args()))
        .insert_resource(nos_engine::console::ShownStats { on_screen: false, ..default() })
        .add_systems(Update, console_tab::show_fps_is_stats_fps)
        .init_gizmo_group::<gizmo::LightShapes>()
        .init_gizmo_group::<viewport::GridLines>()
        .add_systems(Startup, (setup_editor, (viewport::setup_grid, gizmo::setup_light_shapes).chain(), viewport::load_settings))
        .add_systems(Update, (ui::remember_last_level, ui::leave_level, content::look_for_new_files))
        .add_systems(Update, (toast::report_work, toast::report_lightmaps, toast::report_game_code, status_bar::update_window_title, colour_picker::save_colours, details_view::save_options))
        // Hot Reload: the game's C++ watched, what each reload did said and kept in the undo history.
        .add_event::<nos_engine::actor::cpp::CppHotReloadReport>()
        .add_systems(Startup, toast::watch_game_code)
        // After the reload (Update), before the history looks again (PreUpdate).
        .add_systems(Update, toast::report_hot_reload)
        // Build C++: the build followed, and as the editor starts, asked about;
        // whether the game has C++, and its code editor looked for off the UI's thread.
        .add_systems(Update, (build_cpp::follow_build, build_cpp::ask_to_build, build_cpp::note_project_cpp))
        // The level checked as it opens and as it's saved (Messages > Level).
        .add_systems(Update, (messages_tab::check_on_open_or_save, messages_tab::check_after_hot_reload))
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
                    import::ui_import,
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
                (gizmo::draw_lights, gizmo::draw_markers, gizmo::draw_volumes, gizmo::draw_navigation),
                sound_ui::draw_sounds,
                menu::menu_shortcuts,
            )
                // While editing, and playing with the view detached from the player.
                .run_if(detach::view_is_the_editors),
        )
        .add_systems(Update, (gizmo::drop_to_floor, content::place_assets).run_if(in_state(EngineMode::Editing)))
        // The viewport through the Timeline's camera cut, once the sequence and the camera have moved.
        .add_systems(
            Update,
            timeline_view::show_timeline_view
                .after(camera::editor_fly_camera)
                .after(nos_engine::anim::sequence::drive_active_sequence)
                .run_if(in_state(EngineMode::Editing)),
        )
        .add_plugins((camera::play_in_editor_keys, play_pause::build, detach::build, details::build, keep::build, live_move::build, start_here::build, own_program::build, new_window::build, data_assets::build, import::build))
        .add_systems(OnExit(EngineMode::Editing), timeline::as_play_starts.before(history::look_as_play_starts))
        .add_systems(OnEnter(EngineMode::Playing), (camera::save_editor_camera, viewport::game_projection, ui::close_save_as, layout::viewport_to_front))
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

    /// Models, textures and sounds aren't Bevy's to read as they change: it would while
    /// they're still being written.
    #[test]
    fn bevy_leaves_half_written_textures_alone() {
        let dir = std::env::temp_dir().join(format!("editor_half_written_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // One white pixel.
        let mut picture = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        picture.resize(54, 0);
        picture.extend([255, 255, 255, 0]);
        for name in ["wall.bmp", "note.txt"] {
            std::fs::write(dir.join(name), &picture).unwrap();
        }
        let assets = AssetPlugin { file_path: dir.to_string_lossy().into_owned(), ..editor_asset_plugin() };
        let mut app = App::new();
        watch_assets(&mut app, &assets.file_path);
        app.add_plugins((MinimalPlugins, assets)).init_asset::<Image>();
        app.register_asset_loader(bevy::image::ImageLoader::new(bevy::image::CompressedImageFormats::NONE));
        let server = app.world().resource::<AssetServer>().clone();
        let load = |name: &str| server.load_with_settings::<Image, bevy::image::ImageLoaderSettings>(name.to_owned(), |s| s.format = bevy::image::ImageFormatSetting::Format(bevy::image::ImageFormat::Bmp));
        let (_wall, _note) = (load("wall.bmp"), load("note.txt"));
        let mut failed = Vec::new();
        let mut go_on = |app: &mut App, seconds: f32| {
            let start = Instant::now();
            while start.elapsed().as_secs_f32() < seconds {
                app.update();
                let events = app.world_mut().resource_mut::<Events<bevy::asset::UntypedAssetLoadFailedEvent>>().drain().collect::<Vec<_>>();
                failed.extend(events.into_iter().map(|e| e.path.to_string()));
                std::thread::sleep(Duration::from_millis(20));
            }
            failed.clone()
        };
        assert!(go_on(&mut app, 0.5).is_empty(), "read at first");
        for name in ["wall.bmp", "note.txt"] {
            std::fs::write(dir.join(name), "half").unwrap();
        }
        let failed = go_on(&mut app, 3.0);
        assert!(failed.iter().all(|path| path == "note.txt") && !failed.is_empty(), "{failed:?}");
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
        watch_assets(&mut app, &assets.file_path);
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
