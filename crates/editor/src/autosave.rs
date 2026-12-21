//! Keeps a copy of unsaved work in `.editor/`, and offers it after a crash.
//!
//! The copy is written a while after a change (a minute unless Preferences >
//! Autosave says otherwise; never when it's off) and, whatever it says, right
//! before playing.
//! It's removed as soon as nothing is unsaved, so finding one at the start means
//! the editor didn't close normally.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use nos_engine::{
    level::{collect_level, replace_level, write_safely},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{
    history::{look_as_play_starts, EditorHistory},
    preferences::{AutosavePreferences, Preferences},
    theme,
    ui::EditorState,
};

pub struct AutosavePlugin;

impl Plugin for AutosavePlugin {
    fn build(&self, app: &mut App) {
        // Taking pictures from a terminal isn't work to keep.
        if std::env::args().any(|a| a == "--screenshot" || a == "--ui-screenshot") {
            return;
        }
        let file = crate::ui::editor_dir().join("autosave.ron");
        app.insert_resource(Autosave::new(file))
            .add_systems(Update, (|world: &mut World| keep(world, false)).run_if(in_state(EngineMode::Editing)))
            .add_systems(OnExit(EngineMode::Editing), keep_before_play.after(look_as_play_starts));
    }
}

fn keep_before_play(world: &mut World) {
    keep(world, true);
}

#[derive(Serialize, Deserialize)]
struct Copy {
    name: String,
    /// The file it's an unsaved version of.
    path: Option<PathBuf>,
    level: Level,
}

#[derive(Resource)]
pub struct Autosave {
    file: PathBuf,
    /// From a session that ended badly, until the user decides.
    found: Option<(Copy, String)>,
    /// The file has a copy of this session.
    written: bool,
    /// The undo step it shows.
    step: Option<u64>,
    /// When the first change not yet kept was seen: the next copy is due
    /// Preferences' Every after it (worked out each frame, so a new Every
    /// counts for a copy already waiting).
    since: Option<f32>,
}

impl Autosave {
    fn new(file: PathBuf) -> Self {
        let found = std::fs::read_to_string(&file).ok().and_then(|text| {
            let mut copy: Copy = ron::from_str(&text).map_err(|e| error!("{}: {e}", file.display())).ok()?;
            // One kept before the sun, ambient light and fog were objects, as `Level::load` does.
            let old = copy.level.environment.old_world_light();
            copy.level.objects.splice(0..0, old);
            let age = file.metadata().ok().and_then(|m| m.modified().ok()?.elapsed().ok());
            Some((copy, age.map_or_else(String::new, |age| ago(age.as_secs()))))
        });
        Self { file, found, written: false, step: None, since: None }
    }

    fn remove(&mut self) {
        (self.written, self.step, self.since) = (false, None, None);
        if let Err(e) = std::fs::remove_file(&self.file) {
            error!("{}: {e}", self.file.display());
        }
    }
}

