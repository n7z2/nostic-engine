use std::time::Duration;

use bevy::{
    input::{keyboard::{Key, KeyboardInput}, ButtonState},
    log::tracing_subscriber::{layer::SubscriberExt, Registry},
};
use serde::{Deserialize, Serialize};

use super::{log::category_of, overlay::{open_console_arg, CONSOLE_KEY}, *};
use crate::{
    actor::{Actor, ActorAppExt, ActorData, ClassFields, LogLevel},
    frame_timing::{FrameTime, GpuTiming},
    level::{spawn_object, LevelObjectData, ObjectKind},
    project::ProjectSettings,
    testing::{run, stop, test_app, test_app_with},
};

#[test]
fn a_lines_category_is_its_module_or_library() {
    assert_eq!(category_of("nos_engine::sound::zones"), "sound");
    assert_eq!(category_of("nos_engine"), "nos_engine");
    assert_eq!(category_of("editor::build_cpp"), "editor");
    assert_eq!(category_of("game"), "game");
    assert_eq!(category_of("wgpu_core::device"), "wgpu_core");
}

#[test]
fn the_log_layer_keeps_each_line_with_its_level_and_category() {
    let mut app = App::new();
    let layer = log::log_layer(&mut app).unwrap();
    tracing::subscriber::with_default(Registry::default().with(layer), || {
        info!(target: "nos_engine::sound::zones", "Hello");
        warn!(target: "game", count = 3, "Careful\nsecond line");
        error!(target: "wgpu_core", "Bad");
        debug!(target: "game", "Small print");
    });
    assert!(app.world().resource::<OutputLog>().lines().is_empty(), "taken in as a frame starts");
    app.add_systems(First, log::take_new_lines);
    app.update();
    let log = app.world().resource::<OutputLog>();
    let lines: Vec<(LogLevel, &str, &str)> = log.lines().iter().map(|l| (l.level, l.category.as_str(), l.message.as_str())).collect();
    assert_eq!(
        lines,
        [
            (LogLevel::Info, "sound", "Hello"),
            (LogLevel::Warning, "game", "Careful\nsecond line count=3"),
            (LogLevel::Error, "wgpu_core", "Bad"),
            (LogLevel::Info, "game", "Small print"),
        ]
    );
    assert_eq!(log.lines().iter().map(|l| l.number).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert!(log.lines().iter().all(|l| l.seconds >= 0.0 && l.seconds < 60.0));
    assert_eq!(log.categories().iter().collect::<Vec<_>>(), ["game", "sound", "wgpu_core"]);
}

#[test]
fn the_log_keeps_its_last_lines_numbered() {
    let mut log = OutputLog::default();
    for i in 0..OutputLog::KEPT + 5 {
        log.push(i as f64, LogLevel::Info, "game", &format!("line {i}"));
    }
    assert_eq!(log.lines().len(), OutputLog::KEPT);
    assert_eq!(log.lines().front().unwrap().number, 5, "the oldest let go");
    assert_eq!(log.next_number(), OutputLog::KEPT as u64 + 5);
    assert_eq!(log.line(7).unwrap().message, "line 7");
    assert!(log.line(4).is_none() && log.line(OutputLog::KEPT as u64 + 5).is_none());
    let last = OutputLog::KEPT as u64 + 3;
    assert_eq!(log.since(last).map(|l| l.number).collect::<Vec<_>>(), [last, last + 1]);
    assert_eq!(log.since(0).count(), OutputLog::KEPT, "from before the first kept: all");
    log.clear();
    assert!(log.lines().is_empty());
    log.push(0.0, LogLevel::Error, "game", "after");
    assert_eq!(log.lines()[0].number, OutputLog::KEPT as u64 + 5, "numbers go on");
}

#[test]
fn words_are_split_at_spaces_but_not_in_quotes() {
    assert_eq!(split_words("  stats   fps "), ["stats", "fps"]);
    assert_eq!(split_words(r#"say "two words" "" end"#), ["say", "two words", "", "end"]);
    assert!(split_words("   ").is_empty());
}

#[test]
fn commands_in_the_arguments_run_at_their_frames() {
    let args: Vec<String> = ["game", "--run-commands", "stats fps, time_scale 0.5@120,,help@x"].iter().map(|s| s.to_string()).collect();
    assert_eq!(commands_in_args(&args), [(1, "stats fps".to_owned()), (120, "time_scale 0.5".to_owned()), (1, "help@x".to_owned())]);
    assert!(commands_in_args(&["game".to_owned()]).is_empty());
}

#[test]
fn the_logs_categories_grow_as_lines_come_in() {
    let mut log = OutputLog::default();
    assert!(log.categories().is_empty());
    log.push(0.0, LogLevel::Info, "game", "one");
    log.push(0.1, LogLevel::Warning, "bake", "two");
    log.push(0.2, LogLevel::Info, "game", "three");
    assert_eq!(log.categories().iter().collect::<Vec<_>>(), ["bake", "game"]);
    log.push(0.3, LogLevel::Error, "console", "four");
    assert_eq!(log.categories().iter().collect::<Vec<_>>(), ["bake", "console", "game"], "a new one added");
    log.clear();
    assert!(log.categories().is_empty(), "cleared with the lines");
    log.push(0.4, LogLevel::Info, "sound", "five");
    assert_eq!(log.categories().iter().collect::<Vec<_>>(), ["sound"]);
}

#[test]
fn pictures_open_the_console_with_words_typed() {
    let args = |value: &str| vec!["game".to_owned(), "--open-console".to_owned(), value.to_owned()];
    assert_eq!(open_console_arg(&args("time_scale 0.5@300")), Some((300, "time_scale 0.5".to_owned())));
    assert_eq!(open_console_arg(&args("me@home")), Some((60, "me@home".to_owned())));
    assert_eq!(open_console_arg(&["game".to_owned()]), None);
}

#[test]
fn command_names_are_one_word_of_any_case() {
    let mut commands = ConsoleCommands::default();
    assert!(["help", "stats", "time_scale"].iter().all(|name| commands.find(name).is_some()), "the engine's own");
    fn nothing(_: &mut World, _: &[String]) {}
    assert!(commands.add("Show.Bounds", "", nothing));
    assert!(!commands.add("show.bounds", "", nothing), "taken, whatever the case");
    assert!(!commands.add("two words", "", nothing) && !commands.add("", "", nothing));
    assert_eq!(commands.find("SHOW.BOUNDS").unwrap().name, "Show.Bounds");
    assert!(commands.add("st", "", nothing));
    // The one typed exactly first, then the others by name.
    let names = |typed: &str| commands.matching(typed).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("st"), ["st", "stats"]);
    assert_eq!(names("STATS fps"), ["stats"]);
    assert!(names("").is_empty() && names("zz").is_empty());
    assert!(commands.remove("ST") && !commands.remove("st"));
}

fn console_app() -> App {
    let mut app = test_app(60.0);
    app.insert_resource(FrameTimes::default());
    app
}

fn said(app: &App) -> Vec<String> {
    app.world().resource::<OutputLog>().lines().iter().map(|l| l.message.clone()).collect()
}

#[test]
fn the_engines_commands_show_stats_and_slow_the_game() {
    let mut app = console_app();
    let mut input = app.world_mut().resource_mut::<ConsoleInput>();
    input.run("stats FPS");
    input.run("  ");
    input.run("stats times");
    input.run("time_scale 0.25");
    app.update();
    let shown = *app.world().resource::<ShownStats>();
    assert!(shown.fps && shown.times && shown.on_screen);
    assert_eq!(app.world().resource::<WorldRules>().time_scale, 0.25);
    assert_eq!(app.world().resource::<ConsoleInput>().history(), ["stats FPS", "stats times", "time_scale 0.25"], "nothing for nothing typed");
    let world = app.world_mut();
    assert!(run_command(world, "stats fps"), "again: off");
    assert!(!world.resource::<ShownStats>().fps && world.resource::<ShownStats>().times);
    assert!(run_command(world, "stats off"));
    assert!(!world.resource::<ShownStats>().any());
    assert!(!run_command(world, "nonsense 1 2"));
    assert!(!run_command(world, ""));
    assert!(run_command(world, "time_scale fast"), "a command, which says what it wants");
    assert_eq!(world.resource::<WorldRules>().time_scale, 0.25, "as it was");
    // Run again, the history has it once, last.
    world.resource_mut::<ConsoleInput>().run("stats times");
    assert_eq!(world.resource::<ConsoleInput>().history(), ["stats FPS", "time_scale 0.25", "stats times"]);
    stop(&mut app);
    assert!(run_command(app.world_mut(), "time_scale 2"));
    assert_eq!(app.world().resource::<WorldRules>().time_scale, 1.0, "only while playing");
}

#[test]
fn help_lists_the_commands() {
    let mut app = App::new();
    app.init_resource::<OutputLog>().init_resource::<ConsoleCommands>();
    let layer = log::log_layer(&mut app).unwrap();
    tracing::subscriber::with_default(Registry::default().with(layer), || {
        run_command(app.world_mut(), "help");
        run_command(app.world_mut(), "help stats");
        run_command(app.world_mut(), "nonsense");
    });
    app.add_systems(First, log::take_new_lines);
    app.update();
    let lines = said(&app);
    assert_eq!(lines[0], "> help");
    assert!(lines[1].starts_with("Commands:\n  help: Lists") && lines[1].contains("\n  time_scale: ") && lines[1].contains("\n  stats: "), "{}", lines[1]);
    assert!(lines[3].starts_with("stats: Shows numbers over the view: stats fps (frames a second), stats times (each part's time), stats draw "), "{}", lines[3]);
    assert_eq!(lines[5], "No command \"nonsense\" (help lists them)");
    let log = app.world().resource::<OutputLog>();
    assert!(log.lines().iter().all(|l| l.category == "console"));
    assert_eq!(log.lines()[5].level, LogLevel::Warning);
}

#[test]
fn stats_are_worked_out_over_the_last_half_second() {
    let mut times = FrameTimes::default();
    let shown = ShownStats { fps: true, times: true, ..default() };
    let none = StatNumbers::default();
    assert!(stat_lines(&shown, &times, &none).is_empty(), "no frames yet");
    let frame = |total: u64, game: u64, render: u64| FrameTime {
        total: Duration::from_millis(total),
        schedules: vec![Duration::from_millis(game / 2), Duration::from_millis(game - game / 2)],
        render: Duration::from_millis(render),
        ..default()
    };
    // A slow one long ago, then 20 ms frames for over half a second.
    times.frames.push_back(frame(900, 800, 100));
    for _ in 0..30 {
        times.frames.push_back(frame(20, 12, 6));
    }
    let lines = stat_lines(&shown, &times, &none);
    let shown_as: Vec<(&str, &str, StatRating)> = lines.iter().map(|l| (l.name.as_str(), l.value.as_str(), l.rating)).collect();
    assert_eq!(
        shown_as,
        [
            ("50 FPS", "20.0 ms", StatRating::Good),
            ("Frame", "20.0 ms", StatRating::Good),
            ("Game", "12.0 ms", StatRating::Good),
            ("Draw", "6.0 ms", StatRating::Good),
        ]
    );
    for _ in 0..30 {
        times.frames.push_back(frame(40, 60, 1));
    }
    let lines = stat_lines(&ShownStats { fps: false, ..shown }, &times, &none);
    assert_eq!(lines.iter().map(|l| l.rating).collect::<Vec<_>>(), [StatRating::Slow, StatRating::TooSlow, StatRating::Good]);
    assert!(stat_lines(&ShownStats::default(), &times, &none).is_empty(), "none asked for");
    // The graphics card's, where it's measured: the frames it came in.
    times.gpu_timing = GpuTiming::Measured;
    let line = |times: &FrameTimes| stat_lines(&ShownStats { times: true, ..default() }, times, &none).pop().map(|l| (l.name, l.value));
    assert_eq!(line(&times), Some(("GPU".into(), "waiting for the card".into())));
    for i in 0..30 {
        times.frames.push_back(FrameTime { gpu: (i % 3 == 0).then(|| Duration::from_millis(4)), ..frame(20, 12, 6) });
    }
    assert_eq!(line(&times), Some(("GPU".into(), "4.0 ms".into())), "of the frames it came in");
    times.gpu_timing = GpuTiming::NotOnThisCard;
    assert_eq!(line(&times), Some(("GPU".into(), "this card can't say".into())));
    times.gpu_timing = GpuTiming::NothingDrawn;
    assert_eq!(line(&times).unwrap().0, "Draw", "no line where nothing's drawn");
}

#[test]
fn each_stats_page_is_turned_on_and_off_by_its_name() {
    let mut app = console_app();
    let world = app.world_mut();
    for page in ["draw", "Objects", "sound", "memory"] {
        run_command(world, &format!("stats {page}"));
    }
    let shown = *world.resource::<ShownStats>();
    assert!(shown.draw && shown.objects && shown.sound && shown.memory && !shown.fps);
    run_command(world, "stats sound");
    assert!(!world.resource::<ShownStats>().sound, "again: off");
    run_command(world, "stats nonsense");
    run_command(world, "stats");
    assert!(world.resource::<ShownStats>().draw, "nothing else changed");
    world.resource_mut::<ShownStats>().on_screen = false;
    run_command(world, "stats off");
    assert_eq!(*world.resource::<ShownStats>(), ShownStats { on_screen: false, ..default() }, "all off, where they're drawn kept");
}

#[test]
fn the_pages_count_what_is_drawn_and_in_the_world() {
    let mut app = console_app();
    app.world_mut().resource_mut::<crate::render::NosEnvironment>().sun_intensity = 0.0;
    let cube = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::default());
    // Seen by a view, as a camera's visibility check says (after it's cleared).
    #[derive(Component)]
    struct Seen;
    app.add_systems(Last, (|mut seen: Query<&mut ViewVisibility, With<Seen>>| seen.iter_mut().for_each(|mut v| v.set())).before(stats::gather_stats));
    app.world_mut().spawn((Mesh3d(cube.clone()), Seen));
    app.world_mut().spawn(Mesh3d(cube));
    app.world_mut().spawn((crate::render::NosPointLight::default(), Transform::default()));
    app.world_mut().spawn((PointLight { shadows_enabled: true, ..default() }, Transform::default()));
    for class in ["Door", "Door", "Lamp"] {
        app.world_mut().spawn(ActorData::new(class));
    }
    // Kept, as a texture in use is.
    let _texture = app.world_mut().resource_mut::<Assets<Image>>().add(Image::new_fill(
        bevy::render::render_resource::Extent3d { width: 4, height: 4, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        &[0, 0, 0, 255],
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        default(),
    ));
    app.update();
    assert_eq!(*app.world().resource::<StatNumbers>(), StatNumbers::default(), "no page shown: nothing worked out");
    for page in ["draw", "objects", "memory"] {
        app.world_mut().resource_mut::<ConsoleInput>().run(&format!("stats {page}"));
    }
    app.update();
    let numbers = app.world().resource::<StatNumbers>().clone();
    let draw = numbers.draw.clone().unwrap();
    assert_eq!((draw.meshes, draw.vertices, draw.triangles), (1, 24, 12), "only the one in view: {draw:?}");
    assert_eq!((draw.lights, draw.shadowed_lights), (1, 1));
    let objects = numbers.objects.clone().unwrap();
    assert_eq!(objects.classes, [("Door".to_owned(), 2), ("Lamp".to_owned(), 1)]);
    assert_eq!(objects.with_class, 3);
    let memory = numbers.memory.clone().unwrap();
    assert!(memory.textures.0 >= 1 && memory.textures.1 >= 64 && memory.meshes.0 >= 1, "{memory:?}");
    assert!(numbers.sound.is_none(), "not asked for");
    if cfg!(windows) {
        let (used, committed) = memory.program.unwrap();
        assert!(used > 1 << 20 && committed > 1 << 20, "{used} {committed}");
    }
    let times = app.world().resource::<FrameTimes>();
    let lines: Vec<String> = stat_lines(app.world().resource::<ShownStats>(), times, &numbers).into_iter().map(|l| format!("{}|{}", l.name, l.value)).collect();
    assert_eq!(lines[..6], ["Drawn|", "Meshes|1", "Triangles|12", "Vertices|24", "Lights|1 (1 with shadows)", "Objects|"]);
    assert!(lines.contains(&"With a class|3 of 2 classes".to_owned()) && lines.contains(&"Door|2".to_owned()), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("Textures|")) && lines.iter().any(|l| l.starts_with("Program|")), "{lines:?}");
    // A page turned off is forgotten.
    app.world_mut().resource_mut::<ConsoleInput>().run("stats draw");
    app.update();
    assert!(app.world().resource::<StatNumbers>().draw.is_none());
}

#[test]
fn a_textures_bytes_are_its_own_and_its_smaller_copies() {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let mut image = Image::new_fill(Extent3d { width: 4, height: 4, depth_or_array_layers: 1 }, TextureDimension::D2, &[0; 4], TextureFormat::Rgba8Unorm, default());
    assert_eq!(stats::image_bytes(&image), 64);
    image.texture_descriptor.mip_level_count = 3;
    assert_eq!(stats::image_bytes(&image), 64 + 16 + 4);
    image.texture_descriptor.format = TextureFormat::Bc1RgbaUnorm;
    assert_eq!(stats::image_bytes(&image), 8 + 8 + 8, "a block of 4 by 4 pixels in 8 bytes, at least one");
    let cube = Mesh::from(Cuboid::default());
    assert_eq!(stats::mesh_bytes(&cube), 24 * cube.get_vertex_size() as u64 + 36 * 4, "its indices 32-bit");
}

#[test]
fn the_sound_page_names_the_loudest_in_decibels() {
    let numbers = StatNumbers {
        sound: Some(stats::SoundNumbers { playing: 3, heard: 2, loudest: vec![("Sounds/Ambience/hum.ogg".into(), 1.0), ("tick.wav".into(), 0.1)] }),
        ..default()
    };
    let lines: Vec<String> = stat_lines(&ShownStats { sound: true, ..default() }, &FrameTimes::default(), &numbers).into_iter().map(|l| format!("{}|{}", l.name, l.value)).collect();
    assert_eq!(lines, ["Sound|", "Playing|3", "Heard|2 (32 at most)", "hum.ogg|0 dB", "tick.wav|-20 dB"]);
}

/// Answers a console command of its own.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Bell {
    #[serde(skip)]
    rung: Vec<Vec<String>>,
}

