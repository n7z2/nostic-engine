use super::*;
use crate::{
    history::EditorHistory,
    import::tests::Desk,
    menu::{MenuCommand, MenuContext},
};

const FILE: &str = "Cutscenes/Intro.sequence.ron";

/// A sequence with a key on each kind of track.
const INTRO: &str = r#"(
    name: "Intro",
    length: 4.0,
    fps: 30.0,
    tracks: [(target: ["Door"], keys: [(time: 0.0, translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)), (time: 2.0, translation: (1.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0))])],
    camera_cuts: [(time: 0.0, camera: "Shot A"), (time: 2.0, camera: "Shot B", blend: 0.5)],
    sounds: [(time: 0.5, sound: "Sounds/line.wav", object: "Man", volume: 1.0)],
    subtitles: [(time: 0.5, text: "Who's there?", seconds: 1.5)],
    events: [(time: 3.0, object: "Lamp", event: "turn_off")],
)"#;

fn intro() -> Sequence {
    Sequence::from_text(INTRO).unwrap()
}

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

/// The intro's file, open in the tab.
fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    desk.app.init_resource::<ActiveSequence>().init_resource::<EditorHistory>();
    std::fs::create_dir_all(desk.root.join("Cutscenes")).unwrap();
    std::fs::write(desk.root.join(FILE), INTRO).unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, FILE);
    desk.draw(vec![], draw);
    desk
}

fn file(desk: &Desk) -> Sequence {
    Sequence::load_ron(&desk.root.join(FILE)).unwrap()
}

