//! The Apartment's intro: its Cutscene class playing `Cutscenes/Intro.sequence.ron` as
//! play starts through the placed Sequence Player "Intro Sequence" (sending it play and
//! skip, its When Finished giving the controls back), through the level's two intro
//! cameras, the second pushing in, with the player's controls off, their body and the
//! crosshair hidden until it ends or is skipped, the TV's light flickering on the
//! sequence's event keys, and its voice line's subtitle lines and the sequence's own
//! written by the Subtitles class.

use super::*;

/// The Apartment as saved, from the start of play.
fn apartment() -> App {
    apartment_with(|_| {})
}

/// The Apartment, changed by `change` first, from the start of play.
fn apartment_with(change: impl FnOnce(&mut Level)) -> App {
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    change(&mut level);
    let mut app = app(&[]);
    app.init_asset::<bevy::gltf::Gltf>();
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    until_loaded(&mut app);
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

/// The intro's second camera, at the end of its push in (the move track's last key).
const TV_CAMERA_END: Vec3 = Vec3::new(-3.251, 1.123, 2.224);

/// The level's object called `name`.
fn object_in<'a>(level: &'a mut Level, name: &str) -> &'a mut LevelObjectData {
    level.objects.iter_mut().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"))
}

/// The TV's light gives light (not turned off by an event).
fn tv_light_on(app: &mut App) -> bool {
    let light = object_named(app, "TV Light");
    app.world().get::<LightHidden>(light).is_none()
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

    // The voice line from 1 s (two recorded takes), its lines from its import settings.
    run(&mut app, 0.5);
    assert!(shown(&mut app, "Subtitle"));
    assert_eq!(text_of(&mut app, "Subtitle"), "Hello?");
    run(&mut app, 2.5);
    assert!(!shown(&mut app, "Subtitle"), "off after its own seconds, in the pause");
    run(&mut app, 1.5);
    assert!(shown(&mut app, "Subtitle"));
    assert_eq!(text_of(&mut app, "Subtitle"), "Hello?", "the second take's line");
    run(&mut app, 1.0);
    let tv = position(&mut app, "Intro Camera: TV");
    assert!(view_from(&mut app).distance(tv) < 0.01, "blended to the second camera: {}", view_from(&mut app));
    assert!(!shown(&mut app, "Subtitle"), "off with its sound");
    assert!(tv_light_on(&mut app));
    let pushed_from = position(&mut app, "Intro Camera: TV");

    // The TV flickers out on the sequence's event keys, and whispers its own line.
    run(&mut app, 0.75);
    assert!(!tv_light_on(&mut app), "turned off by an event key");
    assert!(shown(&mut app, "Subtitle"), "the sequence's own subtitle key");
    assert_eq!(text_of(&mut app, "Subtitle"), "[TV, whispering] ...Hello.");
    let tv = position(&mut app, "Intro Camera: TV");
    assert!(tv.distance(TV_CAMERA_END) < pushed_from.distance(TV_CAMERA_END) - 0.03, "pushing in: {tv}");
    assert!(view_from(&mut app).distance(tv) < 0.01, "the view goes with it: {}", view_from(&mut app));
    run(&mut app, 0.75);
    assert!(tv_light_on(&mut app), "back on");
    assert!(shown(&mut app, "Subtitle"), "for its seconds");

    // Over at 9 s: the controls back, as the view blends back to the player's own.
    run(&mut app, 1.5);
    assert!(position(&mut app, "Intro Camera: TV").distance(TV_CAMERA_END) < 0.01, "at its last key");
    assert!(!shown(&mut app, "Subtitle"), "its line off");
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
    assert!(position(&mut app, "Intro Camera: TV").distance(TV_CAMERA_END) < 0.01, "everything as at its end");
    assert!(tv_light_on(&mut app), "the events skipped over aren't sent");
    walk(&mut app, 0.5);
    assert!(position(&mut app, "Player").distance(start) > 0.5, "the player walks again");
    run(&mut app, 10.0);
    assert!(tv_light_on(&mut app) && !shown(&mut app, "Subtitle"), "none of its keys come later");
    assert!(shown(&mut app, "Hands"), "and the controls stay the player's");
}