impl Actor for Bell {
    const TICKS: bool = false;
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        assert!(ctx.console().add_command("ring", "Rings the bell", Self::ring));
        assert!(!ctx.console().add_command("two words", "", Self::ring));
        assert!(!ctx.console().add_command("stats", "", Self::ring), "the engine's");
    }
}

impl Bell {
    fn ring(&mut self, ctx: &mut ActorContext, words: &[String]) {
        self.rung.push(words.to_vec());
        if words.first().is_some_and(|w| w == "quiet") {
            assert!(ctx.console().remove_command("RING"));
        }
        if words.first().is_some_and(|w| w == "stats") {
            ctx.console().run("stats fps");
        }
    }
}

fn bell(app: &mut App) -> Entity {
    let data = LevelObjectData::new("Bell", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Bell"));
    spawn_object(app.world_mut(), &data)
}

#[test]
fn game_code_adds_commands_until_its_actor_ends() {
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Bell>();
    });
    let bell = bell(&mut app);
    run(&mut app, 0.1);
    let command = app.world().resource::<ConsoleCommands>().find("Ring").cloned().expect("added");
    assert_eq!((command.owner(), command.help.as_str()), (Some(bell), "Rings the bell"));
    app.world_mut().resource_mut::<ConsoleInput>().run("RING twice \"very loud\"");
    app.update();
    assert_eq!(app.world().get::<Bell>(bell).unwrap().rung, [vec!["twice".to_owned(), "very loud".to_owned()]]);
    // Running another from its own command: next frame.
    app.world_mut().resource_mut::<ConsoleInput>().run("ring stats");
    app.update();
    assert!(!app.world().resource::<ShownStats>().fps);
    app.update();
    assert!(app.world().resource::<ShownStats>().fps);
    // It takes it away itself.
    app.world_mut().resource_mut::<ConsoleInput>().run("ring quiet");
    app.update();
    assert!(app.world().resource::<ConsoleCommands>().find("ring").is_none());
    assert!(!run_command(app.world_mut(), "ring"));
    assert_eq!(app.world().get::<Bell>(bell).unwrap().rung.len(), 3);
    // Gone as play stops.
    let again = ActorContext { ecs: app.world_mut(), entity: bell }.console().add_command("ring", "", Bell::ring);
    assert!(again);
    stop(&mut app);
    assert!(app.world().resource::<ConsoleCommands>().find("ring").is_none());
    assert!(app.world().resource::<ConsoleCommands>().find("help").is_some(), "the engine's stay");
}