fn shown(desk: &Desk) -> Sequence {
    desk.app.world().resource::<ActiveSequence>().sequence.clone()
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

/// Where the first text with `what` in it is drawn.
fn place(desk: &mut Desk, what: &str) -> egui::Rect {
    let drawn = desk.draw(vec![], draw);
    drawn.iter().find(|(text, _)| text.contains(what)).unwrap_or_else(|| panic!("no {what}: {drawn:?}")).1
}

/// Where the ruler writes `seconds` ("2 s"), not another field that says it.
fn on_ruler(desk: &mut Desk, seconds: &str) -> egui::Rect {
    let drawn = desk.draw(vec![], draw);
    let ruler = drawn.iter().find(|(text, _)| text.ends_with("Intro")).expect("the ruler names the sequence").1;
    let found = drawn.iter().find(|(text, rect)| text == seconds && (rect.center().y - ruler.center().y).abs() < 12.0);
    found.unwrap_or_else(|| panic!("no {seconds} on the ruler: {drawn:?}")).1
}

/// The mouse pressed at `from`, moved to `to` and let go there.
fn drag(desk: &mut Desk, from: egui::Pos2, to: egui::Pos2) {
    desk.press(from, true, draw);
    desk.draw(vec![egui::Event::PointerMoved(from.lerp(to, 0.5))], draw);
    desk.draw(vec![egui::Event::PointerMoved(to)], draw);
    desk.press(to, false, draw);
    desk.draw(vec![], draw);
}

#[test]
fn its_tracks_are_rows_camera_cuts_first_then_each_object_with_its_own() {
    let sequence = intro();
    let shown = rows(&sequence, &[]);
    let object = |name: &str| name.to_owned();
    assert_eq!(
        shown,
        vec![
            Track::CameraCuts,
            Track::Subtitles,
            Track::Object(object("Door")),
            Track::Move(object("Door")),
            Track::Object(object("Man")),
            Track::ObjectSounds(object("Man")),
            Track::Object(object("Lamp")),
            Track::Events(object("Lamp")),
        ]
    );
    assert_eq!(keys_of(&sequence, &Track::CameraCuts), [Key::Cut(0), Key::Cut(1)]);
    assert_eq!(keys_of(&sequence, &Track::Move(object("Door"))), [Key::Move(0, 0), Key::Move(0, 1)]);
    assert_eq!(keys_of(&sequence, &Track::Events(object("Lamp"))), [Key::Event(0)]);
    assert_eq!(track_of(&sequence, Key::Sound(0)), Some(Track::ObjectSounds(object("Man"))));
    // A camera cut lasts to the next one, the last to the end; a line for its seconds.
    assert_eq!(ends(&sequence, &Track::CameraCuts, &[Key::Cut(0), Key::Cut(1)]), [Some(2.0), Some(4.0)]);
    assert_eq!(ends(&sequence, &Track::Subtitles, &[Key::Subtitle(0)]), [Some(2.0)]);

    // Added tracks show before they have keys; an object comes with its Move track.
    let (mut sequence, mut added) = (Sequence::default(), Vec::new());
    add_track(&mut sequence, &mut added, Track::Sounds);
    add_track(&mut sequence, &mut added, Track::Object(object("Man")));
    add_track(&mut sequence, &mut added, Track::Animation(object("Man")));
    assert_eq!(rows(&sequence, &added), [Track::Sounds, Track::Object(object("Man")), Track::Move(object("Man")), Track::Animation(object("Man"))]);
    assert_eq!(sequence.tracks.len(), 1, "the Move track is in the file, with no keys");
    delete_track(&mut sequence, &mut added, &Track::Object(object("Man")));
    assert_eq!(rows(&sequence, &added), [Track::Sounds]);
}

#[test]
fn keys_are_added_on_frames_moved_kept_in_order_and_deleted() {
    let mut sequence = intro();
    let door = Track::Move("Door".into());
    let at = Transform::from_xyz(5.0, 0.0, 0.0);
    let key = add_key(&mut sequence, &door, 1.01, &Defaults { transform: Some(at), ..default() }).unwrap();
    assert_eq!(key, Key::Move(0, 1), "between the two");
    assert_eq!(time_of(&sequence, key), Some(1.0), "on a frame of 30");
    assert_eq!(sequence.tracks[0].keys[1].translation, [5.0, 0.0, 0.0], "where the object is");
    // Added at a key's time, it replaces it.
    let again = add_key(&mut sequence, &door, 1.0, &Defaults { transform: Some(Transform::from_xyz(6.0, 0.0, 0.0)), ..default() });
    assert_eq!((again, sequence.tracks[0].keys.len()), (Some(Key::Move(0, 1)), 3));

    let cut = add_key(&mut sequence, &Track::CameraCuts, 3.0, &Defaults::default()).unwrap();
    assert_eq!(sequence.camera_cuts[2], CameraCut { time: 3.0, camera: "Shot B".into(), blend: 0.0 }, "the camera before it, with none to take");
    let cut2 = add_key(&mut sequence, &Track::CameraCuts, 3.5, &Defaults { camera: Some("Shot C".into()), ..default() }).unwrap();
    assert_eq!(sequence.camera_cuts[3].camera, "Shot C");
    let line = add_key(&mut sequence, &Track::Subtitles, 9.0, &Defaults::default()).unwrap();
    assert_eq!(time_of(&sequence, line), Some(4.0), "not past the end");

    // Dragged past the key after it: on a frame, and put in order as the drag ends.
    let mut chosen = vec![Key::Move(0, 0), cut];
    move_keys(&mut sequence, &[(Key::Move(0, 0), 0.0), (cut, 3.0)], 1.517);
    assert_eq!((time_of(&sequence, Key::Move(0, 0)), time_of(&sequence, cut)), (Some(46.0 / 30.0), Some(4.0)));
    sort_moves(&mut sequence, &mut chosen);
    let times: Vec<f32> = sequence.tracks[0].keys.iter().map(|key| key.time).collect();
    assert_eq!(times, [1.0, 46.0 / 30.0, 2.0]);
    assert_eq!(chosen[0], Key::Move(0, 1), "the chosen key followed");
    assert_eq!(sequence.tracks[0].keys[1].translation, [0.0, 0.0, 0.0]);

    delete_keys(&mut sequence, &[cut, cut2, Key::Move(0, 0)]);
    assert_eq!(sequence.camera_cuts.len(), 2);
    assert_eq!(sequence.tracks[0].keys.len(), 2);
}

#[test]
fn opened_it_shows_its_tracks_and_keys_and_a_key_added_is_written_once_let_go_of() {
    let mut desk = desk("timeline_add");
    assert_eq!(desk.state().open_tab, Some(EditorTab::Timeline));
    assert!(desk.state().timeline.has_keys(), "opened, it has the keys");
    for what in ["Camera Cuts", "Subtitles", "Door", "Move", "Man", "Lamp", "Shot A", "Shot B", "Who's there?", "turn_off", "line.wav", FILE] {
        assert!(says(&mut desk, what), "{what}");
    }
    // The Subtitles track chosen, Enter adds a line at the playhead.
    desk.app.world_mut().resource_mut::<ActiveSequence>().time = 3.0;
    let name = place(&mut desk, "Subtitles");
    desk.press(name.center(), true, draw);
    desk.press(name.center(), false, draw);
    assert_eq!(desk.state().timeline.track, Some(Track::Subtitles));
    let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: default() };
    desk.draw(vec![enter], draw);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk).subtitles.len(), 2, "written");
    assert_eq!(file(&desk).subtitles[1], SubtitleKey { time: 3.0, text: "New line".into(), seconds: 2.0 });
    assert_eq!(desk.state().timeline.chosen, [Key::Subtitle(1)], "the new key is chosen");
    assert!(says(&mut desk, "KEY") && says(&mut desk, "Text"), "its settings");
    assert_eq!(desk.state().tab_steps(), (Some("Add Key".into()), None));

    // Undo takes it back, in the file too; Redo puts it back.
    let root = desk.root.clone();
    undo_or_redo_in(desk.app.world_mut(), &root, false);
    assert_eq!(file(&desk).subtitles.len(), 1);
    assert_eq!(shown(&desk).subtitles.len(), 1);
    undo_or_redo_in(desk.app.world_mut(), &root, true);
    assert_eq!(file(&desk).subtitles.len(), 2);
    // Not the level's Undo while it has the keys; the level's once it's clicked.
    desk.state().level_has_keys();
    assert_eq!(desk.state().tab_steps(), (None, None));
}

