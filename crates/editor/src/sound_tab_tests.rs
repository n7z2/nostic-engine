use nos_engine::{import::settings_file, sound::SoundFile};

use super::*;
use crate::import::tests::Desk;

const HUM: &str = "Meshes/hum.wav";
const RATE: u32 = 8000;

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

/// A .wav of 2 seconds at 8000 a second: in its left channel a tone, its right silent; or
/// one channel of the tone.
fn wav(stereo: bool) -> Vec<u8> {
    let channels: u16 = if stereo { 2 } else { 1 };
    let samples: Vec<u8> = (0..2 * RATE)
        .flat_map(|nth| {
            let tone = ((nth as f32 / RATE as f32 * 200.0 * std::f32::consts::TAU).sin() * 0.5 * 32767.0) as i16;
            if stereo { vec![tone, 0] } else { vec![tone] }
        })
        .flat_map(i16::to_le_bytes)
        .collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    file.extend(channels.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2 * u32::from(channels)).to_le_bytes());
    file.extend((2 * channels).to_le_bytes());
    file.extend(b"\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    file
}

/// The hum open in the tab, its wave made; with the engine's sound, but nothing heard (no
/// mixer: as in every test and hidden run).
fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    std::fs::write(desk.root.join(HUM), wav(true)).unwrap();
    let root = desk.root.to_string_lossy().into_owned();
    desk.app.add_plugins(AssetPlugin { file_path: root, ..default() }).init_asset::<SoundFile>().init_resource::<SoundPicker>().init_resource::<nos_engine::render::NosEnvironment>();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, HUM);
    made(&mut desk);
    desk
}

