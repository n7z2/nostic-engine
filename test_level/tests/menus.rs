//! The Apartment's menus and saves: the main menu's level starting and continuing a
//! game through the loading screen, the pause menu, and a save bringing the player
//! back where they were (engine: `world.load_level`, `keep_across_levels`,
//! `is_loading_level`, `game` values, `saves`).

use std::path::PathBuf;

use super::*;
use nos_engine::{
    input_actions::InputActions,
    level::opening::LevelLoading,
    player::{InputMode, PlayerInput},
    saves::{read_save, write_save, GameValues, SaveFolder},
    widget::{WidgetEvent, WidgetPlugin, WidgetSays},
    EngineMode,
};

fn temp_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nos_apartment_menus_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The level `name` as the game opens it, with saves in `folder`.
fn open(name: &str, folder: &PathBuf, change: impl FnOnce(&mut Level)) -> App {
    let mut level = Level::load(&level_path(name)).unwrap();
    change(&mut level);
    // With materials drawn from their files: the files the loading screen waits for.
    let mut app = game_app((GamePlugin, WidgetPlugin, nos_engine::level::LevelPlugin, nos_engine::look::LookPlugin));
    app.init_asset::<bevy::gltf::Gltf>();
    app.world_mut().spawn(player_camera());
    app.insert_resource(SaveFolder(Some(folder.clone())));
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    // Opened from its file, as the editor and the game do.
    app.world_mut().resource_mut::<CurrentLevel>().path = Some(level_path(name));
    until_loaded(&mut app);
    run(&mut app, 0.2);
    app
}

/// Clicks the button called `name`, frame by frame, saying whether the loading screen
/// showed while a level was being read.
fn click_through_loading(app: &mut App, name: &str) -> bool {
    let (button, _) = element(app, name).unwrap_or_else(|| panic!("no {name}"));
    app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says: WidgetSays::Clicked, element: Some(button) });
    // It opens next frame, read in a few (its material files; a test can't read models).
    let (before, mut showed) = (app.world().resource::<CurrentLevel>().generation, false);
    for _ in 0..700 {
        app.update();
        let opened = app.world().resource::<CurrentLevel>().generation != before;
        let loading = app.world().resource::<LevelLoading>().is_loading();
        showed |= loading && element(app, "Loading").is_some_and(|(_, e)| e.visible);
        if opened && !loading {
            break;
        }
    }
    showed
}

fn click(app: &mut App, name: &str) {
    let (button, _) = element(app, name).unwrap_or_else(|| panic!("no {name}"));
    app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says: WidgetSays::Clicked, element: Some(button) });
    run(app, 0.1);
}

fn shown(app: &mut App, name: &str) -> bool {
    element(app, name).is_some_and(|(_, e)| e.visible)
}

fn level_name(app: &App) -> String {
    app.world().resource::<CurrentLevel>().name.clone()
}

fn values(app: &App) -> GameValues {
    app.world().resource::<GameValues>().clone()
}

/// The main menu over its camera's view: CONTINUE faded with no save, START a new game
/// (what an earlier one set cleared) in the Apartment through the loading screen, the
/// intro playing and remembered as seen; QUIT stops (here, the editor's Play).
#[test]
fn the_main_menu_starts_a_new_game_through_the_loading_screen() {
    let folder = temp_folder("start");
    let mut app = open("MainMenu", &folder, |_| {});
    for (named, words) in [("Title", "THE APARTMENT"), ("Start Text", "START"), ("Continue Text", "CONTINUE"), ("Open Options Text", "OPTIONS"), ("Quit Text", "QUIT")] {
        assert_eq!(text_of(&mut app, named), words);
    }
    let faded = element(&mut app, "Continue Text").unwrap().1;
    assert!(look_of(&faded).colour[0] < 0.6, "nothing to continue: faded");
    assert_eq!(app.world().resource::<PlayerInput>().mode, InputMode::Widgets, "the mouse for the menu");
    assert!(!app.world().resource::<InputActions>().has_context("ScreenOptions"), "the options open from OPTIONS here");

    app.world_mut().resource_mut::<GameValues>().set_flag("left over", true);
    assert!(click_through_loading(&mut app, "Start"), "the loading screen showed while the Apartment was read");
    run(&mut app, 0.6);
    assert_eq!(level_name(&app), "Apartment");
    assert!(!shown(&mut app, "Loading"), "gone once its play began");
    assert!(!values(&app).flag("left over"), "a new game");
    assert!(values(&app).flag("intro seen"), "the intro plays");
    assert_eq!(app.world().resource::<PlayerInput>().mode, InputMode::Game, "the game has the keys again");
    assert!(app.world().resource::<InputActions>().has_context("ScreenOptions"), "the project's contexts again");

    stop(&mut app);
    let back = app.world().resource::<CurrentLevel>().path.clone();
    assert_eq!(back, Some(level_path("MainMenu")), "Stop goes back to the level Play started in");
    let mut app = open("MainMenu", &folder, |_| {});
    click(&mut app, "Quit");
    app.update();
    assert_eq!(*app.world().resource::<State<EngineMode>>().get(), EngineMode::Editing, "QUIT stops Play");
    let _ = std::fs::remove_dir_all(&folder);
}

