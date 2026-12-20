use std::sync::Mutex;

use kira::{
    backend::{Backend, Renderer},
    sound::static_sound::StaticSoundSettings,
    AudioManagerSettings, Frame,
};

use super::{mixer::Mixer, zone::SoundZone, *};
use crate::{
    character::Pawn,
    level::{spawn_object, LevelObjectData, ObjectKind, Shape},
    player::PlayerController,
    testing::{floor, run, solid, stop, test_app},
};

const RATE: u32 = 44_100;

/// Keeps what would go to the speakers.
struct Recorder(Option<Mutex<Renderer>>);

impl Backend for Recorder {
    type Settings = ();
    type Error = ();

    fn setup(_: (), _: usize) -> Result<(Self, u32), ()> {
        Ok((Self(None), RATE))
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), ()> {
        self.0 = Some(Mutex::new(renderer));
        Ok(())
    }
}

/// Adds a file that exists only in memory: a tone.
fn add_file(app: &mut App, path: &str, seconds: f32, hertz: f32) {
    let frames = (0..(seconds * RATE as f32) as usize)
        .map(|i| Frame::from_mono((i as f32 / RATE as f32 * hertz * std::f32::consts::TAU).sin() * 0.5))
        .collect();
    let data = StaticSoundData {
        sample_rate: RATE,
        frames,
        settings: StaticSoundSettings::default(),
        slice: None,
    };
    let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load(path.to_owned());
    app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, SoundFile::Decoded(data));
    // Keep it, or the asset is dropped again.
    app.world_mut().spawn(KeepLoaded(handle));
}