/// Frames go on until its wave is made (on another thread).
fn made(desk: &mut Desk) {
    for _ in 0..1000 {
        desk.draw(vec![], draw);
        if shown(desk).making.is_none() && shown(desk).wave.is_some() {
            desk.draw(vec![], draw);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("never made");
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

fn shown(desk: &mut Desk) -> &OpenSound {
    let sounds = &desk.app.world().resource::<EditorState>().sounds;
    &sounds.open[sounds.shown]
}

/// Where in the tab `seconds` are drawn, on its lanes or (`band`) its loop region's band.
fn at(desk: &mut Desk, seconds: f64, band: bool) -> egui::Pos2 {
    let one = shown(desk);
    let rect = one.drawn_at;
    let x = rect.left() + ((seconds - one.view.start) / one.view.span) as f32 * rect.width();
    egui::pos2(x, if band { rect.top() + RULER + BAND / 2.0 } else { rect.center().y + 40.0 })
}

/// A drag with the left button from `from` to `to`.
fn drag(desk: &mut Desk, from: egui::Pos2, to: egui::Pos2) {
    desk.press(from, true, draw);
    for nth in 1..=4 {
        desk.draw(vec![egui::Event::PointerMoved(from + (to - from) * nth as f32 / 4.0)], draw);
    }
    desk.press(to, false, draw);
    desk.draw(vec![], draw);
}

fn file(desk: &Desk) -> String {
    std::fs::read_to_string(settings_file(&desk.root.join(HUM))).unwrap_or_default().split_whitespace().collect()
}

fn region(desk: &mut Desk) -> Option<LoopRegion> {
    shown(desk).sound().loop_region
}

#[test]
fn it_shows_its_wave_per_channel_and_what_it_is() {
    let mut desk = desk("sound_about");
    for (what, row) in [("Length", "2.000 s, 16,000 samples"), ("Channels", "Stereo"), ("Rate", "8,000 Hz"), ("Memory", "125 KB"), ("File", "63 KB")] {
        assert!(says(&mut desk, what) && says(&mut desk, row), "{what}: {row}");
    }
    assert!(says(&mut desk, "Nothing uses it") && says(&mut desk, "L") && says(&mut desk, "R"));
    let lanes = &shown(&mut desk).columns.as_ref().unwrap().lanes;
    assert_eq!(lanes.len(), 2);
    assert!(lanes[0].iter().all(|[low, high]| *low < -0.4 && *high > 0.4), "the tone, left");
    assert!(lanes[1].iter().all(|part| *part == [0.0; 2]), "silence, right");
    // While It Plays: what it takes is its file.
    desk.click("When Loaded", draw);
    desk.click("While It Plays", draw);
    assert!(says(&mut desk, "63 KB") && !says(&mut desk, "125 KB"));
    // A mono one, read again once its file changes; and a level that uses it, as it's opened.
    std::fs::write(desk.root.join(HUM), wav(false)).unwrap();
    std::fs::write(desk.root.join("levels/Hall.level.ron"), format!("(sound: \"{HUM}\")")).unwrap();
    close(desk.app.world_mut(), HUM);
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, HUM);
    made(&mut desk);
    assert!(says(&mut desk, "Mono") && says(&mut desk, "Hall.level.ron"));
    assert_eq!(shown(&mut desk).columns.as_ref().unwrap().lanes.len(), 1);
}

/// The view is made of columns only when it changes; the wheel zooms where the mouse is, F
/// fits all of it again.
#[test]
fn the_wheel_zooms_in_time_and_f_fits_it_again() {
    let mut desk = desk("sound_zoom");
    desk.app.init_resource::<crate::preferences::Preferences>();
    let fit = shown(&mut desk).view;
    assert!(fit.fit && fit.start == 0.0 && fit.span == 2.0, "{fit:?}");
    let columns = |desk: &mut Desk| shown(desk).columns.as_ref().unwrap().of;
    let before = columns(&mut desk);
    desk.draw(vec![], draw);
    assert_eq!(columns(&mut desk), before, "nothing made again while nothing changes");
    let mouse = at(&mut desk, 1.5, false);
    desk.draw(vec![egui::Event::PointerMoved(mouse)], draw);
    desk.draw(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 400.0), modifiers: default() }], draw);
    for _ in 0..40 {
        desk.draw(vec![], draw); // (egui's wheel goes smoothly)
    }
    let zoomed = shown(&mut desk).view;
    assert!(!zoomed.fit && zoomed.span < 0.5 && zoomed.start > 1.0, "towards the mouse: {zoomed:?}");
    assert_ne!(columns(&mut desk), before);
    // To the sample at most.
    for _ in 0..10 {
        desk.draw(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 2000.0), modifiers: default() }], draw);
    }
    for _ in 0..40 {
        desk.draw(vec![], draw);
    }
    assert!((shown(&mut desk).view.span - FEWEST / f64::from(RATE)).abs() < 1e-9, "{:?}", shown(&mut desk).view);
    let event = |pressed| egui::Event::Key { key: egui::Key::F, physical_key: Some(egui::Key::F), pressed, repeat: false, modifiers: default() };
    desk.draw(vec![event(true), event(false)], draw);
    desk.draw(vec![], draw);
    assert!(shown(&mut desk).view.fit);
}

/// The loop region: a new one dragged along the band, its end and all of it moved, kept in its
/// settings file with the Import Settings tab's undo.
#[test]
fn the_loop_region_is_dragged_on_the_wave() {
    let mut desk = desk("sound_region");
    assert!(says(&mut desk, "No loop region"));
    let (from, to) = (at(&mut desk, 0.5, true), at(&mut desk, 1.5, true));
    drag(&mut desk, from, to);
    let made = region(&mut desk).unwrap();
    assert!((made.start - 0.5).abs() < 0.01 && (made.end - 1.5).abs() < 0.01, "{made:?}");
    assert!(file(&desk).starts_with("(loop_region:Some((start:0.5"), "{}", file(&desk));
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Loop Region"));
    // Its end, on the wave, never past the sound's end.
    let (end, past) = (at(&mut desk, made.end, false), at(&mut desk, 2.5, false));
    drag(&mut desk, end, past);
    assert_eq!(region(&mut desk).unwrap().end, 2.0);
    // All of it, by its middle on the band: as long as it was.
    let (middle, later) = (at(&mut desk, 1.0, true), at(&mut desk, 0.75, true));
    drag(&mut desk, middle, later);
    let moved = region(&mut desk).unwrap();
    assert!((moved.start - 0.25).abs() < 0.01 && (moved.end - moved.start - 1.5).abs() < 1e-6, "{moved:?}");
    // Each drag a step; the marker never moved by them.
    import_settings::undo_or_redo_in(desk.app.world_mut(), &desk.root.clone(), false);
    desk.draw(vec![], draw);
    assert_eq!(region(&mut desk).unwrap().end, 2.0);
    assert_eq!(shown(&mut desk).from, 0.0);
    for _ in 0..2 {
        import_settings::undo_or_redo_in(desk.app.world_mut(), &desk.root.clone(), false);
    }
    desk.draw(vec![], draw);
    assert_eq!((file(&desk), region(&mut desk)), (String::new(), None));
}

