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
    app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, SoundFile::from(SoundData::Decoded(data)));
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

/// What the speakers get over the next `frames` frames, left and right by turns.
fn speakers(app: &mut App, frames: usize) -> Vec<f32> {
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
    samples
}

/// Volume of the left and right speaker over the next `frames` frames.
fn record(app: &mut App, frames: usize) -> (f32, f32) {
    let samples = speakers(app, frames);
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
        .add_systems(PostUpdate, mixer::mix::<Recorder>.after(mix_groups));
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

/// The player's volumes (`settings.set_master_volume`, `set_sound_group_volume`)
/// are heard once applied, on top of the group's own and Tools > Sound Volumes.
#[test]
fn the_players_volumes_are_heard_once_applied() {
    use crate::settings::{ScreenSettings, UserSettings};
    let mut app = listening();
    with_speakers(&mut app);
    with_groups(&mut app, 1.0);
    app.insert_resource(UserSettings::new(ScreenSettings::default(), None));
    place(&mut app, SoundSource { fade: 0.0, ..SoundSource::ambient("tone.wav") }, Vec3::ZERO);
    record(&mut app, 10);
    let full = record(&mut app, 20).0;
    assert!(full > 0.05, "{full}");
    let heard = |app: &mut App| {
        record(app, 10);
        record(app, 20).0 / full
    };

    let mut settings = app.world_mut().resource_mut::<UserSettings>();
    settings.choose_volumes(|v| v.set_group("Effects", 0.5));
    assert!((heard(&mut app) - 1.0).abs() < 0.1, "chosen, not applied");
    app.world_mut().resource_mut::<UserSettings>().apply();
    let half = heard(&mut app);
    assert!((half - 0.5).abs() < 0.1, "the default group's at half: {half}");

    app.world_mut().resource_mut::<SoundVolumes>().set_group("Effects", 0.5);
    app.world_mut().resource_mut::<UserSettings>().choose_volumes(|v| v.master = 0.5);
    app.world_mut().resource_mut::<UserSettings>().apply();
    let eighth = heard(&mut app);
    assert!((eighth - 0.125).abs() < 0.03, "everything at half on top: {eighth}");
    app.world_mut().resource_mut::<UserSettings>().choose_volumes(|v| v.set_group("Music", 0.0));
    app.world_mut().resource_mut::<UserSettings>().apply();
    assert!((heard(&mut app) - 0.125).abs() < 0.03, "another group's changes nothing here");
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
    assert_eq!(paths, ["Sounds/a.wav", "Sounds/Steps", "", ""], "and its Animation States and physics material, none");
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

/// Import settings that only say when it's unpacked.
fn unpacked(decoding: SoundDecoding) -> SoundImport {
    SoundImport { decoding, ..default() }
}

/// A tone as a .wav file's bytes.
fn wav(seconds: f32, hertz: f32, loud: f32) -> Vec<u8> {
    wav_of(&tone(0..(seconds * RATE as f32) as usize, hertz, loud))
}

/// The samples `nths` of a tone that starts at the file's start.
fn tone(nths: std::ops::Range<usize>, hertz: f32, loud: f32) -> Vec<f32> {
    nths.map(|i| (i as f32 / RATE as f32 * hertz * std::f32::consts::TAU).sin() * loud).collect()
}

/// These samples of one channel as a .wav file's bytes.
fn wav_of(samples: &[f32]) -> Vec<u8> {
    wav_at(RATE, samples)
}

/// These samples of one channel at `rate` a second as a .wav file's bytes.
fn wav_at(rate: u32, samples: &[f32]) -> Vec<u8> {
    let samples: Vec<u8> = samples.iter().flat_map(|sample| ((sample * 32767.0) as i16).to_le_bytes()).collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(rate.to_le_bytes());
    file.extend((rate * 2).to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    file
}

/// Unpacked as it plays, a sound is the same to hear and to see, and loops as well.
#[test]
fn a_sound_unpacked_while_it_plays_sounds_the_same() {
    let read = |decoding| SoundFile::read(wav(1.0, 440.0, 0.5), &unpacked(decoding)).unwrap();
    let (whole, packed) = (read(SoundDecoding::WhenLoaded), read(SoundDecoding::WhilePlaying));
    assert!(matches!(whole.data, SoundData::Decoded(_)) && matches!(packed.data, SoundData::Packed { .. }));
    assert!((packed.seconds() - 1.0).abs() < 0.01 && (whole.seconds() - packed.seconds()).abs() < 0.01);
    let (a, b) = (whole.peaks(8), packed.peaks(8));
    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 0.01 && *a > 0.4), "{a:?} {b:?}");
    assert!(SoundFile::read(b"not a sound".to_vec(), &unpacked(SoundDecoding::WhilePlaying)).is_err());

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
    let quiet = SoundFile::read(wav(9.0, 440.0, 0.05), &default()).unwrap();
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
            let sound = SoundFile::read(file.clone(), &unpacked(SoundDecoding::WhilePlaying)).unwrap();
            let is_packed = matches!(sound.data, SoundData::Packed { .. });
            assert!((sound.seconds() - long).abs() < 0.2, "{} s, not {long}: counted {counted}, title {tagged}", sound.seconds());
            assert_eq!(is_packed, packed, "counted {counted}, title {tagged}");
        }
    }
}

