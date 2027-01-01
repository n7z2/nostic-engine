//! A game's C++ as a library of its own: the Apartment's, built by CMake as any
//! game's is, and the libraries build.rs makes from tests/dll/GameProbe.cpp in
//! other ways (a debug build, an older API, a class that throws, one needing a
//! DLL beside it or one that's gone, one changed for Hot Reload). Windows only,
//! as the probes are built with Visual C++ (rule 12).
#![cfg(windows)]

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use bevy::prelude::*;
use nos_engine::{
    actor::{
        cpp::{
            cpp_game_file, load_cpp_game_library, project_cpp_files, reload_cpp_game, CppAppExt, CppBuild,
            CppGameFailure, CppGameLibraries, CppHotReload, CppHotReloadReport, CppReloadOutcome,
        },
        ActorData, ActorRegistry, DataAsset, DataAssets, DataRegistry, DataText,
    },
    level::{spawn_object, LevelObjectData, ObjectKind, Tags},
    testing::{run, stop, test_app},
    EngineMode,
};
use apartment_tests::{open_the_apartment, test_app_with, GamePlugin};

extern "C" {
    /// The test-only C++ classes in tests/cpp/Thrower.cpp.
    fn thrower_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
}

fn probe(name: &str) -> PathBuf {
    PathBuf::from(env!("NOS_TEST_LIBRARIES")).join(format!("{name}.dll"))
}

#[test]
fn the_apartment_is_a_library_of_its_own() {
    let project = open_the_apartment();
    assert_eq!(project_cpp_files(&project), [cpp_game_file("Apartment")], "what its CMakeLists.txt names");
    let game = load_cpp_game_library(&cpp_game_file("Apartment")).unwrap();
    assert!(game.file.ends_with("Binaries/Apartment.dll"), "{}", game.file.display());
    let expected = [
        "Camcorder", "CctvOverlay", "Clock", "Credits", "Cutscene", "Door", "Ending", "EventZone", "Flashlight", "FloatUpDown", "GlowSwitch", "Hands", "Inventory",
        "Keypad", "LoadingScreen", "MainMenu", "MoveBetweenPoints", "Music", "NightPassing", "Notice", "OpenClose", "PauseMenu", "Pickup",
        "PlayerCharacter", "RoomSwitch", "SaveSlot", "ScreenOptions", "Spin", "Stalker", "Subtitles",
    ];
    assert_eq!(game.classes, expected);
    assert_eq!(game.data_kinds, ["Item", "NoticeText"], "its kinds of data, not classes");
    // Whichever build was made last (cargo's RelWithDebInfo, or Visual Studio's
    // Debug): the tests have debug checks, so no note either way.
    assert_eq!(game.note, None);

    // The editor and the game load it with the project: its classes are
    // there, with their tooltips from the headers' comments, and nothing's wrong.
    let app = test_app_with(60.0, GamePlugin);
    let libraries = &app.world().resource::<CppGameLibraries>().0;
    assert!(matches!(libraries.as_slice(), [Ok(_)]), "{libraries:?}");
    let registry = app.world().resource::<ActorRegistry>();
    assert!(expected.iter().all(|class| registry.0.contains_key(*class)));
    assert_eq!(registry.0["Door"].info["angle"].tooltip, "Degrees it opens.", "Door.h's comment");
    let item = &app.world().resource::<DataRegistry>().0["Item"].fields;
    assert_eq!(item.info("name").tooltip, "As the player reads it.", "Item.h's comment");
    assert!(!registry.0.contains_key("Item"));
}

