//! Where Play plays ([`PlayIn`], Play's options on the top bar and in Edit > Play,
//! kept in Preferences), and the one that isn't in the editor: In Its Own Program
//! (Unreal: Standalone Game), the game program beside the editor (the game's own,
//! or the engine's for a game without Rust code: [`GameProgram`]), on the
//! level as it is now, saved or not. The editor stays in editing meanwhile, and any
//! number of games can run; closing the game's window ends it.
//!
//! The engine starts and follows it (`nos_engine::standalone`): the level goes over
//! in a temporary copy, so its file, the undo steps and what's unsaved stay as they
//! are. Here are only the choice, what's handed over, and the toasts.

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    level::collect_level,
    prelude::*,
    project::project_dir,
    settings::is_unattended,
    standalone::{self, NotStarted, StandaloneEvent, StandaloneGame, StandaloneRun},
};
use serde::{Deserialize, Serialize};

use crate::{
    detach, new_window,
    preferences::Preferences,
    toast::{ToastId, ToastKind},
    ui::EditorState,
};

/// Where Play plays (Unreal's play modes; its "Selected Viewport" is our In
/// Viewport, its "New Editor Window" In a New Window). Simulate is always in the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayIn {
    #[default]
    Viewport,
    /// Played by the editor too, shown in a second window ([`new_window`]).
    NewWindow,
    OwnProgram,
}

impl PlayIn {
    pub const ALL: [Self; 3] = [Self::Viewport, Self::NewWindow, Self::OwnProgram];

    pub fn name(self) -> &'static str {
        match self {
            Self::Viewport => "In Viewport",
            Self::NewWindow => "In a New Window",
            Self::OwnProgram => "In Its Own Program",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Viewport => "In the editor, where the level is edited",
            Self::NewWindow => "In a window of its own, at the game's size, with the editor's panels on it as ever",
            Self::OwnProgram => "The game without the editor, in a window of its own, with the level as it is now, saved or not",
        }
    }

    /// `--play-in "In Its Own Program"`: one by its name, any case.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Its line in Play's options; true if it was chosen.
    pub fn line(self, ui: &mut egui::Ui, chosen: Self) -> bool {
        ui.radio(self == chosen, self.name()).on_hover_text(self.hint()).clicked()
    }
}

/// The game program In Its Own Program starts, beside the editor: the game's own,
/// built with its editor, or the engine's ([`crate::run`]'s `game_program`).
#[derive(Resource, Clone, Debug)]
pub struct GameProgram(pub std::path::PathBuf);

impl Default for GameProgram {
    fn default() -> Self {
        Self(standalone::game_program(standalone::ENGINE_GAME_PROGRAM))
    }
}

/// The games started, until each has ended, with the toast of one that's starting.
#[derive(Resource, Default)]
struct OwnPrograms(Vec<(StandaloneGame, Option<ToastId>)>);

pub fn build(app: &mut App) {
    app.init_resource::<OwnPrograms>()
        .init_resource::<GameProgram>()
        // What an editor that closed before its games left behind.
        .add_systems(Startup, || drop(std::thread::spawn(standalone::clear_leftovers)))
        .add_systems(Update, follow);
}

/// Play, where Play's options say; with `start_at`, the player stands there (Start
/// Here). Nothing if it's playing.
pub fn play(world: &mut World, start_at: Option<Transform>) {
    if world.get_resource::<State<EngineMode>>().is_some_and(|s| *s.get() == EngineMode::Playing) {
        return;
    }
    let chosen = world.get_resource::<Preferences>().map_or_else(PlayIn::default, |p| p.play_in);
    match (chosen, start_at) {
        (PlayIn::OwnProgram, _) => return start(world, start_at),
        (_, Some(place)) => crate::start_here::play_from(world, place),
        (_, None) => detach::play(world, false),
    }
    if chosen == PlayIn::NewWindow {
        new_window::open(world);
    }
}

/// Starts the level as it is now in a program of its own.
fn start(world: &mut World, start_at: Option<Transform>) {
    if world.resource::<EditorState>().cpp_build.is_running() {
        let why = "The game's C++ is being built: play once that's done";
        world.resource_mut::<EditorState>().toasts.push(ToastKind::Fail, COULDNT, why);
        return;
    }
    let mut run = run_of(world, start_at);
    // Nobody is there to close its window.
    if is_unattended() {
        let args = crate::screenshot::args();
        let Some(picture) = args.iter().position(|a| a == "--own-program-picture").and_then(|i| args.get(i + 1)) else {
            let why = "A run nobody is at needs --own-program-picture <file>: the game takes it and closes";
            world.resource_mut::<EditorState>().toasts.push(ToastKind::Fail, COULDNT, why);
            return;
        };
        run.more_args = ["--screenshot", picture].map(Into::into).to_vec();
    }
    let toast = world.resource_mut::<EditorState>().toasts.pending("Starting the game in its own program");
    world.resource_mut::<OwnPrograms>().0.push((StandaloneGame::start(run), Some(toast)));
}