// ---------------------------------------------------------------------------
// Loop regions
// ---------------------------------------------------------------------------

/// 0.3 s: quiet, then a click at 0.1 s and quiet to 0.2 s, then a tone to its end.
fn click_then_tone() -> Vec<u8> {
    let mut samples = vec![0.0; 8820];
    samples[4410] = 0.9;
    samples.extend(tone(8820..13_230, 440.0, 0.5));
    wav_of(&samples)
}

fn region(start: f64, end: f64) -> Option<LoopRegion> {
    Some(LoopRegion { start, end })
}

/// The file `sound.wav` read with `settings`, looping on its own in a level: what the left
/// speaker gets over `frames` frames (each 735 samples), and the app for more.
fn looped(file: Vec<u8>, settings: SoundImport, frames: usize) -> (Vec<f32>, App) {
    let mut app = listening();
    with_speakers(&mut app);
    let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load("sound.wav");
    app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, SoundFile::read(file, &settings).unwrap());
    app.world_mut().spawn(KeepLoaded(handle));
    place(&mut app, SoundSource { fade: 0.0, attenuation: None, ..SoundSource::ambient("sound.wav") }, Vec3::ZERO);
    let left = left_of(&mut app, frames);
    (left, app)
}

/// The left speaker's samples over `frames` frames, at the speed they're heard (another
/// thread unpacks one that's streamed).
fn left_of(app: &mut App, frames: usize) -> Vec<f32> {
    let mut left = Vec::new();
    for _ in 0..frames {
        left.extend(speakers(app, 1).into_iter().step_by(2));
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    left
}

/// Where the clicks are heard: the samples louder than three quarters of the loudest, alone.
fn clicks(left: &[f32]) -> Vec<usize> {
    let loudest = left.iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
    (1..left.len() - 1).filter(|&nth| left[nth].abs() > loudest * 0.75 && left[nth].abs() >= left[nth - 1].abs() && left[nth].abs() > left[nth + 1].abs()).collect()
}

fn gaps(clicks: &[usize]) -> Vec<usize> {
    clicks.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

/// Played once to its region's end, then the region over and over, to the sample, whether
/// it's unpacked as it's loaded or as it plays; what's after the region is never heard.
#[test]
fn a_loop_goes_round_its_region_to_the_sample() {
    for decoding in [SoundDecoding::WhenLoaded, SoundDecoding::WhilePlaying] {
        let settings = SoundImport { decoding, loop_region: region(0.1, 0.2), ..default() };
        let (left, mut app) = looped(click_then_tone(), settings, 60);
        let clicks = clicks(&left);
        assert!(clicks.len() >= 8, "{decoding:?}: {clicks:?}");
        assert!(clicks[0] >= 4410 && clicks[0] < 4410 + 800, "{decoding:?}: after its quiet start once: {clicks:?}");
        assert!(gaps(&clicks).iter().all(|gap| *gap == 4410), "{decoding:?}: the region's 4410 samples each time: {:?}", gaps(&clicks));
        let loudest = left[clicks[0]].abs();
        let tone = left.iter().enumerate().filter(|(nth, sample)| sample.abs() > loudest * 0.1 && !clicks.iter().any(|click| click.abs_diff(*nth) < 16)).count();
        assert_eq!(tone, 0, "{decoding:?}: nothing after its region");
        let age = app.world_mut().query::<&Voice>().single(app.world()).unwrap().age;
        assert!((0.1..0.2).contains(&age), "{decoding:?}: the voice goes round it as well: {age}");
    }
}

/// A region past its end ends at its end; one that starts at or after its end, none: all of
/// it loops. Without a region it loops whole, as before.
#[test]
fn a_region_is_cut_at_the_sounds_end() {
    let whole = SoundFile::read(click_then_tone(), &default()).unwrap();
    assert_eq!(whole.loop_region(), None);
    let read = |loop_region| SoundFile::read(click_then_tone(), &SoundImport { loop_region, ..default() }).unwrap().loop_region();
    assert_eq!(read(region(0.1, 10.0)), region(0.1, 0.3), "longer than the sound");
    assert_eq!(read(region(0.3, 0.5)), None);
    assert_eq!(read(region(1.0, 2.0)), None);
    assert_eq!(read(region(0.29995, 0.5)), region(0.29995, 0.3), "two samples");
    // At 200 samples a second both ends of a millisecond are on one sample: a loop that
    // would never end.
    let slow = |loop_region| SoundFile::read(wav_at(200, &[0.1; 100]), &SoundImport { loop_region, ..default() }).unwrap().loop_region();
    assert_eq!(slow(region(0.0, 0.001)), None);
    assert_eq!(slow(region(0.1, 0.1024)), None);
    assert_eq!(slow(region(0.1, 0.103)), region(0.1, 0.103), "one sample");
    let streamed = SoundFile::read(wav_at(200, &[0.1; 100]), &SoundImport { loop_region: region(0.0, 0.001), ..unpacked(SoundDecoding::WhilePlaying) }).unwrap();
    assert!(matches!(streamed.data, SoundData::Packed { .. }) && streamed.rate() == 200 && streamed.loop_region().is_none());
    for (settings, gap) in [(region(0.1, 10.0), 8820), (region(0.5, 0.8), 13_230), (None, 13_230)] {
        let (left, _) = looped(click_then_tone(), SoundImport { loop_region: settings, ..default() }, 90);
        let gaps = gaps(&clicks(&left));
        assert!(!gaps.is_empty() && gaps.iter().all(|each| *each == gap), "{settings:?}: {gaps:?}, not {gap}");
    }
}

/// Round a region of whole waves nothing jumps: no click where it starts again. (One that
/// isn't, jumps.)
#[test]
fn a_seamless_region_has_no_click() {
    // 500 Hz: 50 whole waves in 0.1 s.
    let file = || wav_of(&tone(0..13_230, 500.0, 0.5));
    let jump = |left: &[f32]| left.windows(2).skip(2000).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
    let (left, _) = looped(file(), SoundImport { loop_region: region(0.1, 0.2), ..default() }, 60);
    let (plain, _) = looped(file(), SoundImport { loop_region: region(0.0, 0.3), ..default() }, 20);
    let usual = jump(&plain[..12_000]);
    assert!(usual > 0.01 && jump(&left) < usual * 1.1, "a jump of {} where the wave itself goes by {usual}", jump(&left));
    let (clicking, _) = looped(file(), SoundImport { loop_region: region(0.1, 0.2023), ..default() }, 60);
    assert!(jump(&clicking) > usual * 2.0, "a region of 1.15 waves too many jumps: {} {usual}", jump(&clicking));
}

/// Its file read again with a region it's already past (its settings changed while it
/// plays): it goes on in the region, at the same place in it, the tone after it not heard
/// again.
#[test]
fn a_region_given_while_it_plays_past_it_goes_on_in_it() {
    let (_, mut app) = looped(click_then_tone(), default(), 15);
    let age = |app: &mut App| app.world_mut().query::<&Voice>().single(app.world()).unwrap().age;
    assert!((0.2..0.3).contains(&age(&mut app)), "in its tone: {}", age(&mut app));
    let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load("sound.wav");
    let with_region = SoundFile::read(click_then_tone(), &SoundImport { loop_region: region(0.1, 0.2), ..default() }).unwrap();
    app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, with_region);
    left_of(&mut app, 6); // the old one fades out
    assert!((0.1..0.2).contains(&age(&mut app)), "{}", age(&mut app));
    let left = left_of(&mut app, 40);
    let clicks = clicks(&left);
    assert!(clicks.len() >= 5 && gaps(&clicks).iter().all(|gap| *gap == 4410), "{clicks:?}");
    let loudest = left[clicks[0]].abs();
    assert!(left.iter().enumerate().all(|(nth, sample)| sample.abs() < loudest * 0.1 || clicks.iter().any(|click| click.abs_diff(nth) < 16)));
}

/// A sound that doesn't loop, or repeats with a pause, is heard whole each time.
#[test]
fn a_region_is_only_for_a_loop() {
    let mut app = listening();
    let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load("sound.wav");
    let file = SoundFile::read(click_then_tone(), &SoundImport { loop_region: region(0.1, 0.2), ..default() }).unwrap();
    app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, file);
    app.world_mut().spawn(KeepLoaded(handle));
    let once = place(&mut app, SoundSource { looping: false, ..SoundSource::ambient("sound.wav") }, Vec3::ZERO);
    let paused = place(&mut app, SoundSource { pause: [0.5, 0.5], ..SoundSource::ambient("sound.wav") }, Vec3::ZERO);
    let ages = |app: &mut App| -> Vec<(SoundPlace, f32)> { app.world_mut().query::<&Voice>().iter(app.world()).map(|voice| (voice.place, voice.age)).collect() };
    run(&mut app, 0.25);
    let now = ages(&mut app);
    assert!(now.iter().any(|(place, age)| *place == SoundPlace::On(once) && *age > 0.2), "{now:?}");
    run(&mut app, 0.5);
    let now = ages(&mut app);
    assert!(now.iter().all(|(place, _)| *place == SoundPlace::On(paused)), "once: over");
    assert!(now.iter().any(|(_, age)| *age > 0.2), "the one with a pause played whole: {now:?}");
}