#[test]
fn a_key_dragged_goes_along_the_timeline_on_frames_and_delete_deletes_the_chosen() {
    let mut desk = desk("timeline_drag");
    let (zero, two) = (on_ruler(&mut desk, "0 s"), on_ruler(&mut desk, "2 s"));
    let per_second = (two.left() - zero.left()) / 2.0;
    // The line's section, dragged a second on.
    let line = place(&mut desk, "Who's there?");
    drag(&mut desk, line.center(), line.center() + egui::vec2(per_second, 0.0));
    let time = file(&desk).subtitles[0].time;
    assert!((time - 1.5).abs() < 0.05, "{time}");
    assert_eq!((time * 30.0).round(), time * 30.0, "on a frame");
    assert_eq!(desk.state().timeline.chosen, [Key::Subtitle(0)]);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Move Keys"));

    // Ctrl and the event: both chosen; Delete deletes them.
    let event = place(&mut desk, "turn_off");
    let at = egui::pos2(event.left() - 9.0, event.center().y);
    desk.modifiers = egui::Modifiers { ctrl: true, ..default() };
    desk.draw(vec![egui::Event::PointerMoved(at)], draw);
    for pressed in [true, false] {
        desk.press(at, pressed, draw);
    }
    desk.modifiers = egui::Modifiers::NONE;
    assert_eq!(desk.state().timeline.chosen, [Key::Subtitle(0), Key::Event(0)]);
    let now = MenuContext::new(false, desk.app.world().resource(), desk.app.world().resource(), &default());
    assert_eq!(MenuCommand::Delete.why_not(&now), None, "Delete is the Timeline's");
    assert!(MenuCommand::Duplicate.why_not(&now).is_some(), "not the level's behind it");
    crate::menu::run(desk.app.world_mut(), MenuCommand::Delete);
    desk.draw(vec![], draw);
    assert!(file(&desk).subtitles.is_empty() && file(&desk).events.is_empty());
    assert!(!says(&mut desk, "turn_off"));
    assert_eq!(file(&desk).camera_cuts.len(), 2, "the rest as it was");

    // With no key chosen, Delete deletes the chosen track.
    desk.state().timeline.track = Some(Track::CameraCuts);
    crate::menu::run(desk.app.world_mut(), MenuCommand::Delete);
    desk.draw(vec![], draw);
    assert!(file(&desk).camera_cuts.is_empty());
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Delete Track"));
}

#[test]
fn the_ruler_moves_the_playhead_and_space_plays() {
    let mut desk = desk("timeline_play");
    let (zero, two) = (on_ruler(&mut desk, "0 s"), on_ruler(&mut desk, "2 s"));
    let at = egui::pos2(two.left() - 3.0, zero.center().y);
    drag(&mut desk, egui::pos2(zero.left() - 3.0, zero.center().y), at);
    let active = desk.app.world().resource::<ActiveSequence>();
    assert!((active.time - 2.0).abs() < 0.05 && active.scrubbed && !active.playing, "{}", active.time);
    let space = egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: default() };
    desk.draw(vec![space], draw);
    assert!(desk.app.world().resource::<ActiveSequence>().playing);
    desk.click(icons::STOP, draw);
    let active = desk.app.world().resource::<ActiveSequence>();
    assert!(!active.playing && active.time == 0.0);
}