/// What's handed over: the level as Save Level would write it now, and settings the
/// game saves kept apart from the player's own (beside the editor's files for the
/// project; Unreal: in the project's `Saved/`, not where a finished game's go), and
/// the editor's Play's save folder in place of the player's.
fn run_of(world: &mut World, start_at: Option<Transform>) -> StandaloneRun {
    let name = world.resource::<CurrentLevel>().name.clone();
    let project = project_dir();
    StandaloneRun {
        program: world.get_resource::<GameProgram>().cloned().unwrap_or_default().0,
        level: collect_level(world, &name),
        data: world.get_resource::<EditorState>().map(|state| state.data.unsaved_texts()).unwrap_or_default(),
        start_at,
        user_settings: Some(project.join(".editor").join("PlayedSettings.ron")),
        // The editor's Play's saves (`EditorSaveGames`), not the player's.
        save_folder: world.get_resource::<nos_engine::saves::SaveFolder>().and_then(|f| f.0.clone()),
        project,
        more_args: Vec::new(),
        // As they were last written: a bake writes them at once.
        lightmaps: world.get_resource::<nos_engine::lightmap::LevelLightmaps>().and_then(|l| l.file().map(std::path::Path::to_path_buf)),
        // As last written: each mesh built while editing is.
        navigation: world.get_resource::<nos_engine::nav::Navigation>().and_then(|n| n.kept_file().map(std::path::Path::to_path_buf)),
    }
}

/// Says what became of the games.
fn follow(mut games: ResMut<OwnPrograms>, mut state: ResMut<EditorState>) {
    if games.0.is_empty() {
        return;
    }
    for (game, toast) in &mut games.0 {
        let Some(event) = game.poll() else { continue };
        let Some((kind, text, sub_text)) = words(&event) else { continue };
        match kind {
            ToastKind::Fail => error!("{text}. {sub_text}"),
            _ => info!("{text}"),
        }
        match toast.take() {
            Some(toast) => state.toasts.finish(toast, kind, text, sub_text),
            None => drop(state.toasts.push(kind, text, sub_text)),
        }
    }
    games.0.retain(|(game, _)| !game.has_ended());
}

const COULDNT: &str = "Couldn't start the game in its own program";

/// How to have the game program `file` as new as the editor: built from the same code,
/// into the editor's folder.
fn how(file: &std::path::Path) -> String {
    let name = file.file_stem().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    format!("Build it from the same code as this editor, into the same folder: cargo build --bin {name}")
}