// ---------------------------------------------------------------------------
// For tools: a time to start at, the header, the wave
// ---------------------------------------------------------------------------

/// Played from a time, it's heard from there, and its voice says where it is.
#[test]
fn a_sound_plays_from_a_time() {
    let mut app = listening();
    with_speakers(&mut app);
    let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load("sound.wav");
    let file = SoundFile::read(click_then_tone(), &SoundImport { loop_region: region(0.1, 0.2), ..default() }).unwrap();
    app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, file);
    app.world_mut().spawn(KeepLoaded(handle));
    let sound = |looping| SoundSource { looping, fade: 0.0, attenuation: None, ..SoundSource::ambient("sound.wav") };
    // From the tone, after the click: the tone at once, the click never.
    let voice = play_from(app.world_mut(), sound(false), SoundPlace::Everywhere, 0.15).unwrap();
    let left = left_of(&mut app, 6);
    assert!(left.iter().all(|sample| sample.abs() < 0.6), "no click");
    assert!(left.iter().any(|sample| sample.abs() > 0.2), "the tone at once");
    let time = app.world().get::<Voice>(voice).unwrap().time();
    assert!((0.15..0.3).contains(&time), "{time}");
    run(&mut app, 0.2);
    assert!(app.world().get_entity(voice).is_err(), "once: over at its end");
    left_of(&mut app, 6); // (what the speakers still had of it, faded out)
    // Past its end: nothing.
    let voice = play_from(app.world_mut(), sound(false), SoundPlace::Everywhere, 5.0).unwrap();
    assert!(left_of(&mut app, 3).iter().all(|sample| sample.abs() < 0.01));
    assert!(app.world().get_entity(voice).is_err());
    // Looping, past its region: round it, as it's heard.
    let voice = play_from(app.world_mut(), sound(true), SoundPlace::Everywhere, 0.25).unwrap();
    let clicks = clicks(&left_of(&mut app, 30));
    assert!(clicks.len() >= 3 && gaps(&clicks).iter().all(|gap| *gap == 4410), "{clicks:?}");
    let time = app.world().get::<Voice>(voice).unwrap().time();
    assert!((0.1..0.2).contains(&time), "{time}");
}