#[derive(Component)]
struct KeepLoaded(#[allow(dead_code)] Handle<SoundFile>);

/// An app with a listener at the origin, looking at -Z.
fn listening() -> App {
    let mut app = test_app(60.0);
    app.world_mut().spawn((PlayerCamera, Transform::default()));
    add_file(&mut app, "tone.wav", 0.5, 440.0);
    app
}

fn place(app: &mut App, source: SoundSource, at: Vec3) -> Entity {
    let data = LevelObjectData::new("S", Transform::from_translation(at), ObjectKind::Sound(source));
    spawn_object(app.world_mut(), &data)
}

fn voices(app: &mut App) -> Vec<Heard> {
    app.world_mut().query::<&Voice>().iter(app.world()).map(|v| v.heard).collect()
}

/// Volume of the left and right speaker over the next `frames` frames.
fn record(app: &mut App, frames: usize) -> (f32, f32) {
    let mut samples = Vec::new();
    for _ in 0..frames {
        app.update();
        let mut mixer = app.world_mut().non_send_resource_mut::<Mixer<Recorder>>();
        let renderer = mixer.manager.backend_mut().0.as_mut().unwrap().get_mut().unwrap();
        let mut out = vec![0.0; RATE as usize / 60 * 2];
        renderer.on_start_processing();
        renderer.process(&mut out, 2);
        samples.extend(out);
    }
    let loudness = |side: usize| {
        let channel: Vec<f32> = samples.iter().skip(side).step_by(2).copied().collect();
        (channel.iter().map(|s| s * s).sum::<f32>() / channel.len() as f32).sqrt()
    };
    (loudness(0), loudness(1))
}

fn with_speakers(app: &mut App) {
    let mixer = Mixer::<Recorder>::new(AudioManagerSettings {
        capacities: default(),
        main_track_builder: default(),
        internal_buffer_size: 128,
        backend_settings: (),
    });
    app.insert_non_send_resource(mixer.unwrap())
        .add_systems(PostUpdate, mixer::mix::<Recorder>.after(update_voices));
}

#[test]
fn attenuation_shapes() {
    let mut a = Attenuation { falloff: 10.0, curve: FalloffCurve::Linear, ..default() };
    let here = Isometry3d::from_translation(Vec3::new(5.0, 0.0, 0.0));
    assert_eq!(a.at(&here, Vec3::new(5.5, 0.0, 0.0)).0, 1.0, "inside");
    assert!((a.at(&here, Vec3::new(11.0, 0.0, 0.0)).0 - 0.5).abs() < 1e-5);
    assert_eq!(a.at(&here, Vec3::new(17.0, 0.0, 0.0)).0, 0.0, "too far");

    // A long room, turned a quarter.
    a.shape = SoundShape::Box { size: [8.0, 2.0, 2.0] };
    let turned = Isometry3d::from_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
    assert_eq!(a.at(&turned, Vec3::new(0.0, 0.0, 3.5)).0, 1.0);
    assert!((a.at(&turned, Vec3::new(3.5, 0.0, 0.0)).0 - 0.75).abs() < 1e-5);
}

#[test]
fn speakers_get_the_right_side_and_volume() {
    let mut app = listening();
    with_speakers(&mut app);
    let source = place(&mut app, SoundSource { fade: 0.0, ..SoundSource::ambient("tone.wav") }, Vec3::X * 3.0);
    let (left, right) = record(&mut app, 60); // longer than the file: it loops
    assert!(right > left * 1.5 && left > 0.0, "{left} {right}");

    app.world_mut().get_mut::<Transform>(source).unwrap().translation.x = 9.0;
    record(&mut app, 10);
    let (_, far) = record(&mut app, 20);
    assert!(far < right * 0.5 && far > 0.0, "{far} {right}");

    app.world_mut().get_mut::<SoundSource>(source).unwrap().group = "Ambience".into();
    app.world_mut().resource_mut::<SoundVolumes>().set_group("Ambience", 0.0);
    record(&mut app, 10);
    assert!(record(&mut app, 20).1 < 1e-3, "its group is turned off");
}

/// The project's sound groups: Effects (the default), Music (no reverb, at
/// `music`), Wind (outdoors).
fn with_groups(app: &mut App, music: f32) {
    use crate::project::{ProjectSettings, ProjectSound, ProjectSoundGroup};
    let group = |name: &str| ProjectSoundGroup { name: name.into(), ..default() };
    let groups = vec![
        group("Effects"),
        ProjectSoundGroup { volume: music, reverb: false, ..group("Music") },
        ProjectSoundGroup { outdoors: true, ..group("Wind") },
    ];
    app.insert_resource(ProjectSettings { sound: ProjectSound { default_group: "Effects".into(), groups }, ..default() });
}

#[test]
fn groups_have_their_own_volume() {
    let mut app = listening();
    with_speakers(&mut app);
    with_groups(&mut app, 0.0);
    let effect = place(&mut app, SoundSource { fade: 0.0, ..SoundSource::ambient("tone.wav") }, Vec3::ZERO);
    record(&mut app, 10);
    let full = record(&mut app, 20).0;
    assert!(full > 0.05, "{full}");

    app.world_mut().resource_mut::<SoundVolumes>().set_group("Effects", 0.5);
    record(&mut app, 10);
    let half = record(&mut app, 20).0;
    assert!((half / full - 0.5).abs() < 0.1, "the default group's volume set while playing: {half} {full}");

    app.world_mut().get_mut::<SoundSource>(effect).unwrap().group = "Music".into();
    record(&mut app, 10);
    assert!(record(&mut app, 20).0 < 1e-3, "moved to Music, at 0 in the project");

    with_groups(&mut app, 1.0);
    record(&mut app, 10);
    let music = record(&mut app, 20).0;
    assert!((music / full - 1.0).abs() < 0.1, "the project's volume followed: {music} {full}");
}

#[test]
fn outdoor_groups_are_quieter_indoors() {
    let mut app = listening();
    with_groups(&mut app, 1.0);
    let cellar = LevelObjectData::new("Z", Transform::IDENTITY, ObjectKind::SoundZone(SoundZone::cellar()));
    spawn_object(app.world_mut(), &cellar);
    // Play has started (which stops what was playing).
    run(&mut app, 0.1);
    for group in ["Wind", "Music"] {
        let wind = SoundSource { sound: "tone.wav".into(), looping: true, group: group.into(), attenuation: None, ..default() };
        play(app.world_mut(), wind, SoundPlace::Everywhere);
    }
    run(&mut app, 0.2);
    let mut heard: Vec<(String, f32)> = app
        .world_mut()
        .query::<&Voice>()
        .iter(app.world())
        .map(|v| (v.sound.group.clone(), v.heard.gain))
        .collect();
    heard.sort_by(|a, b| a.0.cmp(&b.0));
    let outside = SoundZone::cellar().outside;
    let groups: Vec<&str> = heard.iter().map(|(g, _)| g.as_str()).collect();
    assert_eq!(groups, ["Music", "Wind"]);
    assert!((heard[0].1 - 1.0).abs() < 1e-4 && (heard[1].1 - outside).abs() < 1e-4, "only the outdoor group is muffled: {heard:?}");
}

#[test]
fn levels_saved_with_the_old_groups_still_load() {
    let old: SoundSource = ron::from_str("(sound: \"rain.ogg\", bus: Ambience)").unwrap();
    assert_eq!(old.group, "Ambience");
    let old: SoundSource = ron::from_str("(bus: Effects)").unwrap();
    assert_eq!(old.group, "Effects");
    let new: SoundSource = ron::from_str("(group: \"Wind\", bus: Music)").unwrap();
    assert_eq!(new.group, "Wind", "the group's name comes first");
    assert!(!ron::to_string(&new).unwrap().contains("bus"), "saved by the group's name only");
    assert_eq!(ron::from_str::<SoundSource>("()").unwrap().group, "", "the project's default group");
}

#[test]
fn walls_muffle() {
    let mut app = listening();
    add_file(&mut app, "high.wav", 0.5, 6000.0);
    with_speakers(&mut app);
    place(&mut app, SoundSource::ambient("high.wav"), Vec3::NEG_Z * 4.0);
    record(&mut app, 60);
    let open = record(&mut app, 20).0;
    let wall = solid(Shape::Cuboid { size: [4.0, 4.0, 0.2] }, Transform::from_xyz(0.0, 0.0, -2.0));
    spawn_object(app.world_mut(), &wall);
    record(&mut app, 60);
    let closed = record(&mut app, 20).0;
    // Both quieter (0.35) and without its high tones.
    assert!(closed < open * 0.1, "{closed} {open}");
}

#[test]
fn once_ends_and_loops_go_on_until_stop() {
    let mut app = listening();
    place(&mut app, SoundSource::ambient("tone.wav"), Vec3::ZERO);
    place(&mut app, SoundSource::once("tone.wav"), Vec3::ZERO);
    run(&mut app, 0.3);
    assert_eq!(voices(&mut app).len(), 2);
    run(&mut app, 0.5);
    assert_eq!(voices(&mut app).len(), 1);
    stop(&mut app);
    run(&mut app, 0.3);
    assert_eq!(voices(&mut app).len(), 0);
}

#[test]
fn pauses_between_repeats() {
    let mut app = listening();
    let source = SoundSource { pause: [1.0, 1.0], ..SoundSource::ambient("tone.wav") };
    place(&mut app, source, Vec3::ZERO);
    let mut playing = Vec::new();
    for _ in 0..4 {
        run(&mut app, 0.75);
        playing.push(voices(&mut app)[0].gain > 0.0);
    }
    // Silent to 1.0, plays to 1.5, silent to 2.5, plays to 3.0.
    run(&mut app, 0.0);
    assert_eq!(playing[0], false);
    assert!(app.world_mut().query::<&Voice>().single(app.world()).unwrap().round >= 1);
}

#[test]
fn events_start_and_stop_a_placed_sound() {
    let mut app = listening();
    let quiet = SoundSource { auto_play: false, fade: 0.0, ..SoundSource::ambient("tone.wav") };
    let source = place(&mut app, quiet, Vec3::ZERO);
    run(&mut app, 0.2);
    assert_eq!(voices(&mut app).len(), 0);
    for (event, count) in [("play", 1), ("play", 1), ("stop", 0)] {
        crate::actor::send_event(app.world_mut(), source, event);
        run(&mut app, 0.2);
        assert_eq!(voices(&mut app).len(), count, "{event}");
    }
}

#[test]
fn folders_never_repeat_a_file() {
    let mut picker = SoundPicker::default();
    let files: Vec<String> = (0..4).map(|i| format!("Steps/{i}.wav")).collect();
    picker.folders.insert("Steps".into(), (files, usize::MAX));
    let mut seen = std::collections::BTreeSet::new();
    let mut last = None;
    for _ in 0..200 {
        let file = picker.file("Steps");
        assert!(file.is_some() && file != last);
        seen.insert(file.clone());
        last = file;
    }
    assert_eq!(seen.len(), 4);
    assert_eq!(picker.file("a.wav").as_deref(), Some("a.wav"));
    assert_eq!(picker.file(""), None);
}

#[test]
fn steps_sound_like_the_floor() {
    let mut app = test_app(60.0);
    add_file(&mut app, "wood.wav", 0.05, 200.0);
    let mut ground = floor();
    ground.footsteps = "wood.wav".into();
    spawn_object(app.world_mut(), &ground);
    let player = LevelObjectData::new("P", Transform::IDENTITY, ObjectKind::Player);
    spawn_object(app.world_mut(), &player);
    run(&mut app, 1.0);

    // Told to walk ahead each frame, as game code does with `motion.add_input`.
    let count = |app: &mut App, seconds: f32, walking: bool| {
        let mut heard = std::collections::BTreeSet::new();
        for _ in 0..(seconds * 60.0) as u32 {
            let mut pawns = app.world_mut().query_filtered::<&mut Pawn, With<PlayerController>>();
            pawns.single_mut(app.world_mut()).unwrap().movement = if walking { Vec3::NEG_Z } else { Vec3::ZERO };
            app.update();
            let mut voices = app.world_mut().query::<(Entity, &Voice)>();
            heard.extend(voices.iter(app.world()).filter(|(_, v)| v.sound() == "wood.wav").map(|(e, _)| e));
        }
        heard.len()
    };
    assert_eq!(count(&mut app, 1.0, false), 0, "standing still");
    let steps = count(&mut app, 3.0, true);
    assert!((5..=12).contains(&steps), "{steps} steps in 3 seconds");
    assert!(app.world_mut().query::<&PlayerController>().iter(app.world()).count() == 1);
}

#[test]
fn settings_survive_saving() {
    let source = SoundSource {
        attenuation: Some(Attenuation { shape: SoundShape::Box { size: [1.0, 2.0, 3.0] }, ..default() }),
        pause: [1.0, 2.0],
        ..SoundSource::ambient("Sounds/a.wav")
    };
    let mut data = LevelObjectData::new("S", Transform::IDENTITY, ObjectKind::Sound(source));
    data.footsteps = "Sounds/Steps".into();
    let text = ron::to_string(&data).unwrap();
    let mut back: LevelObjectData = ron::from_str(&text).unwrap();
    assert_eq!(back, data);
    let paths: Vec<String> = back.asset_paths_mut().into_iter().map(|p| p.clone()).collect();
    assert_eq!(paths, ["Sounds/a.wav", "Sounds/Steps"]);
    // Only what's needed when written by hand.
    let short: ObjectKind = ron::from_str("Sound((sound: \"a.wav\"))").unwrap();
    assert_eq!(short, ObjectKind::Sound(SoundSource { sound: "a.wav".into(), ..default() }));
}

#[test]
fn rooms_echo() {
    let tail = |zone: Option<SoundZone>, group: &str| {
        let mut app = listening();
        with_speakers(&mut app);
        with_groups(&mut app, 1.0);
        if let Some(zone) = zone {
            let data = LevelObjectData::new("Z", Transform::IDENTITY, ObjectKind::SoundZone(zone));
            spawn_object(app.world_mut(), &data);
        }
        let source = SoundSource { looping: false, fade: 0.0, group: group.into(), ..SoundSource::ambient("tone.wav") };
        place(&mut app, source, Vec3::ZERO);
        let (during, _) = record(&mut app, 30);
        assert!(during > 0.05, "{during}");
        // The tone lasts half a second.
        record(&mut app, 6);
        record(&mut app, 20).0
    };
    let (none, bathroom, hall) = (tail(None, ""), tail(Some(SoundZone::bathroom()), ""), tail(Some(SoundZone::hall()), ""));
    assert!(none < 1e-4, "{none}");
    assert!(bathroom > 1e-4 && hall > bathroom * 1.5, "{bathroom} {hall}");
    let music = tail(Some(SoundZone::hall()), "Music");
    assert!(music < 1e-4, "a group without reverb doesn't echo: {music}");
}

#[test]
fn a_pause_holds_sounds_where_they_are() {
    let mut app = listening();
    with_speakers(&mut app);
    place(&mut app, SoundSource { fade: 0.0, ..SoundSource::once("tone.wav") }, Vec3::ZERO);
    assert!(record(&mut app, 10).0 > 0.01);
    crate::pause::set_paused(app.world_mut(), true);
    record(&mut app, 5); // faded out
    assert!(record(&mut app, 60).0 < 1e-4, "silent, for longer than the file");
    // Played while paused: heard once the game goes on.
    play(app.world_mut(), SoundSource::once("tone.wav"), SoundPlace::Everywhere);
    assert!(record(&mut app, 10).0 < 1e-4);
    assert_eq!(voices(&mut app).len(), 2, "both wait");

    crate::pause::set_paused(app.world_mut(), false);
    record(&mut app, 4);
    assert!(record(&mut app, 8).0 > 0.01, "from where it was");
    run(&mut app, 0.6);
    assert_eq!(voices(&mut app).len(), 0, "both to their end");

    // Stopped while paused, it's gone as the game goes on.
    let source = place(&mut app, SoundSource { fade: 0.0, ..SoundSource::ambient("tone.wav") }, Vec3::ZERO);
    assert!(record(&mut app, 10).0 > 0.01);
    crate::pause::set_paused(app.world_mut(), true);
    record(&mut app, 5);
    stop_source(app.world_mut(), source, None);
    crate::pause::set_paused(app.world_mut(), false);
    record(&mut app, 5);
    assert!(record(&mut app, 20).0 < 1e-4);
    assert!(voices(&mut app).is_empty());
}

/// A game with a "Menu" group that plays while paused, without reverb, beside
/// [`with_groups`]'s.
fn with_menu_group(app: &mut App) {
    use crate::project::{ProjectSettings, ProjectSoundGroup};
    with_groups(app, 1.0);
    let menu = ProjectSoundGroup { name: "Menu".into(), reverb: false, plays_while_paused: true, ..default() };
    app.world_mut().resource_mut::<ProjectSettings>().sound.groups.push(menu);
}

fn menu_sound(sound: &str) -> SoundSource {
    SoundSource { sound: sound.into(), group: "Menu".into(), attenuation: None, ..default() }
}

/// How far into its file the voice of `group` is, and its fade; none if it's gone.
fn voice_in(app: &mut App, group: &str) -> Option<(f32, f32)> {
    let mut voices = app.world_mut().query::<&Voice>();
    voices.iter(app.world()).find(|v| v.sound.group == group).map(|v| (v.age, v.fade))
}

#[test]
fn a_menus_group_starts_and_goes_on_in_the_games_pause() {
    use crate::pause::{set_held, set_paused, step_frame};
    let mut app = listening();
    add_file(&mut app, "song.wav", 30.0, 440.0);
    // Another tone: two alike would cancel out as one gets ahead.
    add_file(&mut app, "wind.wav", 30.0, 300.0);
    with_speakers(&mut app);
    with_menu_group(&mut app);
    run(&mut app, 0.1);
    place(&mut app, SoundSource { fade: 0.0, group: "Wind".into(), ..SoundSource::ambient("wind.wav") }, Vec3::ZERO);
    // Music playing before the pause goes on through it, without a break.
    play(app.world_mut(), menu_sound("song.wav"), SoundPlace::Everywhere);
    record(&mut app, 10);
    let both = record(&mut app, 20).0;
    let (music, world) = (voice_in(&mut app, "Menu").unwrap().0, voice_in(&mut app, "Wind").unwrap().0);
    set_paused(app.world_mut(), true);
    record(&mut app, 5);
    let (now, stood) = (voice_in(&mut app, "Menu").unwrap().0, voice_in(&mut app, "Wind").unwrap().0);
    assert!((now - music - 5.0 / 60.0).abs() < 1e-3 && stood == world, "{now} {stood}");
    let alone = record(&mut app, 20).0;
    assert!(alone > 0.01 && alone < both * 0.75, "only the menu's: {alone} of {both}");

    // Held by a tool it waits too; in a step of that it goes on for the frame.
    set_held(app.world_mut(), true);
    record(&mut app, 5);
    let held = voice_in(&mut app, "Menu").unwrap().0;
    assert!(record(&mut app, 20).0 < 1e-4);
    step_frame(app.world_mut());
    app.update();
    app.update();
    let stepped = voice_in(&mut app, "Menu").unwrap().0;
    assert!((stepped - held - 1.0 / 60.0).abs() < 1e-3, "{held} {stepped}");
    assert_eq!(voice_in(&mut app, "Wind").unwrap().0, stood);
    set_held(app.world_mut(), false);
    record(&mut app, 5);
    assert!(record(&mut app, 10).0 > 0.01, "still paused by the game, and heard");

    // Both again as the game goes on.
    set_paused(app.world_mut(), false);
    record(&mut app, 10);
    let after = record(&mut app, 20).0;
    assert!((after / both - 1.0).abs() < 0.1, "{after} {both}");
}

#[test]
fn a_click_started_in_a_pause_ends_in_it_and_others_wait_for_the_game() {
    let mut app = listening();
    with_speakers(&mut app);
    with_menu_group(&mut app);
    run(&mut app, 0.1);
    crate::pause::set_paused(app.world_mut(), true);
    app.update();
    play(app.world_mut(), menu_sound("tone.wav"), SoundPlace::Everywhere);
    play(app.world_mut(), SoundSource { group: "Music".into(), ..menu_sound("tone.wav") }, SoundPlace::Everywhere);
    assert!(record(&mut app, 10).0 > 0.05, "heard at once");
    record(&mut app, 40);
    assert!(voice_in(&mut app, "Menu").is_none(), "to its end");
    assert!(record(&mut app, 10).0 < 1e-4);
    assert_eq!(voice_in(&mut app, "Music").unwrap().0, 0.0);
    crate::pause::set_paused(app.world_mut(), false);
    assert!(record(&mut app, 10).0 > 0.05, "from its beginning");
}

#[test]
fn a_menus_sound_in_the_world_fades_and_stops_in_a_pause() {
    let mut app = listening();
    add_file(&mut app, "song.wav", 30.0, 440.0);
    with_speakers(&mut app);
    with_menu_group(&mut app);
    run(&mut app, 0.1);
    let (menu, world) = (Vec3::X * 3.0, Vec3::NEG_X * 3.0);
    let looping = |group: &str| SoundSource { fade: 0.5, group: group.into(), ..SoundSource::ambient("song.wav") };
    crate::pause::set_paused(app.world_mut(), true);
    app.update();
    // Placed while paused they begin, as objects do: the menu's fades in, from its side.
    let [menu, world] = [("Menu", menu), ("Wind", world)].map(|(group, at)| place(&mut app, looping(group), at));
    record(&mut app, 10);
    let fading = voice_in(&mut app, "Menu").unwrap().1;
    assert!(fading > 0.1 && fading < 0.6, "{fading}");
    record(&mut app, 30);
    assert_eq!((voice_in(&mut app, "Menu").unwrap().1, voice_in(&mut app, "Wind").unwrap().1), (1.0, 0.0));
    let (left, right) = record(&mut app, 10);
    assert!(right > left * 1.5 && left > 0.0, "{left} {right}");

    // Asked to stop: the menu's fades out now, the other once the game goes on.
    crate::pause::set_paused(app.world_mut(), false);
    run(&mut app, 0.6);
    crate::pause::set_paused(app.world_mut(), true);
    app.update();
    for source in [menu, world] {
        stop_source(app.world_mut(), source, None);
    }
    run(&mut app, 0.6);
    assert!(voice_in(&mut app, "Menu").is_none());
    assert_eq!(voice_in(&mut app, "Wind").unwrap().1, 1.0, "waits");
    crate::pause::set_paused(app.world_mut(), false);
    run(&mut app, 0.25);
    let fading = voice_in(&mut app, "Wind").unwrap().1;
    assert!(fading > 0.2 && fading < 0.8, "{fading}");
    run(&mut app, 0.4);
    assert!(voices(&mut app).is_empty());
}

/// Stop in a pause: what waited isn't heard again, the menu's fades out as ever. And
/// the switch counts at once, as a group's volume does.
#[test]
fn stop_in_a_pause_and_the_switch_changed_in_one() {
    use crate::project::ProjectSettings;
    let mut app = listening();
    add_file(&mut app, "song.wav", 30.0, 440.0);
    with_speakers(&mut app);
    with_menu_group(&mut app);
    run(&mut app, 0.1);
    play(app.world_mut(), SoundSource { group: "Music".into(), ..menu_sound("song.wav") }, SoundPlace::Everywhere);
    record(&mut app, 10);
    crate::pause::set_paused(app.world_mut(), true);
    record(&mut app, 5);
    assert!(record(&mut app, 10).0 < 1e-4);
    let switch = |app: &mut App, on| app.world_mut().resource_mut::<ProjectSettings>().sound.groups[1].plays_while_paused = on;
    switch(&mut app, true);
    record(&mut app, 3);
    assert!(record(&mut app, 10).0 > 0.05);
    switch(&mut app, false);
    record(&mut app, 5);
    assert!(record(&mut app, 10).0 < 1e-4);
    stop(&mut app);
    assert!(record(&mut app, 20).0 < 1e-4, "not a last bit of it");
    assert!(voices(&mut app).is_empty());
}

/// A tone as a .wav file's bytes.
fn wav(seconds: f32, hertz: f32, loud: f32) -> Vec<u8> {
    let samples: Vec<u8> = (0..(seconds * RATE as f32) as usize)
        .flat_map(|i| (((i as f32 / RATE as f32 * hertz * std::f32::consts::TAU).sin() * loud * 32767.0) as i16).to_le_bytes())
        .collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    file
}

/// Unpacked as it plays, a sound is the same to hear and to see, and loops as well.
#[test]
fn a_sound_unpacked_while_it_plays_sounds_the_same() {
    let read = |decoding| SoundFile::read(wav(1.0, 440.0, 0.5), decoding).unwrap();
    let (whole, packed) = (read(SoundDecoding::WhenLoaded), read(SoundDecoding::WhilePlaying));
    assert!(matches!(whole, SoundFile::Decoded(_)) && matches!(packed, SoundFile::Packed { .. }));
    assert!((packed.seconds() - 1.0).abs() < 0.01 && (whole.seconds() - packed.seconds()).abs() < 0.01);
    let (a, b) = (whole.peaks(8), packed.peaks(8));
    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 0.01 && *a > 0.4), "{a:?} {b:?}");
    assert!(SoundFile::read(b"not a sound".to_vec(), SoundDecoding::WhilePlaying).is_err());

    let loudness = |file: SoundFile| {
        let mut app = listening();
        with_speakers(&mut app);
        let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load("music.wav");
        app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, file);
        app.world_mut().spawn(KeepLoaded(handle));
        place(&mut app, SoundSource::ambient("music.wav"), Vec3::ZERO);
        // (Another thread unpacks it: given time to, as at the speed it's heard.)
        for _ in 0..20 {
            record(&mut app, 1);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        let mut heard = Vec::new();
        for _ in 0..80 {
            heard.push(record(&mut app, 1).0);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        heard
    };
    let (whole, packed) = (loudness(whole), loudness(packed));
    let mean = |heard: &[f32]| heard.iter().sum::<f32>() / heard.len() as f32;
    assert!((mean(&whole) - mean(&packed)).abs() < 0.1 * mean(&whole) && mean(&whole) > 0.01, "{} {}", mean(&whole), mean(&packed));
    assert!(mean(&packed[60..]) > 0.5 * mean(&whole), "past its end: again from its start");
}

