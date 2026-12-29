//! The game exe opens a project: the one `--project` names, or the one it's
//! beside, as a finished game is; one it can't open is said and nothing opens.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use nos_engine::{
    level::Level,
    project::PROJECT_FILE,
    standalone::{engine_version, StandaloneEvent, StandaloneGame, StandaloneRun, VERSION_FLAG},
};

/// A folder of this test's own, empty (every package's tests share the one above it).
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nos_game").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A small game in `dir`: its settings and its start level.
fn small_game(dir: &Path) {
    std::fs::create_dir_all(dir.join("assets/levels")).unwrap();
    std::fs::write(dir.join(PROJECT_FILE), "(levels: (start_level: \"levels/Hall.level.ron\"))").unwrap();
    Level::empty("Hall").save(&dir.join("assets/levels/Hall.level.ron")).unwrap();
}

/// Runs `game` by itself (hidden), without cargo's own folder to fall back on:
/// whether it ended well, and what it said.
fn run(game: &Path, args: &[&str], from: &Path) -> (bool, String) {
    let mut command = Command::new(game);
    command.env_remove("CARGO_MANIFEST_DIR").env_remove("BEVY_ASSET_ROOT").current_dir(from);
    let output = command.arg("--unattended").args(args).output().unwrap();
    let said = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).concat();
    (output.status.success(), said)
}

#[test]
fn a_project_that_cant_be_opened_is_said() {
    let dir = folder("cant-open");
    let game = Path::new(env!("CARGO_BIN_EXE_nos_game"));
    let cases: [(&[&str], &str); 4] = [
        (&["--project", "nowhere"], "There's no project folder"),
        (&["--project", "."], "isn't a project: it has no project.ron"),
        (&["--project"], "--project needs the project's folder after it"),
        // Beside its exe there's none either.
        (&[], "--project <the game's folder> starts another"),
    ];
    for (args, why) in cases {
        let (ended_well, said) = run(game, args, &dir);
        assert!(!ended_well && said.contains("Couldn't start the game: ") && said.contains(why), "{args:?}: {said}");
    }
    std::fs::write(dir.join(PROJECT_FILE), "(levels: oops)").unwrap();
    let (ended_well, said) = run(game, &["--project", "."], &dir);
    assert!(!ended_well && said.contains("Couldn't read ") && said.contains("project.ron: 1:"), "the place in it: {said}");
}

/// Needs a graphics card, as the game does.
#[cfg(windows)]
#[test]
fn a_game_opens_with_project_or_beside_its_exe() {
    let dir = folder("small-game");
    small_game(&dir.join("hall"));
    let exe = Path::new(env!("CARGO_BIN_EXE_nos_game"));
    let opens = |exe: &Path, args: &[&str], picture: &str| {
        let args = [args, &["--screenshot", picture, "--frames", "5"]].concat();
        let (ended_well, said) = run(exe, &args, &dir);
        assert!(ended_well && said.contains("Hall.level.ron"), "its start level: {said}");
        assert!(dir.join(picture).exists(), "{picture}, where it was run from: {said}");
    };
    opens(exe, &["--project", "hall"], "project.png");
    // A finished game: the same exe, renamed, beside its project.
    let finished = dir.join("hall").join(format!("Hall{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(exe, &finished).unwrap();
    opens(&finished, &[], "finished.png");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the editor's Play > In Its Own Program does, hidden: the program, the project
/// and the picture in folders with a space and other letters, two games at once, and
/// a level that isn't saved. Needs a graphics card, as the game does.
#[cfg(windows)]
#[test]
fn a_tool_starts_games_on_a_level_that_isnt_saved() {
    let dir = folder("own program é");
    let project = dir.join("Small Game");
    small_game(&project);
    let level_file = project.join("assets/levels/Hall.level.ron");
    let saved = std::fs::read_to_string(&level_file).unwrap();
    let program = dir.join("nos_game.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_nos_game"), &program).unwrap();
    let (ended_well, said) = run(&program, &[VERSION_FLAG], &dir);
    assert!(ended_well && said.trim() == engine_version(), "{said}");

    let start = |picture: &Path| {
        let mut level = Level::empty("Hall");
        level.objects.clear();
        StandaloneGame::start(StandaloneRun {
            program: program.clone(),
            project: project.clone(),
            level,
            data: [("Items/Tape.data.ron".into(), "(kind: \"No such kind\")".into())].into(),
            start_at: None,
            user_settings: Some(project.join("PlayedSettings.ron")),
            save_folder: None,
            more_args: ["--screenshot".into(), picture.into(), "--frames".into(), "5".into()].to_vec(),
            lightmaps: None,
            navigation: None,
        })
    };
    let pictures = [dir.join("one.png"), dir.join("two.png")];
    let mut games = pictures.each_ref().map(|picture| start(picture));
    let mut events = [Vec::new(), Vec::new()];
    let until = Instant::now() + Duration::from_secs(120);
    while games.iter().any(|game| !game.has_ended()) && Instant::now() < until {
        for (game, events) in games.iter_mut().zip(&mut events) {
            events.extend(game.poll());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    games.iter_mut().for_each(StandaloneGame::stop); // in time, they've ended
    for (events, picture) in events.iter().zip(&pictures) {
        assert_eq!(events[..], [StandaloneEvent::Started, StandaloneEvent::Closed]);
        assert!(picture.exists());
    }
    assert_eq!(std::fs::read_to_string(&level_file).unwrap(), saved);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A crash (the console's `crash` command) is written down in the player's folder for
/// the game, with the panic and the log's last lines, and the program ends with Rust's
/// code at once; an unattended run shows no message box (it would wait for its OK). Needs a
/// graphics card, as the game does.
#[cfg(windows)]
#[test]
fn a_crash_is_written_down_in_the_players_folder() {
    let dir = folder("crash");
    small_game(&dir.join("hall"));
    let player = dir.join("Local");
    let mut command = Command::new(env!("CARGO_BIN_EXE_nos_game"));
    command.env_remove("CARGO_MANIFEST_DIR").env_remove("BEVY_ASSET_ROOT").env("LOCALAPPDATA", &player).current_dir(&dir);
    // The picture at frame 300 ends it, should the command not crash it.
    let args = ["--unattended", "--project", "hall", "--run-commands", "crash@20", "--screenshot", "never.png", "--frames", "300"];
    let started = Instant::now();
    let output = command.args(args).output().unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(101), "{said}");
    // Not when the hidden window next gets a message from Windows (minutes later).
    assert!(started.elapsed() < Duration::from_secs(90), "ended {:?} after it started", started.elapsed());
    let reports = player.join("hall").join("Crashes");
    let files: Vec<PathBuf> = std::fs::read_dir(&reports).unwrap_or_else(|_| panic!("{} in: {said}", reports.display())).flatten().map(|e| e.path()).collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let report = std::fs::read_to_string(&files[0]).unwrap();
    for part in [
        "hall stopped because of an error.",
        "Build: Development",
        &format!("Engine: {}", engine_version()),
        "the console's crash command stopped the game on purpose",
        "On thread 'main'",
        "Hall.level.ron",
        "> crash",
    ] {
        assert!(report.contains(part), "{part:?} in:\n{report}");
    }
    assert!(!dir.join("never.png").exists());
    let told = format!("What happened is written in:\n{}", files[0].display());
    assert!(said.contains("hall stopped because of an error:") && said.contains(&told), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