#[test]
fn a_sequence_put_there_by_a_bake_has_no_file_and_save_as_writes_one() {
    let mut desk = desk("timeline_bake");
    // As a clip baked in Properties puts its keys there.
    let baked = Sequence { name: "Walk_baked".into(), ..intro() };
    desk.app.world_mut().resource_mut::<ActiveSequence>().sequence = baked;
    assert!(says(&mut desk, "Walk_baked  not saved"));
    assert_eq!(desk.state().timeline.file, None);
    desk.click(&format!("{}  Save As", icons::FLOPPY_DISK), draw);
    desk.draw(vec![], draw);
    assert_eq!(desk.state().timeline.file.as_deref(), Some("Walk_baked.sequence.ron"));
    assert_eq!(Sequence::load_ron(&desk.root.join("Walk_baked.sequence.ron")).unwrap().name, "Walk_baked");
    assert_eq!(file(&desk).name, "Intro", "the one open before is as it was");
}

#[test]
fn moved_its_file_and_sounds_follow_and_deleted_it_closes() {
    let mut desk = desk("timeline_follow");
    follow_move(desk.app.world_mut(), "Sounds", "Voices");
    follow_move(desk.app.world_mut(), "Cutscenes/Intro.sequence.ron", "Cutscenes/Start.sequence.ron");
    assert_eq!(desk.state().timeline.file.as_deref(), Some("Cutscenes/Start.sequence.ron"));
    assert_eq!(shown(&desk).sounds[0].sound, "Voices/line.wav");
    assert!(says(&mut desk, "Cutscenes/Start.sequence.ron"), "not taken for another sequence");
    close_deleted(desk.app.world_mut(), "Cutscenes");
    assert_eq!(desk.state().timeline.file, None);
    assert!(says(&mut desk, "No tracks yet"));
}

#[test]
fn sequences_are_made_in_assets_and_only_their_sounds_are_paths() {
    let mut desk = desk("timeline_new");
    let root = desk.root.clone();
    let path = new_sequence_in(&root, "Cutscenes");
    assert_eq!(path, "Cutscenes/New Sequence.sequence.ron");
    assert_eq!(crate::content::kind_of(&path), ContentKind::Sequence);
    assert_eq!(crate::content::shown_name(&path, Some(ContentKind::Sequence)), "New Sequence");
    let made = Sequence::load_ron(&root.join(&path)).unwrap();
    assert!(made.tracks.is_empty() && made.camera_cuts.is_empty() && made.name == "New Sequence");
    assert_eq!(new_sequence_in(&root, "Cutscenes"), "Cutscenes/New Sequence2.sequence.ron", "the next name that's free");
    open_in(desk.app.world_mut(), &root, &path);
    assert_eq!(desk.state().timeline.file.as_deref(), Some(path.as_str()));

    // A sound moved is corrected in it; an object named like a folder isn't.
    let text = INTRO.replace("object: \"Man\"", "object: \"Sounds\"");
    let not = crate::references::NotPaths::default();
    assert_eq!(crate::references::uses_in(FILE, &text, "Sounds", &not), 1);
    let moved = crate::references::retarget(FILE, &text, "Sounds", "Voices", &not);
    let moved = Sequence::from_text(&moved).unwrap();
    assert_eq!((moved.sounds[0].sound.as_str(), moved.sounds[0].object.as_str()), ("Voices/line.wav", "Sounds"));
}

/// Makes a sequence in `folder` as Assets' New > Sequence does.
fn new_sequence_in(root: &Path, folder: &str) -> String {
    crate::content::new_sequence_asset(root, folder).unwrap()
}