/// These samples of a left and a right channel at `rate` a second as a .wav file's bytes.
fn stereo_wav(rate: u32, left: &[f32], right: &[f32]) -> Vec<u8> {
    let samples: Vec<u8> = left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).flat_map(|sample| ((sample * 32767.0) as i16).to_le_bytes()).collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    file.extend(rate.to_le_bytes());
    file.extend((rate * 4).to_le_bytes());
    file.extend(b"\x04\0\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    file
}

#[test]
fn a_header_says_channels_rate_and_length() {
    use wave::SoundHeader;
    let mono = SoundHeader::of_bytes(wav(1.0, 440.0, 0.5).into()).unwrap();
    assert_eq!((mono.channels, mono.rate, mono.length), (1, RATE, Some(1.0)));
    let right = vec![0.0; 11_025];
    let stereo = stereo_wav(22_050, &tone(0..11_025, 440.0, 0.5), &right);
    let folder = std::env::temp_dir().join(format!("nos_sound_header_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("stereo.wav"), &stereo).unwrap();
    // Read from its file: its start only.
    let read = SoundHeader::read(&folder.join("stereo.wav")).unwrap();
    assert_eq!((read.channels, read.rate, read.length), (2, 22_050, Some(0.5)));
    assert_eq!(read.memory(SoundDecoding::WhenLoaded, 9), Some(11_025 * 8), "two channels of 4 bytes");
    assert_eq!(read.memory(SoundDecoding::WhilePlaying, 9), Some(9), "its file");
    // An .mp3 says how long it is only in a first frame some programs write; with a title before it too.
    let long = 400.0 * 1152.0 / 44_100.0;
    let counted = SoundHeader::of_bytes(mp3(&[(128, 400)], true).into()).unwrap();
    assert!(counted.rate == 44_100 && counted.length.is_some_and(|seconds| (seconds - long).abs() < 0.1), "{counted:?}");
    let titled: Vec<u8> = b"ID3\x03\0\0\0\0\x02\0".iter().copied().chain([0; 256]).chain(mp3(&[(128, 400)], true)).collect();
    std::fs::write(folder.join("titled.mp3"), &titled).unwrap();
    assert!(SoundHeader::read(&folder.join("titled.mp3")).unwrap().length.is_some());
    let guessed = SoundHeader::of_bytes(mp3(&[(128, 400)], false).into()).unwrap();
    assert_eq!((guessed.length, guessed.memory(SoundDecoding::WhenLoaded, 9)), (None, None));
    std::fs::write(folder.join("notes.wav"), "not a sound").unwrap();
    assert!(SoundHeader::read(&folder.join("notes.wav")).is_none() && SoundHeader::read(&folder.join("gone.wav")).is_none());
    let _ = std::fs::remove_dir_all(folder);
}

/// Each channel's own, at any zoom: all of it, a part, to the sample.
#[test]
fn a_wave_is_shown_per_channel_at_any_zoom() {
    use wave::SoundWave;
    let left = tone(0..22_050, 441.0, 0.5);
    let right: Vec<f32> = (0..22_050).map(|nth| if nth < 11_025 { 0.0 } else { 0.25 }).collect();
    let wave = SoundWave::read(stereo_wav(22_050, &left, &right)).unwrap();
    assert_eq!((wave.channels(), wave.rate(), wave.frames(), wave.length()), (2, 22_050, 22_050, 1.0));
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
    assert!(near(wave.columns(0, 0.0, 1.0, 1)[0], [-0.5, 0.5]));
    let right_half = wave.columns(1, 0.0, 1.0, 10);
    // (Those beside where it changes may take in a little of each other.)
    assert!(right_half[..4].iter().all(|part| near(*part, [0.0, 0.0])) && right_half[6..].iter().all(|part| near(*part, [0.25, 0.25])), "{right_half:?}");
    // To the sample, and outside it.
    let at = 1000.0 / 22_050.0;
    let samples = wave.columns(0, at, at + 4.0 / 22_050.0, 4);
    for (nth, part) in samples.iter().enumerate() {
        assert!(near(*part, [left[1000 + nth]; 2]), "{nth}: {part:?} {}", left[1000 + nth]);
    }
    assert_eq!(wave.columns(0, -2.0, -1.0, 2), vec![[0.0; 2]; 2]);
    assert_eq!(wave.columns(0, 2.0, 3.0, 1), vec![[0.0; 2]]);
    // A mono one has one channel.
    let mono = SoundWave::read(wav(0.5, 440.0, 0.5)).unwrap();
    assert_eq!((mono.channels(), mono.memory_unpacked()), (1, 22_050 * 8));
    assert!(SoundWave::read(b"not a sound".to_vec()).is_err());

    // Long: one loud sample is found in its part at every zoom, from the parts made beforehand.
    let mut frames = vec![Frame::ZERO; 10_000_000];
    frames[7_654_321] = Frame::new(0.9, -0.7);
    let wave = SoundWave::of(frames.into(), 48_000, 2);
    let seconds = wave.length();
    for count in [1, 7, 100, 1000, 100_000] {
        let parts = wave.columns(0, 0.0, seconds, count);
        let nth = (7_654_321.0 / 10_000_000.0 * count as f64) as usize;
        assert_eq!(parts[nth][1], 0.9, "{count}");
        let loud = parts.iter().filter(|part| part[1] > 0.0).count();
        assert!(loud <= 2, "{count}: in its part, or its neighbour's: {loud}");
        assert_eq!(wave.columns(1, 0.0, seconds, count)[nth][0], -0.7);
    }
}

// ---------------------------------------------------------------------------
// From game code: a voice's volume over a time, a group's, ducking

/// Game code's `ctx` (the sound group needs no actor of its own).
fn code(app: &mut App) -> crate::actor::ActorContext<'_> {
    crate::actor::ActorContext { ecs: app.world_mut(), entity: Entity::PLACEHOLDER }
}

fn gain(app: &App, voice: Entity) -> f32 {
    app.world().get::<Voice>(voice).map_or(-1.0, |v| v.heard.gain)
}

/// Heard everywhere, round and round, in `group`.
fn layer(group: &str) -> SoundSource {
    SoundSource { fade: 0.0, attenuation: None, group: group.into(), ..SoundSource::ambient("tone.wav") }
}

/// Layers of one piece: one brought down over a time and another up, both going on in
/// step, silent ones too; and the same asked of an object.
#[test]
fn a_voices_volume_goes_up_and_down_over_a_time_and_it_plays_on() {
    let mut app = listening();
    with_speakers(&mut app);
    app.update(); // into Play, which stops what played before
    let calm = code(&mut app).sound().play_with(layer(""), SoundPlace::Everywhere).unwrap();
    let tense = code(&mut app).sound().play_with(layer(""), SoundPlace::Everywhere).unwrap();
    code(&mut app).sound().set_volume(tense, 0.0, 0.0);
    app.update();
    assert_eq!((gain(&app, calm), gain(&app, tense)), (1.0, 0.0), "at once for 0 seconds");
    let full = record(&mut app, 20).0;
    assert!(full > 0.1, "{full}");

    code(&mut app).sound().set_volume(calm, 0.0, 1.0);
    code(&mut app).sound().set_volume(tense, 1.0, 1.0);
    run(&mut app, 0.5);
    let (a, b) = (gain(&app, calm), gain(&app, tense));
    assert!((a - 0.5).abs() < 0.03 && (b - 0.5).abs() < 0.03, "half way: {a} {b}");
    run(&mut app, 0.6);
    assert_eq!((gain(&app, calm), gain(&app, tense)), (0.0, 1.0), "there, and no further");
    let sound = |app: &mut App| (code(app).sound().is_playing(calm), code(app).sound().time(calm), code(app).sound().time(tense));
    let (playing, calm_at, tense_at) = sound(&mut app);
    assert!(playing && calm_at > 0.0 && (calm_at - tense_at).abs() < 1e-4, "silent, it goes on in step: {calm_at} {tense_at}");
    record(&mut app, 10); // (the speakers a moment behind)
    let heard = record(&mut app, 20).0;
    assert!((heard / full - 1.0).abs() < 0.1, "the speakers have only the one: {heard} {full}");
    code(&mut app).sound().set_volume(tense, 0.0, 0.0);
    record(&mut app, 10);
    assert!(record(&mut app, 20).0 < 1e-3, "nor that at 0");
    code(&mut app).sound().set_volume(calm, 1.0, 0.0);
    record(&mut app, 4);
    assert!((record(&mut app, 20).0 / full - 1.0).abs() < 0.1, "back where it got to");

    // A fade out goes from where it is.
    code(&mut app).sound().set_volume(calm, 0.5, 0.0);
    code(&mut app).sound().fade_out(calm, 0.5);
    run(&mut app, 0.25);
    assert!(gain(&app, calm) < 0.5 && gain(&app, calm) > 0.0, "{}", gain(&app, calm));
    run(&mut app, 0.4);
    assert_eq!(sound(&mut app), (false, 0.0, code(&mut app).sound().time(tense)), "gone: not playing, no time");

    // Of an object: what it plays.
    let source = place(&mut app, layer(""), Vec3::ZERO);
    run(&mut app, 0.2);
    code(&mut app).sound().set_volume(source, 0.25, 0.0);
    app.update();
    let voice = voices_of(app.world_mut(), source)[0];
    assert_eq!(app.world().get::<Voice>(voice).unwrap().volume(), 0.25);
    assert!(code(&mut app).sound().is_playing(source) && code(&mut app).sound().time(source) > 0.15);
    code(&mut app).sound().set_volume(source, f32::NAN, 0.0);
    app.update();
    assert_eq!(app.world().get::<Voice>(voice).unwrap().volume(), 1.0, "nonsense is its own volume");
    code(&mut app).sound().fade_out(source, 0.05);
    run(&mut app, 0.2);
    assert!(!code(&mut app).sound().is_playing(source) && code(&mut app).sound().time(source) == 0.0);

    // Started further on.
    let later = code(&mut app).sound().play_from(layer(""), SoundPlace::Everywhere, 0.3).unwrap();
    app.update();
    let at = code(&mut app).sound().time(later);
    assert!((0.3..0.35).contains(&at), "{at}");
    assert!(code(&mut app).sound().play_from(layer(""), SoundPlace::On(Entity::from_raw(9999)), 0.0).is_none(), "on nothing");
}

/// `sound.set_group_volume`: a group faded from code on top of Tools > Sound Volumes,
/// left alone, and forgotten when play stops.
#[test]
fn a_groups_volume_set_from_code_fades_and_is_forgotten_at_stop() {
    let mut app = listening();
    with_speakers(&mut app);
    with_groups(&mut app, 1.0);
    app.update();
    code(&mut app).sound().play_with(layer("Music"), SoundPlace::Everywhere).unwrap();
    record(&mut app, 4);
    let full = record(&mut app, 20).0;
    code(&mut app).sound().set_group_volume(" Music ", 0.0, 1.0);
    run(&mut app, 0.5);
    let half = code(&mut app).sound().group_volume("Music");
    assert!((half - 0.5).abs() < 0.03, "{half}");
    run(&mut app, 0.6);
    assert_eq!(code(&mut app).sound().group_volume("Music"), 0.0);
    record(&mut app, 10);
    assert!(record(&mut app, 20).0 < 1e-3, "silent");
    assert_eq!(app.world().resource::<SoundVolumes>().group("Music"), 1.0, "Tools > Sound Volumes left as it was");
    code(&mut app).sound().set_group_volume("Music", 3.0, 0.0);
    app.update();
    assert_eq!(code(&mut app).sound().group_volume("Music"), 1.0, "at most 1");
    record(&mut app, 10);
    let again = record(&mut app, 20).0;
    assert!((again / full - 1.0).abs() < 0.1, "heard again: {again} {full}");

    code(&mut app).sound().set_group_volume("", 0.5, 0.0);
    app.update();
    assert_eq!(code(&mut app).sound().group_volume("Effects"), 0.5, "empty: the Default Group");
    assert_eq!(code(&mut app).sound().group_volume("Wind"), 1.0, "one never set");
    stop(&mut app);
    assert_eq!(code(&mut app).sound().group_volume("Effects"), 1.0, "forgotten at Stop");
}

/// A group that ducks others (Project Settings > Sound) has them go down while one of
/// its sounds is heard, at its pace, and back after its last one.
#[test]
fn a_group_ducks_others_while_its_sounds_are_heard() {
    use crate::project::{ProjectSettings, ProjectSound, ProjectSoundGroup, SoundDucking};
    let mut app = listening();
    with_speakers(&mut app);
    let ducks = |names: &[&str], volume: f32| SoundDucking { groups: names.iter().map(|n| n.to_string()).collect(), volume, fade_in: 0.1, fade_out: 0.5 };
    let group = |name: &str, ducking: SoundDucking| ProjectSoundGroup { name: name.into(), reverb: false, ducking, ..default() };
    let groups = vec![
        group("Music", default()),
        group("Ambience", default()),
        group("Stingers", ducks(&["Music", "Stingers", " "], 0.25)),
        group("Voice", ducks(&["Music", "Ambience"], 0.5)),
    ];
    app.insert_resource(ProjectSettings { sound: ProjectSound { groups, ..default() }, ..default() });
    let mix = |app: &App, name: &str| app.world().resource::<SoundGroupLevels>().ducked(name);
    app.update();
    code(&mut app).sound().play_with(layer("Music"), SoundPlace::Everywhere).unwrap();
    record(&mut app, 4);
    let full = record(&mut app, 20).0;

    // A quiet stinger, so the speakers have mostly the music.
    let stinger = SoundSource { volume: 0.01, ..SoundSource { looping: false, ..layer("Stingers") } };
    code(&mut app).sound().play_with(stinger.clone(), SoundPlace::Everywhere).unwrap();
    run(&mut app, 0.05);
    let going = mix(&app, "Music");
    assert!(going < 1.0 && going > 0.25, "on its way down: {going}");
    run(&mut app, 0.1);
    assert_eq!((mix(&app, "Music"), mix(&app, "Stingers"), mix(&app, "Ambience")), (0.25, 1.0, 1.0), "not itself, nor another");
    record(&mut app, 6);
    let ducked = record(&mut app, 12).0;
    assert!((ducked / full - 0.25).abs() < 0.06, "the speakers' music a quarter: {ducked} {full}");
    run(&mut app, 0.25); // the stinger's 0.5 s are over
    let back = mix(&app, "Music");
    assert!(back > 0.25 && back < 1.0, "coming back: {back}");
    run(&mut app, 0.6);
    assert_eq!(mix(&app, "Music"), 1.0, "back");
    assert!(app.world().resource::<SoundGroupLevels>().ducked.is_empty(), "and forgotten");

    // One not heard ducks nothing. Two that duck it: the lower wins.
    let silent = code(&mut app).sound().play_with(SoundSource { volume: 0.0, ..layer("Voice") }, SoundPlace::Everywhere);
    run(&mut app, 0.2);
    assert!(silent.is_some() && mix(&app, "Ambience") == 1.0, "a silent one");
    code(&mut app).sound().play_with(SoundSource { looping: false, ..layer("Voice") }, SoundPlace::Everywhere);
    code(&mut app).sound().play_with(stinger, SoundPlace::Everywhere);
    run(&mut app, 0.2);
    assert_eq!((mix(&app, "Music"), mix(&app, "Ambience")), (0.25, 0.5));
}