#[test]
fn the_apartments_intro_plays_through_its_sequence_player_and_its_when_finished_ends_it() {
    // Its Sequence Player only plays when the Cutscene sends it play.
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    let intro = object_in(&mut level, "Intro Sequence");
    let ObjectKind::SequencePlayer(placed) = &intro.kind else { panic!("a Sequence Player: {:?}", intro.kind) };
    assert!(!placed.play_on_start && placed.sequence == "Cutscenes/Intro.sequence.ron");
    let names: Vec<_> = placed.when_finished.iter().map(|call| (call.object.name(), call.event.as_str())).collect();
    assert_eq!(names, [("Intro", "finished")]);

    // Without its When Finished, the sequence still plays to its end and the view comes
    // back, but nothing gives the controls back.
    let mut app = apartment_with(|level| {
        if let ObjectKind::SequencePlayer(placed) = &mut object_in(level, "Intro Sequence").kind {
            placed.when_finished.clear();
        }
    });
    run(&mut app, 0.5);
    let room = position(&mut app, "Intro Camera: Room");
    assert!(view_from(&mut app).distance(room) < 0.01, "played by its Sequence Player");
    run(&mut app, 11.0);
    assert!(own_view(&mut app), "the sequence ended: {}", view_from(&mut app));
    assert!(element(&mut app, "Skip Hint").is_some(), "the Cutscene wasn't told it ended");
    let start = position(&mut app, "Player");
    walk(&mut app, 0.5);
    assert!(position(&mut app, "Player").distance(start) < 0.01, "no controls back: When Finished gives them");

    // With no Sequence Player at all, it plays its own sequence from code, and hears it end.
    let mut app = apartment_with(|level| {
        level.objects.retain(|o| o.name != "Intro Sequence");
        let cutscene = object_in(level, "Intro").actor.as_mut().unwrap();
        cutscene.fields.remove("sequence_player");
        cutscene.set("sequence", r#""Cutscenes/Intro.sequence.ron""#).unwrap();
    });
    run(&mut app, 0.5);
    assert!(view_from(&mut app).distance(room) < 0.01, "played from code");
    assert!(!shown(&mut app, "Hands"));
    run(&mut app, 11.0);
    assert!(element(&mut app, "Skip Hint").is_none(), "told it ended");
    let start = position(&mut app, "Player");
    walk(&mut app, 0.5);
    assert!(position(&mut app, "Player").distance(start) > 0.5, "the controls back at its end");
}

#[test]
fn the_intros_voice_is_a_credited_recording_in_the_apartments_sound_format() {
    let sequence = std::fs::read_to_string(asset_root().join("Cutscenes/Intro.sequence.ron")).unwrap();
    assert!(sequence.contains(r#"sound: "Sounds/Voice/hello.wav""#), "the intro plays the recorded line");
    let header = nos_engine::sound::wave::SoundHeader::read(&asset_root().join("Sounds/Voice/hello.wav")).expect("a WAV file");
    assert_eq!((header.channels, header.rate), (1, 22050), "mono at 22050 Hz, as the Apartment's other voice and music");
    assert!(header.length.is_some_and(|seconds| seconds < 6.0), "short and small: {:?}", header.length);
    let credits = std::fs::read_to_string(asset_root().join("Sounds/CREDITS.md")).unwrap();
    let row = credits.lines().find(|row| row.starts_with("| Voice/hello |")).expect("the voice is credited");
    assert!(row.contains("https://freesound.org/people/qubodup/sounds/50940/") && row.contains("CC0"), "{row}");
    assert!(!credits.contains("speech synthesis"), "no stand-in voice left");
}
