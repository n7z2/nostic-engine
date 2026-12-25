//! The Apartment's intro: its Cutscene class playing `Cutscenes/Intro.sequence.ron` as
//! play starts, through the level's two intro cameras, with the player's controls off,
//! their body and the crosshair hidden until it ends or is skipped, and its voice line's
//! subtitle lines written by the Subtitles class.

use super::*;

/// The Apartment as saved, from the start of play.
fn apartment() -> App {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let mut app = app(&[]);
    app.init_asset::<bevy::gltf::Gltf>();
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    app
}

/// Where the player's view is from now.
fn view_from(app: &mut App) -> Vec3 {
    let mut query = app.world_mut().query_filtered::<&GlobalTransform, With<PlayerCamera>>();
    query.single(app.world()).unwrap().translation()
}

/// The view is the player's own: from straight above where they stand (first person).
fn own_view(app: &mut App) -> bool {
    let (view, player) = (view_from(app), position(app, "Player"));
    Vec2::new(view.x - player.x, view.z - player.z).length() < 0.3 && view.y > player.y
}

/// The widget element made from code called `name` is there and shown.
fn shown(app: &mut App, name: &str) -> bool {
    element(app, name).is_some_and(|(_, e)| e.visible)
}

#[test]
fn the_apartments_intro_plays_as_it_starts_and_gives_the_controls_back() {
    let mut app = apartment();
    run(&mut app, 0.5);
    let room = position(&mut app, "Intro Camera: Room");
    assert!(view_from(&mut app).distance(room) < 0.01, "cut to its first camera: {}", view_from(&mut app));
    assert!(!shown(&mut app, "Hands"), "no crosshair or prompt");
    assert!(hidden(&mut app, "Player"), "the player's body hidden");
    assert!(shown(&mut app, "Subtitles") && !shown(&mut app, "Subtitle"), "nothing said yet");
    assert_eq!(text_of(&mut app, "Skip Hint"), "[Space] Skip", "the key bound to Skip now");
    let start = position(&mut app, "Player");
    walk(&mut app, 0.5);
    assert!(position(&mut app, "Player").distance(start) < 0.01, "the player can't walk");

    // The voice line from 1 s, its lines from its import settings.
    run(&mut app, 0.5);
    assert!(shown(&mut app, "Subtitle"));
    assert_eq!(text_of(&mut app, "Subtitle"), "Somebody left the TV on again.");
    run(&mut app, 2.5);
    assert!(!shown(&mut app, "Subtitle"), "off after its own seconds, in the pause");
    run(&mut app, 1.5);
    assert!(shown(&mut app, "Subtitle"));
    assert_eq!(text_of(&mut app, "Subtitle"), "I live alone.");
    run(&mut app, 1.0);
    let tv = position(&mut app, "Intro Camera: TV");
    assert!(view_from(&mut app).distance(tv) < 0.01, "blended to the second camera: {}", view_from(&mut app));
    assert!(!shown(&mut app, "Subtitle"), "off with its sound");

    // Over at 9 s: the controls back, as the view blends back to the player's own.
    run(&mut app, 3.0);
    assert!(element(&mut app, "Skip Hint").is_none(), "the hint goes");
    assert!(shown(&mut app, "Hands"), "the crosshair is back");
    assert!(!hidden(&mut app, "Player"), "the player's body shown again");
    let start = position(&mut app, "Player");
    walk(&mut app, 0.5);
    assert!(position(&mut app, "Player").distance(start) > 0.5, "the player walks again");
    run(&mut app, 1.5);
    assert!(own_view(&mut app), "their own view: {}", view_from(&mut app));
}

#[test]
fn skipping_the_apartments_intro_ends_it_at_once() {
    let mut app = apartment();
    run(&mut app, 1.5);
    assert!(shown(&mut app, "Subtitle"), "its voice line says its first line");
    let start = position(&mut app, "Player");
    tap(&mut app, KeyCode::Space);
    assert!(element(&mut app, "Skip Hint").is_none(), "over");
    assert!(!shown(&mut app, "Subtitle"), "the voice stopped, and its line with it");
    assert!(own_view(&mut app), "the player's own view at once: {}", view_from(&mut app));
    assert!(shown(&mut app, "Hands"), "the crosshair is back");
    assert!(!hidden(&mut app, "Player"), "the player's body shown again");
    assert!((position(&mut app, "Player").y - start.y).abs() < 0.01, "Space skipped; the player didn't jump");
    walk(&mut app, 0.5);
    assert!(position(&mut app, "Player").distance(start) > 0.5, "the player walks again");
}
