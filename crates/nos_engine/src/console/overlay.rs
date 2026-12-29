//! What the console shows over the game's screen: the stats (`stats fps`, `stats
//! times`) in its top right corner, and the game's console line along its bottom
//! with what the commands typed there said above it. Drawn on the screen camera
//! ([`NosScreenCamera`]), over every widget. Unreal: the game viewport's console
//! (`UConsole`) and the stats drawn over it.

use bevy::{
    ecs::event::EventCursor,
    input::{keyboard::{Key, KeyboardInput}, ButtonState},
    prelude::*,
    text::FontSmoothing,
};

use super::{stat_lines, ConsoleCommands, ConsoleInput, OutputLog, ShownStats, StatNumbers, StatRating};
use crate::{
    actor::{LogLevel, PlaySet},
    frame_timing::FrameTimes,
    game_window::is_input_away,
    input_actions::InputKey,
    project::ProjectSettings,
    render::NosScreenCamera,
    widget::{input::KeysTaken, WidgetSet},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<GameConsole>()
        .add_systems(Update, (open_from_args, console_keys).chain().after(WidgetSet::Controls).before(PlaySet::Actors))
        .add_systems(OnExit(EngineMode::Playing), |mut console: ResMut<GameConsole>| console.close())
        .add_systems(PostUpdate, draw_overlay.before(bevy::ui::UiSystem::Prepare));
}

/// The key that opens the game's console when the project names none it knows.
pub const CONSOLE_KEY: KeyCode = KeyCode::Backquote;

/// The game's own console line: opened while playing with Project Settings >
/// Input > Console Key, it has the keys until it's closed with that key or Esc
/// (the game reads none meanwhile, as while typing in a text box). Enter runs
/// what's typed ([`ConsoleInput::run`]); Up and Down go through the commands run
/// before, Tab finishes the name of the first command that fits. Unreal: `UConsole`.
#[derive(Resource, Default)]
pub struct GameConsole {
    open: bool,
    typed: String,
    /// Up went this far back in the history (1: the last line run).
    back: usize,
    /// The first log line it shows: the first said after it opened.
    from: u64,
    /// Turned off ([`set_enabled`](Self::set_enabled)): it never opens.
    off: bool,
}

impl GameConsole {
    /// Turns the console on or off: off, neither its key nor `--open-console` opens
    /// it (and it closes if it's open) and `--run-commands`' commands are dropped, as
    /// in a game handed out (the game program's `final` feature, Export Game's Final
    /// kind). Commands game code runs (`console.run`) still run. Unreal: a Shipping
    /// build has no console (`ALLOW_CONSOLE`).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.off = !enabled;
        if self.off {
            self.close();
        }
    }

    /// It can be opened ([`set_enabled`](Self::set_enabled)).
    pub fn is_enabled(&self) -> bool {
        !self.off
    }

    /// It's open, with the keys.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What's typed in it.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    fn close(&mut self) {
        self.open = false;
        self.typed.clear();
        self.back = 0;
    }
}

/// The project's Console Key: its `input.console_key` by name, none if that's
/// empty ("" turns the console off), [`CONSOLE_KEY`] if it names no key.
fn console_key(world: &World, warned: &mut String) -> Option<KeyCode> {
    let Some(project) = world.get_resource::<ProjectSettings>() else { return Some(CONSOLE_KEY) };
    let name = project.input.console_key.trim();
    if name.is_empty() {
        return None;
    }
    match InputKey::from_name(name) {
        Some(InputKey::Key(key)) => Some(key),
        _ => {
            // Said once for each name that isn't a key.
            if warned != name {
                warn!(target: "console", "Console Key \"{name}\" (Project Settings > Input) isn't a key of the keyboard: ` opens the console");
                *warned = name.to_owned();
            }
            Some(CONSOLE_KEY)
        }
    }
}

