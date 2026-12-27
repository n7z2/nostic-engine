//! The editor without freezes (roadmap item 32), and steady frames while playing
//! (item 47): the Apartment's editor run hidden, as the screenshot runs are,
//! pressing G (Hide Editor Shapes), dragging the Ceiling Tube Light's Tube length
//! in Properties as a hand would, and a static shape's Size (its light baked
//! again); its lightmaps baked (Build > Bake Lighting, lit per pixel); and the
//! Apartment played in the editor and in the game's own program in both lighting
//! methods, per pixel with those lightmaps, with everything added since (its light
//! settings and flickering lights, the moon passing, the intro cutscene, the
//! Stalker's animation, navigation and senses), in the editor with the Profiler,
//! the Console and the stats over the viewport open. Each frame timed
//! (`--frame-times`). No frame of theirs may be a freeze, nor while playing a
//! hitch, and playing has a frame-time budget, so a slowdown shows. On a copy of
//! the game's folder, so nothing is written into it. Needs a graphics card, as the
//! editor does, and the engine's game program built beside the editor (`cargo
//! build`). The runs take turns: together they'd share the card.
#![cfg(windows)]

use std::{path::{Path, PathBuf}, sync::Mutex};

use nos_engine::{prelude::*, project::ProjectSettings};

/// What a freeze is: a frame this slow (ms). Frames here take about 15 to 45.
const FREEZE_MS: f32 = 250.0;

/// What a hitch is while playing (ms): the engine's own ([`nos_engine::frame_timing`]).
const HITCH_MS: f32 = 100.0;

/// The middle frame's time playing may take at most (ms), the targets in the
/// editor on the computer it was measured on (item 47; a laptop's RTX 4070): 60
/// frames a second lit per vertex, 30 per pixel, with the editor around the game
/// and its Profiler and stats open. Its frames there took about 14 ms per vertex
/// and 17 per pixel (25 before the level's light was shared by all materials).
const BUDGET_PER_VERTEX_MS: f32 = 16.7;
const BUDGET_PER_PIXEL_MS: f32 = 33.3;

/// The same in the game's own program: 60 frames a second per vertex (its frames
/// took 8.5 to 10.3 ms). Per pixel the target is the release game's a player gets
/// (11.2 to 12.4 ms with the lightmaps, met); the dev build the tests run is slower
/// in its main thread, and its frames there swing with whatever else the laptop
/// does (13.6 to 18.6 ms in five runs), so its budget is a slowdown's, not the
/// target's.
const BUDGET_GAME_PER_VERTEX_MS: f32 = 16.7;
const BUDGET_GAME_PER_PIXEL_MS: f32 = 22.0;

/// One run at a time, and no copy made while one runs: together they'd share the
/// graphics card, or the processor and the disk.
static GRAPHICS_CARD: Mutex<()> = Mutex::new(());

/// The Properties row dragged by its name, which drags its number.
const TUBE_LENGTH: &str = "Tube length";

/// The game's folder, copied (its assets, settings and built classes,
/// as a finished game has them).
fn copy_of_the_game(name: &str) -> PathBuf {
    let game = apartment_tests::open_the_apartment();
    let _turn = GRAPHICS_CARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let copy = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&copy);
    for part in ["assets", "Binaries"] {
        copy_folder(&game.join(part), &copy.join(part));
    }
    std::fs::copy(game.join("project.ron"), copy.join("project.ron")).unwrap();
    copy
}

fn copy_folder(from: &Path, to: &Path) {
    let Ok(entries) = std::fs::read_dir(from) else { return };
    std::fs::create_dir_all(to).unwrap();
    for entry in entries.flatten() {
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if from.is_dir() {
            copy_folder(&from, &to);
        } else {
            std::fs::copy(&from, &to).unwrap();
        }
    }
}

/// Each frame's number and time (ms), from `--frame-times`' file.
fn frame_times(file: &Path) -> Vec<(u32, f32)> {
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("no frame times in {}: {e}", file.display()));
    let lines = text.lines().skip(1);
    lines.filter_map(|line| {
        let mut columns = line.split(',');
        Some((columns.next()?.parse().ok()?, columns.next()?.parse().ok()?))
    }).collect()
}

/// Opens the Apartment in the editor, hidden, lit with `lighting`, `object`
/// selected and `what` done to it (presses and drags at frames); the level
/// saved after, each frame's time, and what the editor said.
fn time_the_editor(name: &str, lighting: &str, object: &str, what: &[&str]) -> (Level, Vec<(u32, f32)>, String) {
    let game = copy_of_the_game(&format!("editor-speed-{name}-{lighting}"));
    let saved = game.join("after.level.ron");
    let save = format!("{}@330", saved.display());
    let args = [&["--frames", "340", "--camera", "0,1.6,1,0,-10", "--select", object][..], what, &["--save-level", &save]].concat();
    let (frames, said) = run_the_editor(&game, lighting, &args);
    assert!(saved.exists(), "the level wasn't saved:\n{said}");
    (Level::load(&saved).unwrap(), frames, said)
}