/// Its file is read again while it plays: the new one is heard, from the same place.
#[test]
fn a_sound_whose_file_changes_goes_on_in_the_new_one() {
    let mut app = listening();
    with_speakers(&mut app);
    add_file(&mut app, "long.wav", 9.0, 440.0);
    place(&mut app, SoundSource::ambient("long.wav"), Vec3::ZERO);
    run(&mut app, 3.0); // faded in
    let before = record(&mut app, 10).0;
    let age = |app: &mut App| app.world_mut().query::<&Voice>().iter(app.world()).next().unwrap().age;
    let was = age(&mut app);
    let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load("long.wav");
    let quiet = SoundFile::read(wav(9.0, 440.0, 0.05), SoundDecoding::WhenLoaded).unwrap();
    app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, quiet);
    record(&mut app, 5);
    assert!(age(&mut app) > was, "not from its start");
    let after = record(&mut app, 10).0;
    assert!(after > 0.0 && after < before * 0.3, "{after} {before}");
    assert_eq!(voices(&mut app).len(), 1);
}

/// Silent frames of an .mp3 at these kilobits a second, with how many there are in its
/// first if `counted`.
fn mp3(kilobits: &[(u32, usize)], counted: bool) -> Vec<u8> {
    let frame = |rate: u32| {
        let rates = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
        let nth = rates.iter().position(|one| *one == rate).unwrap() as u8 + 1;
        let mut frame = vec![0; (144_000 * rate / 44_100) as usize];
        frame[..4].copy_from_slice(&[0xff, 0xfb, nth << 4, 0x00]);
        frame
    };
    let frames: usize = kilobits.iter().map(|(_, count)| count).sum();
    let mut file = Vec::new();
    if counted {
        let mut first = frame(128);
        first[36..40].copy_from_slice(b"Xing");
        first[40..44].copy_from_slice(&1u32.to_be_bytes());
        first[44..48].copy_from_slice(&(frames as u32).to_be_bytes());
        file.extend(first);
    }
    kilobits.iter().for_each(|(rate, count)| file.extend(frame(*rate).repeat(*count)));
    file
}

/// An .mp3 that doesn't say how long it is would be guessed wrong, and a loop never get
/// to its end: that one is unpacked as it's loaded.
#[test]
fn an_mp3_is_as_long_as_it_is() {
    let quiet_then_loud = [(32, 200), (320, 200)];
    let long = 400.0 * 1152.0 / 44_100.0;
    for (counted, packed) in [(false, false), (true, true)] {
        let mut file = mp3(&quiet_then_loud, counted);
        for tagged in [false, true] {
            if tagged {
                // A title before it, as most have.
                let title = b"ID3\x03\0\0\0\0\x02\0".iter().copied().chain([0; 256]);
                file = title.chain(file).collect();
            }
            let sound = SoundFile::read(file.clone(), SoundDecoding::WhilePlaying).unwrap();
            let is_packed = matches!(sound, SoundFile::Packed { .. });
            assert!((sound.seconds() - long).abs() < 0.2, "{} s, not {long}: counted {counted}, title {tagged}", sound.seconds());
            assert_eq!(is_packed, packed, "counted {counted}, title {tagged}");
        }
    }
}