fn ago(seconds: u64) -> String {
    let (count, unit) = match seconds / 60 {
        0 => return "less than a minute ago".into(),
        minutes @ 1..60 => (minutes, "minute"),
        minutes @ 60..1440 => (minutes / 60, "hour"),
        minutes => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

/// Writes or removes the copy when it's time.
fn keep(world: &mut World, now: bool) {
    let history = world.resource::<EditorHistory>();
    let (unsaved, step, busy) = (history.unsaved(), history.step(), history.busy());
    let time = world.resource::<Time<Real>>().elapsed_secs();
    // Preferences > Autosave: how long after a change, or no timed copies at
    // all (the one right before playing, `now`, is always kept: it's what
    // brings work back if the game's code crashes the editor).
    let wait_for = world.get_resource::<Preferences>().map_or_else(|| AutosavePreferences::default().wait(), |p| p.autosave.wait());
    let posed = world.resource::<ActiveSequence>().playing;
    let mut autosave = world.resource_mut::<Autosave>();
    if autosave.found.is_some() {
        return; // don't write over it
    }
    if !unsaved {
        if autosave.written {
            autosave.remove();
        }
        autosave.since = None;
        return;
    }
    if autosave.step == Some(step) {
        return;
    }
    let since = *autosave.since.get_or_insert(time);
    if !now {
        // Off: no timed copies.
        let Some(wait_for) = wait_for else { return };
        // In the middle of a drag or of typing it can wait a bit, but not forever.
        let due = since + if busy || posed { 2.0 * wait_for } else { wait_for };
        if time < due {
            return;
        }
    }
    autosave.since = None;
    // Also if it fails, or it would try again every frame.
    autosave.step = Some(step);
    let file = autosave.file.clone();
    let CurrentLevel { name, path, .. } = world.resource::<CurrentLevel>().clone();
    let copy = Copy { level: collect_level(world, &name), name, path };
    let result = ron::ser::to_string_pretty(&copy, default())
        .map_err(|e| e.to_string())
        .and_then(|text| write_safely(&file, &text));
    match result {
        Ok(()) => {
            debug!("Kept a copy of unsaved work");
            world.resource_mut::<Autosave>().written = true;
        }
        Err(e) => {
            error!("Autosave: {e}");
            world.resource_mut::<EditorState>().toasts.fail(format!("Autosave failed: {e}"));
        }
    }
}

/// Opens the copy, as unsaved changes to its level.
fn recover(world: &mut World) {
    let mut autosave = world.resource_mut::<Autosave>();
    let Some((copy, _)) = autosave.found.take() else { return };
    autosave.written = true;
    replace_level(world, &copy.level);
    let mut current = world.resource_mut::<CurrentLevel>();
    let recovered = format!("Recovered {} objects", copy.level.objects.len());
    current.message = Some(recovered.clone());
    current.name = copy.name;
    // Windows and WSL write paths differently.
    current.path = copy.path.filter(|path| path.exists());
    world.resource_mut::<EditorHistory>().opens_unsaved = true;
    let mut state = world.resource_mut::<EditorState>();
    state.selected.clear();
    state.level_has_keys();
    state.toasts.success(recovered);
}

/// "The editor didn't close normally."
pub fn ui_recover(mut contexts: EguiContexts, autosave: Option<ResMut<Autosave>>, mut commands: Commands) {
    let (Some(ctx), Some(mut autosave)) = (contexts.try_ctx_mut(), autosave) else { return };
    let Some((copy, age)) = &autosave.found else { return };
    let mut throw_away = false;
    egui::Modal::new("recover".into()).show(ctx, |ui| {
        ui.set_width(380.0);
        let name = if copy.name.is_empty() { "Untitled" } else { &copy.name };
        ui.label(egui::RichText::new("The editor didn't close normally").font(theme::bold(15.0)));
        ui.add_space(4.0);
        ui.label(format!("There are unsaved changes to {name}, from {age}. Your saved file is still as it was."));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::tool_button(ui, "Recover", theme::ACCENT_FILL, true).clicked() {
                commands.queue(recover);
            }
            throw_away = ui.button("Throw away").clicked();
        });
    });
    if throw_away {
        autosave.found = None;
        autosave.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unsaved_work_and_brings_it_back() {
        let file = std::env::temp_dir().join(format!("nos_autosave_{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let start = || {
            let mut app = App::new();
            app.add_plugins(bevy::state::app::StatesPlugin)
                .init_resource::<EditorState>()
                .init_resource::<CurrentLevel>()
                .init_resource::<ActiveSequence>()
                .init_resource::<NosEnvironment>()
                .init_resource::<nos_engine::bake::BakeCountdown>()
                .init_resource::<ButtonInput<KeyCode>>()
                .init_resource::<ButtonInput<MouseButton>>()
                .init_resource::<Time<Real>>()
                .init_resource::<bevy_egui::EguiUserTextures>()
                .init_state::<EngineMode>()
                .add_plugins(crate::history::HistoryPlugin)
                .insert_resource(Autosave::new(file.clone()));
            app.update();
            app
        };
        let mut app = start();
        assert!(app.world().resource::<Autosave>().found.is_none());
        let lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
        let id = spawn_object(app.world_mut(), &lamp);
        app.update();
        keep(app.world_mut(), false);
        assert!(!file.exists(), "not at once");
        keep(app.world_mut(), true);
        assert!(file.exists());

        // It crashed. The next one finds it.
        let mut next = start();
        assert!(next.world().resource::<Autosave>().found.is_some());
        recover(next.world_mut());
        next.update();
        keep(next.world_mut(), false);
        assert_eq!(collect_level(next.world_mut(), "").objects, [lamp]);
        assert!(next.world().resource::<EditorHistory>().unsaved());
        assert!(file.exists(), "kept until it's saved");
        next.world_mut().resource_mut::<CurrentLevel>().saves += 1;
        next.update();
        keep(next.world_mut(), false);
        assert!(!file.exists());

        // Undoing everything leaves nothing to keep either.
        app.world_mut().entity_mut(id).insert(Locked);
        app.update();
        keep(app.world_mut(), true);
        assert!(file.exists());
        for _ in 0..2 {
            app.world_mut().resource_mut::<EditorHistory>().request =
                Some(crate::history::HistoryRequest::Undo);
            app.update();
        }
        keep(app.world_mut(), false);
        assert!(!file.exists());
    }

    /// A copy kept before the level's sun was an object brings it back as one.
    #[test]
    fn an_older_copys_sun_comes_back_as_an_object() {
        let file = std::env::temp_dir().join(format!("nos_autosave_old_{}.ron", std::process::id()));
        let old = "(name: \"Old\", path: None, level: (name: \"Old\", environment: (sun_intensity: 2.0), objects: []))";
        std::fs::write(&file, old).unwrap();
        let found = Autosave::new(file.clone()).found;
        std::fs::remove_file(&file).unwrap();
        let objects = found.expect("read").0.level.objects;
        assert_eq!(objects.len(), 1);
        assert!(matches!(objects[0].kind, ObjectKind::DirectionalLight(sun) if sun.intensity == 2.0), "{objects:?}");
    }

    #[test]
    fn keeps_only_the_copy_before_playing_when_preferences_turn_it_off() {
        let file = std::env::temp_dir().join(format!("nos_autosave_off_{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .init_resource::<EditorState>()
            .init_resource::<CurrentLevel>()
            .init_resource::<ActiveSequence>()
            .init_resource::<NosEnvironment>()
            .init_resource::<nos_engine::bake::BakeCountdown>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<Time<Real>>()
            .init_resource::<bevy_egui::EguiUserTextures>()
            .init_state::<EngineMode>()
            .add_plugins(crate::history::HistoryPlugin)
            .insert_resource(Autosave::new(file.clone()));
        let mut preferences = Preferences::default();
        preferences.autosave.on = false;
        app.insert_resource(preferences);
        app.update();
        spawn_object(app.world_mut(), &LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty));
        app.update();
        // The change noted now, so an hour later a timed copy would be due if it were on.
        keep(app.world_mut(), false);
        assert!(!file.exists(), "nothing kept at once");
        // Long after the change: no timed copy.
        app.world_mut().resource_mut::<Time<Real>>().advance_by(std::time::Duration::from_secs(3600));
        keep(app.world_mut(), false);
        assert!(!file.exists(), "no timed copy while it's off");
        // Right before playing: always kept.
        keep(app.world_mut(), true);
        assert!(file.exists(), "the copy before playing is kept");
        let _ = std::fs::remove_file(&file);
    }

    /// An edit the mouse still holds as Play starts is in the copy.
    #[test]
    fn the_copy_before_playing_has_an_edit_still_held() {
        let file = std::env::temp_dir().join(format!("nos_autosave_held_{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut app = crate::keep::tests::editor();
        app.insert_resource(Autosave::new(file.clone()));
        app.add_systems(OnExit(EngineMode::Editing), keep_before_play.after(look_as_play_starts));
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        app.update();
        crate::keep::tests::edit(&mut app, "Wall", |o| o.transform.translation[0] = 9.0);
        app.update();
        assert!(!app.world().resource::<EditorHistory>().unsaved(), "still held");
        crate::keep::tests::play(&mut app);
        let text = std::fs::read_to_string(&file).expect("the copy right before playing");
        std::fs::remove_file(&file).unwrap();
        assert!(text.contains("9.0"), "{text}");
    }

    #[test]
    fn a_new_interval_counts_for_a_copy_already_waiting() {
        let file = std::env::temp_dir().join(format!("nos_autosave_every_{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .init_resource::<EditorState>()
            .init_resource::<CurrentLevel>()
            .init_resource::<ActiveSequence>()
            .init_resource::<NosEnvironment>()
            .init_resource::<nos_engine::bake::BakeCountdown>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<Time<Real>>()
            .init_resource::<bevy_egui::EguiUserTextures>()
            .init_state::<EngineMode>()
            .add_plugins(crate::history::HistoryPlugin)
            .insert_resource(Autosave::new(file.clone()));
        let mut preferences = Preferences::default();
        preferences.autosave.minutes = 60;
        app.insert_resource(preferences);
        app.update();
        spawn_object(app.world_mut(), &LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty));
        app.update();
        keep(app.world_mut(), false);
        app.world_mut().resource_mut::<Time<Real>>().advance_by(std::time::Duration::from_secs(120));
        keep(app.world_mut(), false);
        assert!(!file.exists(), "two minutes of an hour");
        app.world_mut().resource_mut::<Preferences>().autosave.minutes = 1;
        keep(app.world_mut(), false);
        assert!(file.exists(), "a minute after the change was due a minute ago");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn says_how_long_ago() {
        assert_eq!(ago(20), "less than a minute ago");
        assert_eq!(ago(61), "1 minute ago");
        assert_eq!(ago(3 * 3600), "3 hours ago");
    }
}