/// Runs the editor hidden on the Apartment in `game` (a copy), lit with `lighting`,
/// with `args`: each frame's time, and what the editor said.
fn run_the_editor(game: &Path, lighting: &str, args: &[&str]) -> (Vec<(u32, f32)>, String) {
    let level = game.join("assets/levels/Apartment.level.ron");
    std::fs::create_dir_all(game.join(".editor")).unwrap();
    std::fs::write(game.join(".editor/last_level"), level.to_string_lossy().as_bytes()).unwrap();
    let (times, picture) = (game.join("frames.csv"), game.join("after.png"));
    // What it says goes to a file, shown only when it fails.
    let log = game.join("editor.log");
    let output = std::fs::File::create(&log).unwrap();
    let _turn = GRAPHICS_CARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_apartment-test-editor"))
        .args([Path::new("--project"), game])
        .stdout(output.try_clone().unwrap())
        .stderr(output)
        .args(["--ui-screenshot", &picture.to_string_lossy(), "--lighting", lighting])
        .args(args)
        .args(["--frame-times", &times.to_string_lossy()])
        .status()
        .unwrap();
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(status.success(), "the editor ended with {status}:\n{said}");
    assert!(said.contains("Loaded the game's C++ from"), "the project's library, found in its Binaries/:\n{said}");
    (frame_times(&times), said)
}

/// No frame in `timed` (by number) was a freeze.
fn no_freeze_in(frames: &[(u32, f32)], timed: impl std::ops::RangeBounds<u32>, at_least: usize) {
    let timed: Vec<&(u32, f32)> = frames.iter().filter(|(frame, _)| timed.contains(frame)).collect();
    assert!(timed.len() >= at_least, "{} frames timed", timed.len());
    let worst = timed.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    assert!(worst.1 < FREEZE_MS, "frame {} took {} ms", worst.0, worst.1);
}

fn no_freezes(lighting: &str) {
    let what = ["--press", "G@150,G@200", "--drag", &format!("{TUBE_LENGTH},200,0@250")];
    let (level, frames, _) = time_the_editor("g-tube", lighting, "Ceiling Tube Light", &what);
    let tube = level.objects.iter().find(|o| o.name == "Ceiling Tube Light").unwrap();
    let ObjectKind::PointLight { length, .. } = tube.kind else { panic!("{:?}", tube.kind) };
    assert!(length > 3.0, "{TUBE_LENGTH} was dragged by its name from 1.2 m: {length} (is the row still called so?)");
    // From before G to after the drag: past loading and the first bake.
    no_freeze_in(&frames, 140..=320, 171);
}

#[test]
fn hiding_editor_shapes_and_dragging_a_tube_length_never_freeze() {
    // One after the other: together they'd share the graphics card.
    no_freezes("per-vertex");
    no_freezes("per-pixel");
}

#[test]
fn a_static_shape_s_size_dragged_bakes_its_light_without_a_freeze() {
    // The Breakfast Bar is static: its light is baked again after its Size
    // changes, as all of it was when the level opened, both in the background.
    let (level, frames, said) = time_the_editor("size", "per-vertex", "Breakfast Bar", &["--drag", "Size/X,60,0@250"]);
    let bar = level.objects.iter().find(|o| o.name == "Breakfast Bar").unwrap();
    let ObjectKind::Primitive { shape: Shape::Cuboid { size }, .. } = &bar.kind else { panic!("{:?}", bar.kind) };
    assert!(size[0] > 2.9, "Size X was dragged from 2.8 m: {size:?} (is the row still called so?)");
    // The level lit after the edit, before the picture (which waits for the
    // light): a bake ended after the drag.
    let dragged = said.find("Simulated drag").unwrap_or_else(|| panic!("no drag:\n{said}"));
    let lit_after = said[dragged..].contains("Baked vertex lighting");
    let pictured = said[dragged..].find("Auto screenshot").zip(said[dragged..].find("Baked vertex lighting"));
    assert!(lit_after && pictured.is_some_and(|(picture, baked)| baked < picture), "lit after the edit, then the picture:\n{said}");
    // From the level's first bake on to the picture (the first frames open
    // the window, Bevy's surface and pipelines: about half a second).
    no_freeze_in(&frames, 8.., 320);
}

/// The middle of `frames`' times.
fn median(frames: &[&(u32, f32)]) -> f32 {
    let mut times: Vec<f32> = frames.iter().map(|(_, ms)| *ms).collect();
    times.sort_by(f32::total_cmp);
    times[times.len() / 2]
}