/// A click puts the marker there, and Play plays from it, round its loop region or once; it
/// stops when the tab is hidden or closed, and while the game plays it can't.
#[test]
fn it_plays_from_where_its_clicked_and_stops_with_the_tab() {
    let mut desk = desk("sound_play");
    let place = at(&mut desk, 1.25, false);
    desk.press(place, true, draw);
    desk.press(place, false, draw);
    assert!((shown(&mut desk).from - 1.25).abs() < 0.01, "{}", shown(&mut desk).from);
    let voice = |desk: &mut Desk| desk.state().sounds.preview.as_ref().map(|preview| preview.voice);
    let play = |desk: &mut Desk| desk.click(icons::PLAY, draw);
    play(&mut desk);
    let playing = voice(&mut desk).expect("played");
    let heard = desk.app.world().get::<Voice>(playing).unwrap();
    assert!((heard.time() - 1.25).abs() < 0.01 && heard.source().looping && heard.source().sound == HUM && heard.source().attenuation.is_none());
    assert!(says(&mut desk, icons::STOP), "Play is Stop while it plays");
    // Hidden: stopped.
    not_drawn(desk.app.world_mut());
    assert!(voice(&mut desk).is_none() && desk.app.world().get_entity(playing).is_err());
    // Once, closed: stopped.
    desk.click(icons::REPEAT, draw);
    play(&mut desk);
    let playing = voice(&mut desk).unwrap();
    assert!(!desk.app.world().get::<Voice>(playing).unwrap().source().looping);
    close(desk.app.world_mut(), HUM);
    assert!(voice(&mut desk).is_none() && desk.app.world().get_entity(playing).is_err());
    // Over by itself (the engine lets it go at its end): the marker where it was.
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, HUM);
    made(&mut desk);
    play(&mut desk);
    let playing = voice(&mut desk).unwrap();
    desk.app.world_mut().despawn(playing);
    desk.draw(vec![], draw);
    assert!(voice(&mut desk).is_none() && says(&mut desk, icons::PLAY));
    // Another sound shown from Assets: stopped.
    std::fs::write(desk.root.join("Meshes/drip.wav"), wav(false)).unwrap();
    play(&mut desk);
    let playing = voice(&mut desk).unwrap();
    open_in(desk.app.world_mut(), &root, "Meshes/drip.wav");
    assert!(voice(&mut desk).is_none() && desk.app.world().get_entity(playing).is_err());
    open_in(desk.app.world_mut(), &root, HUM);
    // Play starts: stopped, and not again until Stop.
    play(&mut desk);
    let playing = voice(&mut desk).unwrap();
    desk.app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    desk.app.update();
    desk.draw(vec![], draw);
    assert!(voice(&mut desk).is_none() && desk.app.world().get_entity(playing).is_err());
    play(&mut desk);
    assert!(voice(&mut desk).is_none(), "not while the game plays");
}

/// Delete and the like are never for the level behind it while it has the keys.
#[test]
fn the_level_behind_it_keeps_its_objects() {
    use crate::{history::EditorHistory, menu::{self, MenuCommand, MenuContext}};
    let mut desk = desk("sound_menu");
    desk.app.world_mut().init_resource::<EditorHistory>();
    let lamp = desk.app.world_mut().spawn((nos_engine::level::LevelObject(nos_engine::level::ObjectKind::Empty), Transform::default(), Name::new("Lamp"))).id();
    desk.state().selected.set([lamp]);
    let now = |desk: &Desk| MenuContext::new(false, desk.app.world().resource(), desk.app.world().resource(), &default());
    assert!(desk.state().asset_tab_has_keys() && desk.state().settings_with_keys() == Some(HUM));
    assert!(MenuCommand::Delete.why_not(&now(&desk)).is_some());
    menu::run(desk.app.world_mut(), MenuCommand::Delete);
    assert!(desk.app.world().get_entity(lamp).is_ok());
    desk.state().level_has_keys();
    assert!(!desk.state().asset_tab_has_keys() && MenuCommand::Delete.why_not(&now(&desk)).is_none());
}