/// The Apartment's data assets: each of a kind its C++ has, every field one of
/// that kind's, every file it names there, and something to show in the inventory.
#[test]
fn the_apartments_data_assets_are_whole() {
    open_the_apartment();
    let app = test_app_with(60.0, GamePlugin);
    let kinds = &app.world().resource::<DataRegistry>().0;
    let folder = nos_engine::asset_root().join("Items");
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&folder).unwrap().flatten() {
        // Their models can be beside them.
        if !entry.file_name().to_string_lossy().ends_with(".data.ron") {
            continue;
        }
        let asset = DataAsset::load(&entry.path()).unwrap();
        let fields = &kinds[&asset.kind].fields;
        assert!(asset.fields.iter().all(|(name, value)| fields.fits(name, value)), "{asset:?}");
        let text = |field: &str| asset.fields.get(field).map(|value| value.clone().into_rust::<String>().unwrap());
        let shown: Vec<String> = ["picture", "model"].into_iter().filter_map(text).collect();
        assert!(!shown.is_empty(), "{asset:?} has neither a picture nor a model");
        for path in shown {
            assert!(nos_engine::asset_root().join(&path).is_file(), "{path}");
        }
        names.push(text("name").unwrap());
        // Saved by the engine, the file is as it was.
        let copy = std::env::temp_dir().join(format!("nos_item_{}.data.ron", std::process::id()));
        asset.save(&copy).unwrap();
        let lines = |path: &Path| std::fs::read_to_string(path).unwrap().replace("\r\n", "\n").trim_end().to_owned();
        assert_eq!(lines(&copy), lines(&entry.path()));
        let _ = std::fs::remove_file(copy);
    }
    names.sort();
    assert_eq!(names, ["Bedroom Key", "Video Tape"]);
}

/// Edited as the editor does it, only what's changed is written in the tape's file.
#[test]
fn the_apartments_tape_keeps_its_layout_when_its_edited() {
    open_the_apartment();
    let text = std::fs::read_to_string(nos_engine::asset_root().join("Items/Video Tape.data.ron")).unwrap();
    let mut tape = DataText::from_text(text.as_str()).unwrap();
    let mut other = DataAsset::new("Item");
    other.set("name", "\"Old Tape\"").unwrap();
    other.set("weight", "2.5").unwrap();
    tape.set("name", other.fields.get("name")).unwrap();
    assert_eq!(tape.text(), text.replace("\"Video Tape\"", "\"Old Tape\""));
    tape.set("weight", other.fields.get("weight")).unwrap();
    let lines: Vec<&str> = tape.text().lines().filter(|line| !line.contains("weight")).collect();
    assert_eq!(lines, text.replace("\"Video Tape\"", "\"Old Tape\"").lines().collect::<Vec<_>>());
    tape.set("weight", None).unwrap();
    let was = DataAsset::from_text(&text).unwrap();
    tape.set("name", was.fields.get("name")).unwrap();
    assert_eq!(tape.text(), text, "to the letter");
}

#[test]
fn a_game_library_built_otherwise_loads_or_says_why() {
    let release = load_cpp_game_library(&probe("GameProbe")).unwrap();
    assert_eq!((release.classes.as_slice(), release.build), (&["Probe".to_string()][..], CppBuild::Release));

    // A debug build loads (the tests are built with debug checks, so no note).
    let debug = load_cpp_game_library(&probe("GameProbeDebug")).unwrap();
    assert_eq!((debug.classes.as_slice(), debug.build, debug.note), (&["Probe".to_string()][..], CppBuild::Debug, None));

    let old = load_cpp_game_library(&probe("GameProbeOld")).unwrap_err();
    assert!(old.message.starts_with("it was built for engine API 1, and this engine's is"), "{old}");

    let throws = load_cpp_game_library(&probe("GameProbeThrows")).unwrap_err();
    assert_eq!(throws.message, "a C++ exception while making its classes: Probe: no fields today");

    // A DLL it needs is looked for beside the original, in its Binaries/ (the
    // copy that's loaded is elsewhere); one that isn't anywhere is said.
    let needs = load_cpp_game_library(&probe("GameProbeNeeds")).unwrap();
    assert_eq!(needs.classes, ["Probe"]);
    let orphan = load_cpp_game_library(&probe("GameProbeOrphan")).unwrap_err();
    assert!(orphan.message.starts_with("a DLL it needs wasn't found. One the game ships goes in Binaries/"), "{orphan}");

    // In an app: logged and kept for the editor, the app goes on without it.
    let mut app = test_app(60.0);
    app.load_cpp_game(probe("GameProbeOld")).load_cpp_game(probe("Nothing"));
    let libraries = &app.world().resource::<CppGameLibraries>().0;
    assert!(matches!(libraries.as_slice(), [Err(_), Err(_)]), "{libraries:?}");
    assert!(libraries[1].as_ref().unwrap_err().message.contains("isn't there"));
    assert!(!app.world().resource::<ActorRegistry>().0.contains_key("Probe"));
}