/// The level's lightmaps baked in `game` (a copy) by Build > Bake Lighting, lit
/// per pixel, as a hand would: in the background, without a freeze, and kept
/// beside the level.
fn bake_lightmaps(game: &Path) {
    let (frames, said) = run_the_editor(game, "per-pixel", &["--bake-lighting", "--frames", "120"]);
    assert!(said.contains("Baked lightmaps"), "the lightmaps baked:\n{said}");
    assert!(game.join("assets/levels/Apartment.lightmaps").exists(), "kept beside the level:\n{said}");
    // From the window's first frames (Bevy's surface and pipelines) to the picture,
    // which waits for them.
    no_freeze_in(&frames, 8.., 100);
}

/// Steady frames while playing in `frames` (by number, from the run): no hitch once
/// the level is loaded and lit, and the middle frame within `budget`.
fn steady(what: &str, frames: &[(u32, f32)], budget: f32) {
    let timed: Vec<&(u32, f32)> = frames.iter().filter(|(frame, _)| (150..=590).contains(frame)).collect();
    assert!(timed.len() >= 400, "{} frames timed", timed.len());
    let worst = timed.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let middle = median(&timed);
    println!("{what}: middle frame {middle:.1} ms, worst {:.1} ms (frame {})", worst.1, worst.0);
    assert!(worst.1 < HITCH_MS, "{what}: frame {} took {} ms while playing", worst.0, worst.1);
    assert!(middle < budget, "{what}: the middle frame took {middle} ms while playing, over {budget}");
}

/// The Apartment in `game` (a copy) played in the editor, lit with `lighting`, with
/// the Profiler, the Console and every stat shown: steady frames within `budget`
/// (their middle), no hitch, once it's loaded and its light baked.
/// The budgets are this laptop's targets (its RTX 4070; EDITOR.md, "Roadmap item 47
/// in parts"): a slower computer may well fail them.
fn steady_while_playing(game: &Path, lighting: &str, budget: f32) {
    let stats = "stats fps,stats times,stats draw,stats objects,stats sound,stats memory";
    let args = ["--play", "--frames", "600", "--open-tab", "Profiler,Console", "--run-commands", stats];
    let (frames, said) = run_the_editor(game, lighting, &args);
    assert!(said.contains("Baked vertex lighting") || lighting == "per-pixel", "its light baked:\n{said}");
    assert!(lighting == "per-vertex" || said.contains("Lightmaps shown"), "with its lightmaps:\n{said}");
    steady(&format!("{lighting} playing in the editor"), &frames, budget);
}

#[test]
fn playing_the_apartment_has_steady_frames_in_both_lighting_methods() {
    steady_while_playing(&copy_of_the_game("editor-speed-play-per-vertex"), "per-vertex", BUDGET_PER_VERTEX_MS);
    let game = copy_of_the_game("editor-speed-play-per-pixel");
    bake_lightmaps(&game);
    steady_while_playing(&game, "per-pixel", BUDGET_PER_PIXEL_MS);
}

/// The engine's game program, built beside the editor: Play > In Its Own Program's
/// (`nos_engine::standalone`).
fn the_game_program() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_apartment-test-editor")).with_file_name(format!("nos_game{}", std::env::consts::EXE_SUFFIX));
    assert!(program.exists(), "{} isn't built: `cargo build` builds it", program.display());
    program
}

/// The game in `game` (a copy) played in the engine's game program, hidden, as a
/// player starts it (its start level, its project's lighting): each frame's time.
fn time_the_game(game: &Path) -> Vec<(u32, f32)> {
    let (times, picture, log) = (game.join("game-frames.csv"), game.join("game.png"), game.join("game.log"));
    let output = std::fs::File::create(&log).unwrap();
    let _turn = GRAPHICS_CARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let status = std::process::Command::new(the_game_program())
        .args([Path::new("--project"), game])
        .stdout(output.try_clone().unwrap())
        .stderr(output)
        .args(["--screenshot", &picture.to_string_lossy(), "--frames", "600", "--frame-times", &times.to_string_lossy()])
        .status()
        .unwrap();
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(status.success(), "the game ended with {status}:\n{said}");
    assert!(said.contains("Loaded the game's C++ from"), "the project's library, found in its Binaries/:\n{said}");
    frame_times(&times)
}

#[test]
fn the_game_s_own_program_has_steady_frames_in_both_lighting_methods() {
    let game = copy_of_the_game("game-speed-per-vertex");
    let mut project = ProjectSettings::load(&game.join("project.ron"));
    project.rendering.lighting_method = LightingMethod::PerVertex;
    project.save(&game.join("project.ron")).unwrap();
    steady("per-vertex playing in the game", &time_the_game(&game), BUDGET_GAME_PER_VERTEX_MS);

    let game = copy_of_the_game("game-speed-per-pixel");
    let mut project = ProjectSettings::load(&game.join("project.ron"));
    project.rendering.lighting_method = LightingMethod::PerPixel;
    project.save(&game.join("project.ron")).unwrap();
    bake_lightmaps(&game);
    steady("per-pixel playing in the game", &time_the_game(&game), BUDGET_GAME_PER_PIXEL_MS);
}