/// A save holds the level, where the player stands and what they carry; CONTINUE in
/// the main menu opens that level with the player there, carrying it, the intro not
/// again.
#[test]
fn continue_brings_the_player_back_where_they_saved() {
    let folder = temp_folder("continue");
    // Saved by the Apartment's Save Slot, told by a zone where the player stands.
    let at = Vec3::new(-1.0, 0.0, 1.0);
    let mut app = open("Apartment", &folder, |level| {
        for object in &mut level.objects {
            match object.name.as_str() {
                "Player" => object.transform = (&Transform::from_translation(at)).into(),
                "Intro" => object.actor = None,
                _ => {}
            }
        }
        let tell = r#"[{"object": "Save Slot", "event": "save"}]"#;
        level.objects.push(
            LevelObjectData::new("Checkpoint", Transform::from_translation(at + Vec3::Y), ObjectKind::Empty)
                .with_actor(actor("EventZone", &[("tell", tell)]))
                .with_volume(zone_volume()),
        );
    });
    run(&mut app, 0.5);
    let save = folder.join("Apartment.sav");
    let saved = read_save(&save).expect("the checkpoint saved");
    assert_eq!(saved.text("Save: Level"), "levels/Apartment.level.ron");
    assert!(saved.flag("Save: Place") && (saved.number("Save: Place x") - at.x).abs() < 0.1, "{saved:?}");
    stop(&mut app);

    // As if the tape had been taken after the intro: the Inventory's text names it.
    let mut carrying = saved.clone();
    carrying.set_text("Inventory: Carried", "Tape");
    carrying.set_flag("intro seen", true);
    write_save(&save, &carrying).unwrap();
    let mut app = open("MainMenu", &folder, |_| {});
    let continued = element(&mut app, "Continue Text").unwrap().1;
    assert!(look_of(&continued).colour[0] > 0.8, "there's a save to go on with");
    assert!(click_through_loading(&mut app, "Continue"));
    run(&mut app, 0.5);
    assert_eq!(level_name(&app), "Apartment");
    let player = position(&mut app, "Player");
    assert!(Vec2::new(player.x - at.x, player.z - at.z).length() < 0.2, "back where they saved: {player}");
    assert!(app.world().resource::<InputActions>().has_context("Player"), "no intro: the player has the controls");
    let tape = object_named(&mut app, "Tape");
    assert_eq!(app.world().get::<Visibility>(tape), Some(&Visibility::Hidden), "carried again");
    assert_eq!(values(&app).text("Inventory: Carried"), "Tape");
    let _ = std::fs::remove_dir_all(&folder);
}

/// The pause menu: Escape pauses and shows it, RESUME goes on, OPTIONS shows the screen
/// options over it and BACK the menu again, MAIN MENU opens the main menu's level.
#[test]
fn the_pause_menu_goes_on_shows_the_options_and_opens_the_main_menu() {
    let folder = temp_folder("pause");
    let mut app = open("Apartment", &folder, |level| without_intro(level));
    assert!(!shown(&mut app, "Pause Menu"));
    tap(&mut app, KeyCode::Escape);
    assert!(shown(&mut app, "Pause Menu") && nos_engine::pause::is_paused(app.world()), "paused, with its menu");
    assert_eq!(app.world().resource::<PlayerInput>().mode, InputMode::Widgets);
    click(&mut app, "Resume");
    assert!(!shown(&mut app, "Pause Menu") && !nos_engine::pause::is_paused(app.world()));
    assert_eq!(app.world().resource::<PlayerInput>().mode, InputMode::Game);

    tap(&mut app, KeyCode::Escape);
    click(&mut app, "Open Options");
    assert!(shown(&mut app, "Options") && !shown(&mut app, "Pause Column"), "the screen options over it");
    click(&mut app, "Back");
    assert!(!shown(&mut app, "Options") && shown(&mut app, "Pause Column"), "back to the pause menu");
    assert!(nos_engine::pause::is_paused(app.world()), "still paused");

    let playing = |app: &mut App| {
        let mut voices = app.world_mut().query::<&nos_engine::sound::Voice>();
        voices.iter(app.world()).count()
    };
    assert!(playing(&mut app) > 0, "the Apartment's music and the intro's sounds");
    // Its files are the Apartment's, read already: no loading screen needed.
    click_through_loading(&mut app, "Main Menu");
    run(&mut app, 0.5);
    assert_eq!(playing(&mut app), 0, "the Apartment's sounds faded out with it");
    assert_eq!(level_name(&app), "MainMenu");
    assert!(!nos_engine::pause::is_paused(app.world()) && shown(&mut app, "Main Menu"));
    let loading_screens = {
        let mut query = app.world_mut().query::<&nos_engine::actor::ActorData>();
        query.iter(app.world()).filter(|data| data.class == "LoadingScreen").count()
    };
    assert_eq!(loading_screens, 1, "the main menu's own went: the kept one shows the screen");
    let _ = std::fs::remove_dir_all(&folder);
}