#[test]
fn a_class_whose_constructor_throws_is_left_out() {
    let mut app = test_app(60.0);
    app.add_cpp_game(thrower_test_classes);
    let registry = &app.world().resource::<ActorRegistry>().0;
    assert!(!registry.contains_key("Thrower"), "left out");
    assert!(registry.contains_key("Steady"), "the class beside it is there");
    let steady = LevelObjectData::new("Steady", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(ActorData::new("Steady"));
    spawn_object(app.world_mut(), &steady);
    run(&mut app, 0.1);
}

// --- Hot Reload ---

#[test]
fn kinds_of_data_are_made_again_too_and_their_files_kept() {
    let file = hot_library("data", "HotProbeData");
    let folder = file.parent().unwrap().join("assets");
    let gold = folder.join("Gold.data.ron");
    let mut badge = DataAsset::new("Badge");
    badge.set("title", r#""gold""#).unwrap();
    badge.set("rank", "3").unwrap();
    badge.save(&gold).unwrap();
    DataAsset::new("Medal").save(&folder.join("First.data.ron")).unwrap();
    build_as(&file, "GameProbe");
    let mut app = test_app(60.0);
    app.load_cpp_game(&file);
    app.world_mut().resource_mut::<DataAssets>().read_from(&folder);
    stop(&mut app);
    let mut actor = ActorData::new("Probe");
    actor.set("badge", r#""Gold.data.ron""#).unwrap();
    let data = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor);
    let placed = spawn_object(app.world_mut(), &data);
    play(&mut app);
    assert_eq!(started(&app, placed).0, ["A", "red", "gold 3"]);
    stop(&mut app);

    build_as(&file, "GameProbeB");
    let CppReloadOutcome::Reloaded { data_kinds, data_kinds_gone, fields_gone, classes_gone, .. } =
        reload_cpp_game(app.world_mut(), &file)
    else {
        panic!("B loads")
    };
    assert_eq!((data_kinds, data_kinds_gone), (vec!["Badge".to_string()], vec!["Medal".to_string()]));
    assert_eq!(fields_gone, ["Probe.colour_name", "Badge.rank"]);
    assert!(classes_gone.is_empty());
    assert!(!app.world().resource::<DataRegistry>().0.contains_key("Medal"));
    assert_eq!(copies_loaded(&file), 1, "the old library unloaded: no data of it was left");
    play(&mut app);
    assert_eq!(started(&app, placed).0, ["B", "gold tin"], "the new field, by default");
    assert_eq!(DataAsset::load(&gold).unwrap(), badge, "the file keeps the field that's gone");

    // While playing it waits, and the values are read on as they were.
    build_as(&file, "GameProbe");
    assert!(matches!(reload_cpp_game(app.world_mut(), &file), CppReloadOutcome::WaitsForPlayToStop));
    run(&mut app, 0.1);
    stop(&mut app);
    reload_cpp_game(app.world_mut(), &file);
    play(&mut app);
    assert_eq!(started(&app, placed).0, ["A", "red", "gold 3"], "and it's there again");
    drop(app);
    assert_eq!(copies_loaded(&file), 0, "unloaded with the app, though it was playing");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// `name.dll` in a folder of its own for the test `test`, as a game's
/// `Binaries/` (each test its own name: their copies are counted).
fn hot_library(test: &str, name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nos_hot_reload_{test}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{name}.dll"))
}

/// Writes `bytes` at `file` as a build would, then has it written a while
/// ago: it's whole (CPP_GAME_SETTLE), and differs from what was there.
fn write_built(file: &Path, bytes: &[u8]) {
    std::fs::write(file, bytes).unwrap();
    let written = std::fs::File::options().write(true).open(file).unwrap();
    written.set_modified(SystemTime::now() - Duration::from_secs(5)).unwrap();
}

/// The probe library built as `probe` (GameProbe, GameProbeB...) put at `file`.
fn build_as(file: &Path, probe_name: &str) {
    write_built(file, &std::fs::read(probe(probe_name)).unwrap());
}

/// How many copies of `file` this program has loaded now: Windows can't
/// delete a library while it's loaded, and one is deleted as it's unloaded.
fn copies_loaded(file: &Path) -> usize {
    let stem = file.file_stem().unwrap().to_string_lossy();
    let ours = format!("{stem}-{}-", std::process::id());
    let dir = std::env::temp_dir().join("nos_game_code");
    std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&ours)).count()
}

fn play(app: &mut App) {
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    run(app, 0.1);
}

/// A placed Probe, as the level saved it: its speed and colour set.
fn place_probe(app: &mut App) -> Entity {
    let mut actor = ActorData::new("Probe");
    actor.set("speed", "5.0").unwrap();
    actor.set("colour_name", r#""blue""#).unwrap();
    let data = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor);
    spawn_object(app.world_mut(), &data)
}

/// What the Probe did as play started: its tags, where it went.
fn started(app: &App, placed: Entity) -> (Vec<String>, Vec3) {
    let tags = app.world().get::<Tags>(placed).map(|t| t.0.clone()).unwrap_or_default();
    (tags, app.world().get::<Transform>(placed).unwrap().translation)
}

fn reports(app: &mut App) -> Vec<CppHotReloadReport> {
    app.world_mut().resource_mut::<Events<CppHotReloadReport>>().drain().collect()
}

#[test]
fn hot_reload_makes_the_classes_again_keeping_their_fields() {
    let file = hot_library("edit", "HotProbe");
    build_as(&file, "GameProbe");
    let mut app = test_app(60.0);
    app.load_cpp_game(&file);
    stop(&mut app);
    let placed = place_probe(&mut app);
    play(&mut app);
    assert_eq!(started(&app, placed), (vec!["A".to_string(), "blue".to_string()], Vec3::new(5.0, 0.0, 0.0)));
    stop(&mut app);
    assert_eq!(copies_loaded(&file), 1);

    // Built again, changed: a field gone, one added, a class more, another way of starting.
    build_as(&file, "GameProbeB");
    let CppReloadOutcome::Reloaded { classes, fields_gone, classes_gone, .. } = reload_cpp_game(app.world_mut(), &file)
    else {
        panic!("B loads")
    };
    assert_eq!(classes, ["Newcomer", "Probe"]);
    assert_eq!((fields_gone, classes_gone), (vec!["Probe.colour_name".to_string(), "Badge.rank".to_string()], vec![]));
    let fields = &app.world().get::<ActorData>(placed).unwrap().fields;
    assert_eq!(fields.keys().collect::<Vec<_>>(), ["speed"], "the speed kept, the colour dropped");
    let registry = app.world().resource::<ActorRegistry>();
    assert!(registry.0["Probe"].defaults.iter().any(|(name, _)| name == "height"), "the new field, with its default");
    assert!(registry.0.contains_key("Newcomer"));
    assert_eq!(copies_loaded(&file), 1, "the old library unloaded: nothing of it was left");
    play(&mut app);
    assert_eq!(started(&app, placed), (vec!["B".to_string()], Vec3::new(5.0, 7.0, 0.0)), "B's way, the speed kept");
    stop(&mut app);

    // A build that failed half-way, then one for another API: B stays.
    write_built(&file, b"half a library");
    let CppReloadOutcome::Failed(broken) = reload_cpp_game(app.world_mut(), &file) else { panic!("refused") };
    assert!(broken.message.contains("isn't a library this computer can load"), "{broken}");
    build_as(&file, "GameProbeOld");
    let CppReloadOutcome::Failed(old) = reload_cpp_game(app.world_mut(), &file) else { panic!("refused") };
    assert!(old.message.starts_with("it was built for engine API 1"), "{old}");
    assert_eq!(copies_loaded(&file), 1, "B, and nothing of those");
    play(&mut app);
    assert_eq!(started(&app, placed).0, ["B"], "still B");
    stop(&mut app);

    // Back to the first: the class it hasn't is gone, and the field B added.
    build_as(&file, "GameProbe");
    let CppReloadOutcome::Reloaded { fields_gone, classes_gone, .. } = reload_cpp_game(app.world_mut(), &file) else {
        panic!("A loads again")
    };
    assert_eq!((fields_gone, classes_gone), (vec!["Probe.height".to_string(), "Badge.metal".to_string()], vec!["Newcomer".to_string()]));
    assert!(!app.world().resource::<ActorRegistry>().0.contains_key("Newcomer"));
    drop(app);
    assert_eq!(copies_loaded(&file), 0, "unloaded with the app");
}

#[test]
fn a_changed_library_is_reloaded_once_whole_and_after_play() {
    let file = hot_library("watch", "HotProbeWatch");
    build_as(&file, "GameProbe");
    let mut app = test_app(60.0);
    app.load_cpp_game(&file);
    app.world_mut().resource_mut::<CppHotReload>().watch = true;
    stop(&mut app);
    let placed = place_probe(&mut app);
    let look = || std::thread::sleep(Duration::from_millis(300));

    // Being written (a linker has it open): not yet, however old it looks.
    let bytes = std::fs::read(probe("GameProbeB")).unwrap();
    let mut writing = std::fs::File::create(&file).unwrap();
    std::io::Write::write_all(&mut writing, &bytes).unwrap();
    writing.set_modified(SystemTime::now() - Duration::from_secs(5)).unwrap();
    look();
    app.update();
    assert!(reports(&mut app).is_empty(), "a file being written isn't loaded");
    drop(writing);
    look();
    app.update();
    let done = reports(&mut app);
    assert!(matches!(done.as_slice(), [CppHotReloadReport { by_hand: false, outcome: CppReloadOutcome::Reloaded { .. }, .. }]), "{done:?}");
    assert!(app.world().resource::<ActorRegistry>().0.contains_key("Newcomer"));

    // Changed while playing: play goes on with what it had, and it's reloaded as play stops.
    play(&mut app);
    build_as(&file, "GameProbe");
    look();
    app.update();
    let waits = reports(&mut app);
    assert!(matches!(waits.as_slice(), [CppHotReloadReport { outcome: CppReloadOutcome::WaitsForPlayToStop, .. }]), "{waits:?}");
    run(&mut app, 0.5);
    assert!(reports(&mut app).is_empty(), "said once");
    assert_eq!(started(&app, placed).0, ["B"], "play goes on with B");
    assert_eq!(copies_loaded(&file), 1);
    stop(&mut app);
    let reloaded = reports(&mut app);
    assert!(matches!(reloaded.as_slice(), [CppHotReloadReport { outcome: CppReloadOutcome::Reloaded { .. }, .. }]), "{reloaded:?}");
    assert!(!app.world().resource::<ActorRegistry>().0.contains_key("Newcomer"));
    assert_eq!(copies_loaded(&file), 1, "B's objects were gone with play: B unloaded");

    // By hand (Build > C++ > Hot Reload), unchanged: loaded again all the same.
    app.world_mut().resource_mut::<CppHotReload>().reload_now();
    app.update();
    let by_hand = reports(&mut app);
    assert!(matches!(by_hand.as_slice(), [CppHotReloadReport { by_hand: true, outcome: CppReloadOutcome::Reloaded { .. }, .. }]), "{by_hand:?}");
    assert_eq!(copies_loaded(&file), 1);
    play(&mut app);
    assert_eq!(started(&app, placed).0, ["A", "red"], "A, the colour gone with B: its default");
}

/// The classes the libraries list says `file` has now, or why it has none.
fn listed(app: &App, file: &Path) -> Result<Vec<String>, CppGameFailure> {
    match app.world().resource::<CppGameLibraries>().get(file).expect("listed") {
        Ok(game) => Ok(game.classes.clone()),
        Err(error) => Err(error.failure),
    }
}

#[test]
fn a_class_whose_constructor_throws_in_a_reload_is_said_to_be_left_out() {
    let file = hot_library("ctor", "HotProbeCtor");
    build_as(&file, "GameProbe");
    let mut app = test_app(60.0);
    app.load_cpp_game(&file);
    stop(&mut app);
    let placed = place_probe(&mut app);
    build_as(&file, "GameProbeBThrows");
    let CppReloadOutcome::Reloaded { classes, classes_gone, left_out, .. } = reload_cpp_game(app.world_mut(), &file) else {
        panic!("B loads, but for Probe")
    };
    assert_eq!(classes, ["Newcomer"]);
    assert_eq!((classes_gone, left_out), (vec![], vec!["Probe".to_string()]), "not gone: its constructor threw");
    assert!(!app.world().resource::<ActorRegistry>().0.contains_key("Probe"));
    assert!(app.world().get::<ActorData>(placed).unwrap().fields.contains_key("colour_name"), "its objects keep their data");
    // Built again without the mistake: back, the data kept.
    build_as(&file, "GameProbe");
    let CppReloadOutcome::Reloaded { classes, left_out, .. } = reload_cpp_game(app.world_mut(), &file) else { panic!("A loads") };
    assert_eq!((classes, left_out), (vec!["Probe".to_string()], vec![]));
    play(&mut app);
    assert_eq!(started(&app, placed).0, ["A", "blue"]);
}

#[test]
fn the_libraries_list_follows_each_reload() {
    let file = hot_library("listed", "HotProbeListed");
    let mut app = test_app(60.0);
    // Not built yet as the editor starts.
    app.load_cpp_game(&file);
    assert_eq!(listed(&app, &file), Err(CppGameFailure::Missing));
    app.world_mut().resource_mut::<CppHotReload>().watch = true;
    stop(&mut app);
    // Then built (the editor's Build C++): loaded, listed.
    build_as(&file, "GameProbe");
    std::thread::sleep(Duration::from_millis(300));
    app.update();
    assert!(matches!(reports(&mut app).as_slice(), [CppHotReloadReport { outcome: CppReloadOutcome::Reloaded { .. }, .. }]));
    assert_eq!(listed(&app, &file), Ok(vec!["Probe".to_string()]));
    assert!(app.world().resource::<ActorRegistry>().0.contains_key("Probe"));
    // Built for another API: that's refused, and the list still says what's in use.
    build_as(&file, "GameProbeOld");
    let CppReloadOutcome::Failed(old) = reload_cpp_game(app.world_mut(), &file) else { panic!("refused") };
    assert_eq!(old.failure, CppGameFailure::OtherVersion);
    assert_eq!(listed(&app, &file), Ok(vec!["Probe".to_string()]), "A is still the one in use");
    build_as(&file, "GameProbeB");
    reload_cpp_game(app.world_mut(), &file);
    assert_eq!(listed(&app, &file), Ok(vec!["Newcomer".to_string(), "Probe".to_string()]));
    assert_eq!(app.world().resource::<CppGameLibraries>().0.len(), 1, "one line for the file");
}

#[test]
fn a_reload_asked_while_the_file_is_written_says_so_once_and_one_dated_ahead_loads() {
    let file = hot_library("asked", "HotProbeAsked");
    build_as(&file, "GameProbe");
    let mut app = test_app(60.0);
    app.load_cpp_game(&file);
    stop(&mut app);
    let look = || std::thread::sleep(Duration::from_millis(300));

    // Asked by hand (Build > C++ > Hot Reload) while a linker writes it: said once, then waits.
    let bytes = std::fs::read(probe("GameProbeB")).unwrap();
    let mut writing = std::fs::File::create(&file).unwrap();
    std::io::Write::write_all(&mut writing, &bytes).unwrap();
    app.world_mut().resource_mut::<CppHotReload>().reload_now();
    app.update();
    let waits = reports(&mut app);
    assert!(matches!(waits.as_slice(), [CppHotReloadReport { by_hand: true, outcome: CppReloadOutcome::WaitsForFile, .. }]), "{waits:?}");
    for _ in 0..3 {
        look();
        app.update();
    }
    assert!(reports(&mut app).is_empty(), "said once");
    // Written, and dated an hour ahead (another computer's clock): loaded all the same.
    writing.set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
    drop(writing);
    look();
    app.update();
    let done = reports(&mut app);
    assert!(matches!(done.as_slice(), [CppHotReloadReport { by_hand: true, outcome: CppReloadOutcome::Reloaded { .. }, .. }]), "{done:?}");
    assert!(app.world().resource::<ActorRegistry>().0.contains_key("Newcomer"));
}