#[test]
fn a_scrubbed_object_is_saved_where_it_was_and_goes_back_as_the_tab_closes_or_another_opens() {
    use bevy::ecs::system::RunSystemOnce;
    use nos_engine::{anim::sequence::drive_active_sequence, level::{collect_level, spawn_object, LevelObjectData, ObjectKind, Shape}};
    let mut desk = desk("timeline_restore");
    let root = desk.root.clone();
    let world = desk.app.world_mut();
    world.init_resource::<Time>();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<Image>>();
    world.init_resource::<Assets<nos_engine::prelude::NosMaterial>>();
    world.init_resource::<nos_engine::prelude::NosEnvironment>();
    let kind = ObjectKind::Primitive { shape: Shape::Cuboid { size: [1.0; 3] }, color: [1.0; 4], texture: None, vertex_color_is_lighting: true, glow: false, glow_brightness: 1.0 };
    let door = spawn_object(world, &LevelObjectData::new("Door", Transform::from_xyz(5.0, 0.0, 0.0), kind).with_static());
    let at = |world: &World| world.get::<Transform>(door).unwrap().translation;
    let scrub = |world: &mut World| {
        set_up(world, Some(2.0), None);
        world.run_system_once(drive_active_sequence).unwrap();
    };

    // Scrubbed to 2 s, it's where its key there has it; saved, it's where it was.
    scrub(world);
    assert_eq!(at(world), Vec3::new(1.0, 0.0, 0.0));
    let saved = collect_level(world, "Test").objects;
    assert_eq!(saved.iter().find(|o| o.name == "Door").unwrap().transform.translation, [5.0, 0.0, 0.0]);
    assert_eq!(at(world), Vec3::new(1.0, 0.0, 0.0), "still shown where the sequence has it");

    // The tab closed (or Play started: the same), it's back.
    closed(world);
    assert_eq!(at(world), Vec3::new(5.0, 0.0, 0.0));
    // Another sequence opened, back too.
    scrub(world);
    open_in(world, &root, FILE);
    assert_eq!(at(world), Vec3::new(5.0, 0.0, 0.0));
    // Its file deleted, back too.
    scrub(world);
    close_deleted(world, FILE);
    assert_eq!(at(world), Vec3::new(5.0, 0.0, 0.0));
}

#[test]
fn a_sound_deleted_with_another_in_its_place_is_that_one_in_it_held_and_in_its_steps() {
    let mut desk = desk("timeline_replaced");
    let root = desk.root.clone();
    // An undo step, and a change held, with the sound in both.
    change(desk.app.world_mut(), "Change Sequence", |_, sequence, _| sequence.length = 5.0);
    let_go(desk.app.world_mut(), &root);
    change(desk.app.world_mut(), "Change Sequence", |_, sequence, _| sequence.length = 6.0);
    retarget(desk.app.world_mut(), "Sounds/line.wav", "Sounds/other.wav");
    let sound = |sequence: &Sequence| sequence.sounds[0].sound.clone();
    assert_eq!(sound(&shown(&desk)), "Sounds/other.wav");
    let state = desk.state();
    let timeline = &state.timeline;
    assert_eq!(timeline.file.as_deref(), Some(FILE), "its own file isn't the sound's");
    assert_eq!(sound(timeline.held.as_ref().unwrap()), "Sounds/other.wav");
    assert_eq!(sound(&timeline.undo[0].sequence), "Sounds/other.wav");
}

#[test]
fn a_move_keys_time_typed_past_the_next_puts_it_after_that_one_in_the_file() {
    let mut desk = desk("timeline_typed_time");
    set_up(desk.app.world_mut(), Some(1.0), Some("Door/Move,0"));
    // Its Time box, on the side, typed in: from 0 s to past the key at 2 s.
    let drawn = desk.draw(vec![], draw);
    let label = drawn.iter().find(|(text, _)| text == "Time").expect("the key's Time").1;
    let field = drawn.iter().find(|(text, rect)| text == "0.0 s" && (rect.center().y - label.center().y).abs() < 6.0);
    let field = field.unwrap_or_else(|| panic!("no Time box: {drawn:?}")).1.center();
    desk.press(field, true, draw);
    desk.press(field, false, draw);
    desk.draw(vec![], draw);
    let all = egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
    desk.draw(vec![all, egui::Event::Text("3".into())], draw);
    let enter = |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: default() };
    desk.draw(vec![enter(true), enter(false)], draw);
    desk.draw(vec![], draw);
    let times: Vec<f32> = file(&desk).tracks[0].keys.iter().map(|key| key.time).collect();
    assert_eq!(times, [2.0, 3.0], "in order in the file");
    assert_eq!(desk.state().timeline.chosen, [Key::Move(0, 1)], "still the key typed in");
}