#[test]
fn several_are_open_and_follow_their_files() {
    let mut desk = desk("sound_files");
    std::fs::write(desk.root.join("Meshes/drip.wav"), wav(false)).unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, "Meshes/drip.wav");
    made(&mut desk);
    assert!(says(&mut desk, "Hum") && says(&mut desk, "Drip"));
    follow_move(desk.app.world_mut(), HUM, "Meshes/old hum.wav");
    assert!(desk.state().sounds.settings_of("Meshes/old hum.wav").is_some());
    close_deleted(desk.app.world_mut(), "Meshes");
    assert!(desk.state().sounds.open.is_empty());
    assert!(says(&mut desk, "No sound is open"));
    // Not one that isn't a sound; one that can't be read says so.
    open_in(desk.app.world_mut(), &root, "Meshes/floor.glb");
    assert!(desk.state().sounds.open.is_empty() && desk.said("isn't a sound"));
    std::fs::write(desk.root.join("Meshes/broken.ogg"), "not a sound").unwrap();
    open_in(desk.app.world_mut(), &root, "Meshes/broken.ogg");
    for _ in 0..500 {
        if says(&mut desk, "isn't a sound the engine reads") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("not said");
}

/// A click on the loop region's ends or its middle changes nothing in it: it puts the marker
/// there. Only a drag past a click's distance moves them.
#[test]
fn a_click_on_the_loop_region_only_moves_the_marker() {
    let mut desk = desk("sound_region_click");
    let (from, to) = (at(&mut desk, 0.5, true), at(&mut desk, 1.5, true));
    drag(&mut desk, from, to);
    let made = region(&mut desk).unwrap();
    let written = file(&desk);
    let click = |desk: &mut Desk, place: egui::Pos2| {
        desk.press(place, true, draw);
        desk.press(place, false, draw);
        desk.draw(vec![], draw);
    };
    // On its end, on the wave and on the band; on its middle on the band.
    for place in [at(&mut desk, made.end, false), at(&mut desk, made.start, true), at(&mut desk, 1.0, true)] {
        click(&mut desk, place);
        assert_eq!((region(&mut desk), file(&desk)), (Some(made), written.clone()), "{place:?}");
    }
    assert!((shown(&mut desk).from - 1.0).abs() < 0.01, "the marker where the middle was clicked: {}", shown(&mut desk).from);
    // 3 points off its end: the marker there, the end as it was.
    let off = at(&mut desk, made.end, false) + egui::vec2(3.0, 0.0);
    click(&mut desk, off);
    assert_eq!(region(&mut desk), Some(made));
    let seconds = shown(&mut desk).view.span * 3.0 / f64::from(shown(&mut desk).drawn_at.width());
    assert!((shown(&mut desk).from - (made.end + seconds)).abs() < 0.005, "{}", shown(&mut desk).from);
    // A drag of its middle moves it by just as much, exactly as long.
    let (middle, later) = (at(&mut desk, 1.0, true), at(&mut desk, 1.2, true));
    drag(&mut desk, middle, later);
    let moved = region(&mut desk).unwrap();
    assert!((moved.start - 0.7).abs() < 0.01 && ((moved.end - moved.start) - (made.end - made.start)).abs() < 1e-12, "{moved:?}");
    // Those were the only steps: two undos and there's none.
    for _ in 0..2 {
        import_settings::undo_or_redo_in(desk.app.world_mut(), &desk.root.clone(), false);
    }
    desk.draw(vec![], draw);
    assert_eq!((file(&desk), region(&mut desk)), (String::new(), None));
}