/// Opens and closes the console, and types in it, from this frame's keys. Runs
/// after the game's text boxes took theirs (one typing keeps the key).
fn console_keys(world: &mut World, mut cursor: Local<EventCursor<KeyboardInput>>, mut warned: Local<String>) {
    let Some(events) = world.get_resource::<Events<KeyboardInput>>() else { return };
    let pressed: Vec<KeyboardInput> = cursor.read(events).filter(|e| e.state == ButtonState::Pressed).cloned().collect();
    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing);
    let key = console_key(world, &mut warned).filter(|_| world.resource::<GameConsole>().is_enabled());
    let open = world.resource::<GameConsole>().open;
    if !playing || key.is_none() || is_input_away(world) {
        if open {
            world.resource_mut::<GameConsole>().close();
        }
        return;
    }
    if !open {
        let asked = pressed.iter().any(|e| Some(e.key_code) == key && !e.repeat);
        if asked && !crate::widget::input::text_box_typing(world) {
            let from = world.resource::<OutputLog>().next_number();
            let mut console = world.resource_mut::<GameConsole>();
            console.open = true;
            console.from = from;
            // Its own key's character isn't typed.
            take_keys(world);
        }
        return;
    }
    take_keys(world);
    // Typed into a copy, put back after.
    let mut console = std::mem::take(&mut *world.resource_mut::<GameConsole>());
    let mut run = Vec::new();
    let input = world.resource::<ConsoleInput>();
    let history = input.history();
    let commands = world.resource::<ConsoleCommands>();
    for event in pressed {
        if Some(event.key_code) == key {
            if !event.repeat {
                console.close();
                break;
            }
            continue;
        }
        match &event.logical_key {
            Key::Escape => {
                console.close();
                break;
            }
            Key::Enter => {
                run.push(std::mem::take(&mut console.typed));
                console.back = 0;
            }
            Key::Backspace => {
                console.typed.pop();
            }
            Key::ArrowUp | Key::ArrowDown => {
                let back = if event.logical_key == Key::ArrowUp { (console.back + 1).min(history.len()) } else { console.back.saturating_sub(1) };
                console.back = back;
                console.typed = if back == 0 { String::new() } else { history[history.len() - back].clone() };
            }
            // Finishes the name while it's typed, as the editor's line does.
            Key::Tab if !console.typed.trim_start().contains(' ') => {
                if let Some(first) = commands.matching(&console.typed).first() {
                    console.typed = format!("{} ", first.name);
                }
            }
            _ => {
                let text = event.text.as_deref().unwrap_or_default();
                console.typed.extend(text.chars().filter(|c| !c.is_control()));
            }
        }
    }
    *world.resource_mut::<GameConsole>() = console;
    let mut input = world.resource_mut::<ConsoleInput>();
    for line in run {
        input.run(&line);
    }
}

/// `--open-console "time_scale 0.5@300"`: the console opened at that frame of play (60
/// without an `@`) with that typed in it, for pictures.
fn open_from_args(mut asked: Local<Option<Option<(u32, String)>>>, mut frame: Local<u32>, mode: Option<Res<State<EngineMode>>>, log: Res<OutputLog>, mut console: ResMut<GameConsole>) {
    let asked = asked.get_or_insert_with(|| open_console_arg(&std::env::args().collect::<Vec<_>>()));
    if asked.is_none() || !console.is_enabled() || mode.is_none_or(|mode| *mode.get() != EngineMode::Playing) {
        return;
    }
    *frame += 1;
    if asked.as_ref().is_some_and(|(at, _)| *frame >= *at) {
        let (_, typed) = asked.take().unwrap_or_default();
        console.open = true;
        console.typed = typed;
        console.from = log.next_number();
    }
}

/// What `--open-console` asks for: the frame, and what's typed.
pub(super) fn open_console_arg(args: &[String]) -> Option<(u32, String)> {
    let value = args.iter().position(|a| a == "--open-console").and_then(|i| args.get(i + 1))?;
    Some(match value.rsplit_once('@') {
        Some((typed, frame)) if frame.trim().parse::<u32>().is_ok() => (frame.trim().parse().unwrap_or(60), typed.to_owned()),
        _ => (60, value.clone()),
    })
}

/// This frame's keys are the console's: the game's code doesn't see them, as
/// with a text box ([`KeysTaken`]).
fn take_keys(world: &mut World) {
    if let Some(mut taken) = world.get_resource_mut::<KeysTaken>() {
        taken.0 = true;
    }
}

/// The overlay's nodes.
#[derive(Component)]
struct OverlayRoot;
#[derive(Component)]
struct StatsBox;
#[derive(Component)]
struct ConsoleBox;

/// How many lines of what was said the console shows above its line.
const SAID_LINES: usize = 10;
/// The stats are written again this often (seconds), so they can be read.
const STATS_EVERY: f32 = 0.25;

/// What was drawn last, so nothing is made again unless it changed.
#[derive(Default)]
struct Drawn {
    root: Option<Entity>,
    stats: Vec<(String, Color)>,
    console: Option<(Vec<(String, Color)>, String)>,
    height: f32,
    stats_age: f32,
}