/// A key pressed this frame, with what it types.
fn press(app: &mut App, key_code: KeyCode, logical_key: Key, text: Option<&str>) {
    app.world_mut().send_event(KeyboardInput {
        key_code,
        logical_key,
        state: ButtonState::Pressed,
        text: text.map(Into::into),
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::KeyA, Key::Character(c.to_string().into()), Some(&c.to_string()));
    }
}

fn console(app: &App) -> (bool, String) {
    let console = app.world().resource::<GameConsole>();
    (console.is_open(), console.typed().to_owned())
}

#[test]
fn the_games_console_opens_with_its_key_and_runs_what_is_typed() {
    let mut app = console_app();
    app.update();
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert_eq!(console(&app), (true, String::new()), "open, its own key not typed");
    assert!(crate::widget::input::typing(app.world()), "it has the keys: the game reads none");
    type_text(&mut app, "sta");
    press(&mut app, KeyCode::Tab, Key::Tab, Some("\t"));
    app.update();
    assert_eq!(console(&app).1, "stats ", "Tab finishes the name");
    press(&mut app, KeyCode::Tab, Key::Tab, Some("\t"));
    app.update();
    assert_eq!(console(&app).1, "stats ", "only the name: not after it");
    type_text(&mut app, "fpx");
    press(&mut app, KeyCode::Backspace, Key::Backspace, Some("\u{8}"));
    type_text(&mut app, "s");
    press(&mut app, KeyCode::Enter, Key::Enter, Some("\r"));
    app.update();
    assert_eq!(console(&app), (true, String::new()), "still open, for what it said");
    app.update();
    assert!(app.world().resource::<ShownStats>().fps, "stats fps ran");
    // The history, with Up and Down.
    app.world_mut().resource_mut::<ConsoleInput>().run("help");
    app.update();
    press(&mut app, KeyCode::ArrowUp, Key::ArrowUp, None);
    app.update();
    assert_eq!(console(&app).1, "help");
    press(&mut app, KeyCode::ArrowUp, Key::ArrowUp, None);
    press(&mut app, KeyCode::ArrowUp, Key::ArrowUp, None);
    app.update();
    assert_eq!(console(&app).1, "stats fps", "no further than the first");
    press(&mut app, KeyCode::ArrowDown, Key::ArrowDown, None);
    press(&mut app, KeyCode::ArrowDown, Key::ArrowDown, None);
    app.update();
    assert_eq!(console(&app).1, "", "back to a new line");
    // Esc closes it, and the keys are the game's again next frame.
    type_text(&mut app, "x");
    press(&mut app, KeyCode::Escape, Key::Escape, None);
    app.update();
    assert_eq!(console(&app), (false, String::new()));
    app.update();
    assert!(!crate::widget::input::typing(app.world()));
    // Its key closes it too; play stopping does.
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert!(!console(&app).0);
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert!(console(&app).0);
    stop(&mut app);
    assert!(!console(&app).0);
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert!(!console(&app).0, "only while playing");
}