/// The toast for `event`: its kind, text and smaller text; none for one that needs
/// no words (its window was closed).
fn words(event: &StandaloneEvent) -> Option<(ToastKind, String, String)> {
    let name = |file: &std::path::Path| file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let why = match event {
        StandaloneEvent::Closed => return None,
        StandaloneEvent::Started => {
            let how = "Close its window to end it";
            return Some((ToastKind::Success, "Playing in its own program".into(), how.into()));
        }
        StandaloneEvent::Failed { how, log } => {
            return Some((ToastKind::Fail, format!("The game in its own program {how}"), format!("What it said: {}", log.display())));
        }
        StandaloneEvent::NotStarted(NotStarted::NoProgram(file)) => {
            let folder = file.parent().unwrap_or(file).display();
            format!("{} isn't beside the editor, in {folder}.\n{}", name(file), how(file))
        }
        StandaloneEvent::NotStarted(NotStarted::OtherVersion(file)) => {
            format!("{} was built from another version of the engine than this editor.\n{}", name(file), how(file))
        }
        StandaloneEvent::NotStarted(NotStarted::NoProject(why) | NotStarted::Other(why)) => why.clone(),
    };
    Some((ToastKind::Fail, COULDNT.into(), why))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history::EditorHistory,
        keep::tests::{editor, find},
        menu::{self, MenuCommand},
    };

    fn app() -> App {
        let mut app = editor();
        build(&mut app);
        app.world_mut().resource_mut::<Preferences>().play_in = PlayIn::OwnProgram;
        app
    }

    #[test]
    fn the_level_goes_over_as_it_is_now_and_stays_as_it_was() {
        let mut app = app();
        let file = std::env::temp_dir().join(format!("nos own program {}.level.ron", std::process::id()));
        app.world_mut().send_event(LevelCommand::Save(file.clone()));
        app.update();
        let saved = std::fs::read_to_string(&file).unwrap();
        // Moved, and not saved.
        let crate_ = find(&mut app, "Crate");
        app.world_mut().get_mut::<Transform>(crate_).unwrap().translation.x = 2.5;
        for _ in 0..5 {
            app.update();
        }
        let (step, unsaved) = (app.world().resource::<EditorHistory>().step(), app.world().resource::<EditorHistory>().unsaved());
        assert!(unsaved);

        let at = Transform::from_xyz(1.0, 0.0, 2.0);
        let run = run_of(app.world_mut(), Some(at));
        assert_eq!(Some(run.level.name.as_str()), file.file_name().unwrap().to_str().unwrap().strip_suffix(".level.ron"), "by its own name");
        let moved = run.level.objects.iter().find(|o| o.name == "Crate").unwrap();
        assert_eq!(moved.transform.translation[0], 2.5);
        assert_eq!(run.start_at, Some(at));
        assert!(run.user_settings.unwrap().starts_with(run.project.join(".editor")));
        assert_eq!(run.save_folder, None, "a test editor has no save folder: none given");
        app.insert_resource(nos_engine::saves::SaveFolder(Some("editor saves".into())));
        let run_again = run_of(app.world_mut(), None);
        assert_eq!(run_again.save_folder, Some("editor saves".into()), "the editor's Play's, never the player's");
        let args = run_again.args(&file);
        let given = args.iter().position(|a| a == nos_engine::saves::SAVE_FOLDER_FLAG).expect("--save-folder");
        assert_eq!(args[given + 1], "editor saves");

        menu::run(app.world_mut(), MenuCommand::Play);
        app.update();
        assert_eq!(*app.world().resource::<State<EngineMode>>().get(), EngineMode::Editing, "the editor goes on editing");
        let history = app.world().resource::<EditorHistory>();
        assert_eq!((history.step(), history.unsaved()), (step, true));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn play_goes_where_its_chosen_and_simulate_in_the_viewport() {
        for (chosen, command, plays_here) in [
            (PlayIn::Viewport, MenuCommand::Play, true),
            (PlayIn::NewWindow, MenuCommand::Play, true),
            (PlayIn::OwnProgram, MenuCommand::Play, false),
            (PlayIn::OwnProgram, MenuCommand::Simulate, true),
        ] {
            let mut app = app();
            app.world_mut().resource_mut::<Preferences>().play_in = chosen;
            menu::run(app.world_mut(), command);
            assert_eq!(app.world().resource::<OwnPrograms>().0.len(), usize::from(!plays_here), "{chosen:?} {command:?}");
            app.update();
            assert_eq!(*app.world().resource::<State<EngineMode>>().get() == EngineMode::Playing, plays_here, "{chosen:?} {command:?}");
        }
    }

    /// The tests' folder is no project, so what's said is that, once.
    #[test]
    fn one_that_cant_start_is_said() {
        let mut app = app();
        menu::run(app.world_mut(), MenuCommand::Play);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !app.world().resource::<OwnPrograms>().0.is_empty() {
            assert!(std::time::Instant::now() < until);
            app.update();
        }
        let toasts = app.world().resource::<EditorState>().toasts.list();
        let [toast] = toasts else { panic!("one toast: {toasts:?}") };
        assert_eq!((toast.kind, toast.text.as_str()), (ToastKind::Fail, COULDNT));
        assert!(toast.sub_text.contains("project.ron"), "{}", toast.sub_text);
    }

    #[test]
    fn what_became_of_it_is_said_in_words() {
        let said = |event| words(&event).map(|(kind, text, sub_text)| (kind, format!("{text}. {sub_text}")));
        assert_eq!(said(StandaloneEvent::Closed), None);
        assert_eq!(said(StandaloneEvent::Started).unwrap().0, ToastKind::Success);
        let program = std::path::PathBuf::from("bin/nos_game.exe");
        let (kind, text) = said(StandaloneEvent::NotStarted(NotStarted::NoProgram(program.clone()))).unwrap();
        assert!(kind == ToastKind::Fail && text.contains("nos_game.exe isn't beside the editor, in bin") && text.contains("cargo build --bin nos_game"), "{text}");
        assert!(!text.contains("run.cmd"), "a script's name isn't the engine's to know: {text}");
        let (_, text) = said(StandaloneEvent::NotStarted(NotStarted::OtherVersion(program))).unwrap();
        assert!(text.contains("another version of the engine") && text.contains("cargo build --bin nos_game"), "{text}");
        // A game's own program, built with its own editor, is named.
        let (_, text) = said(StandaloneEvent::NotStarted(NotStarted::NoProgram("bin/my_game.exe".into()))).unwrap();
        assert!(text.contains("my_game.exe isn't beside the editor") && text.contains("cargo build --bin my_game"), "{text}");
        let failed = StandaloneEvent::Failed { how: "crashed (0xC0000005)".into(), log: "runs/1-0/game.log".into() };
        let (kind, text) = said(failed).unwrap();
        assert!(kind == ToastKind::Fail && text.contains("crashed (0xC0000005)") && text.contains("game.log"), "{text}");
    }

    #[test]
    fn the_choice_is_kept_and_older_files_still_read() {
        let chosen = Preferences { play_in: PlayIn::OwnProgram, ..default() };
        let text = ron::ser::to_string(&chosen).unwrap();
        assert_eq!(Preferences::from_files(Some(&text), None).0, chosen);
        assert_eq!(Preferences::from_files(Some("(startup_level: EditorStartLevel)"), None).0.play_in, PlayIn::Viewport);
        assert_eq!(PlayIn::named("in its own program"), Some(PlayIn::OwnProgram));
        assert_eq!(PlayIn::named("In a new window"), Some(PlayIn::NewWindow));
    }
}