#[allow(clippy::too_many_arguments)]
fn draw_overlay(
    mut commands: Commands,
    mut drawn: Local<Drawn>,
    time: Res<Time<Real>>,
    screens: Query<(Entity, &Camera), With<NosScreenCamera>>,
    roots: Query<(), With<OverlayRoot>>,
    shown: Res<ShownStats>,
    (times, numbers): (Option<Res<FrameTimes>>, Option<Res<StatNumbers>>),
    console: Res<GameConsole>,
    log: Res<OutputLog>,
    mut boxes: Query<(&mut Node, Option<&StatsBox>), Or<(With<StatsBox>, With<ConsoleBox>)>>,
    stats_box: Query<Entity, With<StatsBox>>,
    console_box: Query<Entity, With<ConsoleBox>>,
) {
    let Some((screen, camera)) = screens.iter().next() else { return };
    let height = camera.physical_target_size().map_or(720.0, |size| size.y as f32).max(1.0);
    if drawn.root.is_none_or(|root| roots.get(root).is_err()) {
        let root = commands
            .spawn((
                Name::new("Console Overlay"),
                OverlayRoot,
                Node { width: Val::Percent(100.0), height: Val::Percent(100.0), position_type: PositionType::Absolute, ..default() },
                UiTargetCamera(screen),
                GlobalZIndex(i32::MAX - 8),
                Pickable::IGNORE,
            ))
            .id();
        let panel = |bottom: bool| Node {
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Column,
            padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
            display: Display::None,
            ..if bottom {
                Node { left: Val::Px(0.0), right: Val::Px(0.0), bottom: Val::Px(0.0), ..default() }
            } else {
                Node { top: Val::Percent(2.0), right: Val::Percent(1.5), align_items: AlignItems::FlexEnd, ..default() }
            }
        };
        commands.spawn((StatsBox, panel(false), BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)), Pickable::IGNORE, ChildOf(root)));
        commands.spawn((ConsoleBox, panel(true), BackgroundColor(Color::srgba(0.02, 0.02, 0.03, 0.82)), Pickable::IGNORE, ChildOf(root)));
        *drawn = Drawn { root: Some(root), ..default() };
        return; // filled in next frame
    }
    let resized = drawn.height != height;
    drawn.height = height;
    let size = (height / 42.0).clamp(11.0, 40.0);
    let font = |size: f32| TextFont { font_size: size, font_smoothing: FontSmoothing::None, ..default() };

    // The stats.
    drawn.stats_age += time.delta_secs();
    let stats: Vec<(String, Color)> = match times.as_deref() {
        Some(times) if shown.on_screen => {
            let numbers = numbers.as_deref().cloned().unwrap_or_default();
            stat_lines(&shown, times, &numbers).into_iter().map(|line| (format!("{}  {}", line.name, line.value).trim_end().to_owned(), stat_colour(line.rating))).collect()
        }
        _ => Vec::new(),
    };
    let due = drawn.stats_age >= STATS_EVERY || stats.len() != drawn.stats.len();
    if (due && stats != drawn.stats) || resized {
        drawn.stats_age = 0.0;
        if let Ok(entity) = stats_box.single() {
            commands.entity(entity).despawn_related::<Children>();
            for (text, colour) in &stats {
                commands.spawn((Text::new(text.clone()), font(size * 0.85), TextColor(*colour), TextLayout::new_with_justify(JustifyText::Right), Pickable::IGNORE, ChildOf(entity)));
            }
        }
        drawn.stats = stats;
    }

    // The console.
    let now = console.open.then(|| (said_lines(&log, console.from), format!("> {}_", console.typed)));
    if now != drawn.console || resized {
        if let Ok(entity) = console_box.single() {
            commands.entity(entity).despawn_related::<Children>();
            if let Some((said, line)) = &now {
                for (text, colour) in said {
                    commands.spawn((Text::new(text.clone()), font(size * 0.8), TextColor(*colour), Pickable::IGNORE, ChildOf(entity)));
                }
                commands.spawn((Text::new(line.clone()), font(size), TextColor(Color::WHITE), Pickable::IGNORE, ChildOf(entity)));
            }
        }
        drawn.console = now;
    }
    for (mut node, is_stats) in &mut boxes {
        let wanted = if is_stats.is_some() { !drawn.stats.is_empty() } else { drawn.console.is_some() };
        let display = if wanted { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
}

/// The last lines said since the console opened, each line of a message its own.
fn said_lines(log: &OutputLog, from: u64) -> Vec<(String, Color)> {
    let mut lines: Vec<(String, Color)> = Vec::new();
    for line in log.since(from) {
        let colour = match line.level {
            LogLevel::Error => Color::srgb(1.0, 0.42, 0.38),
            LogLevel::Warning => Color::srgb(1.0, 0.78, 0.35),
            LogLevel::Info => Color::srgb(0.78, 0.78, 0.8),
        };
        lines.extend(line.message.lines().map(|text| (text.to_owned(), colour)));
    }
    let skip = lines.len().saturating_sub(SAID_LINES);
    lines.split_off(skip)
}

fn stat_colour(rating: StatRating) -> Color {
    match rating {
        StatRating::Good => Color::srgb(0.45, 0.9, 0.45),
        StatRating::Slow => Color::srgb(1.0, 0.85, 0.3),
        StatRating::TooSlow => Color::srgb(1.0, 0.4, 0.35),
        StatRating::Plain => Color::srgb(0.85, 0.85, 0.85),
        StatRating::Heading => Color::srgb(0.6, 0.6, 0.62),
    }
}