/// A game handed out (the game program's `final` feature) has its console turned
/// off: its key opens nothing, and one open closes.
#[test]
fn a_console_turned_off_never_opens() {
    let mut app = console_app();
    app.update();
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert!(console(&app).0);
    app.world_mut().resource_mut::<GameConsole>().set_enabled(false);
    assert!(!console(&app).0 && !app.world().resource::<GameConsole>().is_enabled(), "closed as it's turned off");
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert!(!console(&app).0, "its key opens nothing");
    assert!(!crate::widget::input::typing(app.world()), "the keys stay the game's");
    app.world_mut().resource_mut::<GameConsole>().set_enabled(true);
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert!(console(&app).0, "on again");
}

/// Turned off, the command line's `--run-commands` run nothing; what game code runs
/// still runs.
#[test]
fn a_console_turned_off_takes_no_commands_from_the_command_line() {
    let mut app = console_app();
    app.world_mut().resource_mut::<ConsoleInput>().later = vec![(1, "stats fps".into()), (3, "time_scale 0.5".into())];
    app.world_mut().resource_mut::<GameConsole>().set_enabled(false);
    for _ in 0..5 {
        app.update();
    }
    assert!(!app.world().resource::<ShownStats>().fps, "--run-commands dropped");
    assert!(app.world().resource::<ConsoleInput>().later.is_empty());
    app.world_mut().resource_mut::<ConsoleInput>().run("stats fps");
    app.update();
    assert!(app.world().resource::<ShownStats>().fps, "game code's commands still run");
}

#[test]
fn the_project_chooses_the_console_key_or_none() {
    let mut app = console_app();
    let mut project = ProjectSettings::default();
    project.input.console_key = "F10".into();
    app.insert_resource(project);
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    assert!(!console(&app).0);
    press(&mut app, KeyCode::F10, Key::F10, None);
    app.update();
    assert!(console(&app).0);
    app.world_mut().resource_mut::<ProjectSettings>().input.console_key = String::new();
    app.update();
    assert!(!console(&app).0, "no console: closed");
    press(&mut app, KeyCode::F10, Key::F10, None);
    app.update();
    assert!(!console(&app).0);
    // A mouse button isn't one: the console's own key, said once.
    app.world_mut().resource_mut::<ProjectSettings>().input.console_key = "MouseLeft".into();
    let layer = log::log_layer(&mut app).unwrap();
    tracing::subscriber::with_default(Registry::default().with(layer), || {
        press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
        app.update();
        app.update();
    });
    app.update();
    assert!(console(&app).0);
    let warned = said(&app).iter().filter(|line| line.contains("Console Key \"MouseLeft\"")).count();
    assert_eq!(warned, 1, "{:?}", said(&app));
}

#[test]
fn the_screen_shows_the_stats_and_the_console() {
    use crate::render::NosScreenCamera;
    let mut app = console_app();
    app.world_mut().spawn((NosScreenCamera, Camera::default()));
    app.update();
    app.update();
    let texts = |app: &mut App| -> Vec<String> {
        let mut query = app.world_mut().query::<&Text>();
        let mut all: Vec<String> = query.iter(app.world()).map(|t| t.0.clone()).collect();
        all.sort();
        all
    };
    assert!(texts(&mut app).is_empty(), "nothing asked for");
    let frame = FrameTime { total: Duration::from_millis(10), schedules: vec![Duration::from_millis(4)], render: Duration::from_millis(3), ..default() };
    app.world_mut().resource_mut::<FrameTimes>().frames.extend(std::iter::repeat_n(frame, 60));
    app.world_mut().resource_mut::<ConsoleInput>().run("stats times");
    app.update();
    app.update();
    assert_eq!(texts(&mut app), ["Draw  3.0 ms", "Frame  10.0 ms", "Game  4.0 ms"]);
    // Not by the engine where a tool draws them.
    app.world_mut().resource_mut::<ShownStats>().on_screen = false;
    run(&mut app, 0.5);
    assert!(texts(&mut app).is_empty());
    press(&mut app, CONSOLE_KEY, Key::Character("`".into()), Some("`"));
    app.update();
    type_text(&mut app, "nothing");
    press(&mut app, KeyCode::Enter, Key::Enter, Some("\r"));
    app.update();
    type_text(&mut app, "he");
    app.update();
    app.update();
    let shown = texts(&mut app);
    assert!(shown.contains(&"> he_".to_owned()), "{shown:?}");
}

/// Ticks, taking a moment each time.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Metronome {
    #[serde(skip)]
    ticks: u32,
}

impl Actor for Metronome {
    fn on_tick(&mut self, _: &mut ActorContext, _: f32) {
        self.ticks += 1;
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_classes_ticks_are_a_part_of_the_frame_while_parts_are_measured() {
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Metronome>().add_plugins(crate::frame_timing::FrameTimingPlugin);
    });
    for name in ["Metronome A", "Metronome B"] {
        let data = LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Metronome"));
        spawn_object(app.world_mut(), &data);
    }
    run(&mut app, 0.1);
    let class = |app: &App| {
        let frame = app.world().resource::<FrameTimes>().last().cloned().unwrap();
        frame.parts.into_iter().find(|p| p.kind == crate::frame_timing::PartKind::Class && &*p.name == "Metronome")
    };
    assert!(class(&app).is_none(), "not measured unasked");
    for _ in 0..3 {
        app.world_mut().resource_mut::<FrameTimes>().ask_for_parts();
        app.update();
    }
    let part = class(&app).expect("its ticks timed");
    assert_eq!(part.count, 2, "both objects' ticks, called once a frame");
    assert!(part.time >= Duration::from_millis(2), "{part:?}");
}
