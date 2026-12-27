//! The `game` and `saves` groups: the game's flags, counts, numbers and texts by name, kept
//! across levels until play stops, and saving them in slots of the player's
//! save folder. What they are and where saves go: [`crate::saves`].

use bevy::prelude::*;

use super::{
    group::{GameGroup, SavesGroup},
    StopSet,
};
use crate::{
    saves::{self, GameValues, SaveFolder},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<GameValues>()
        // Play In Editor starts as a game does, with none; Stop leaves none.
        .add_systems(OnEnter(EngineMode::Playing), forget_values)
        .add_systems(OnExit(EngineMode::Playing), forget_values.in_set(StopSet::Cleanup));
}

fn forget_values(mut values: ResMut<GameValues>) {
    *values = GameValues::default();
}

impl GameGroup<'_, '_> {
    fn values(&mut self) -> Mut<'_, GameValues> {
        self.ctx.ecs.get_resource_or_init::<GameValues>()
    }

    /// Turns a flag of the game on or off: a name of the game's own ("tape
    /// taken"), as it is (capitals count); an empty one is none. Lasts across
    /// levels until play stops; saved with [`SavesGroup::save`]. Unreal: a
    /// `bool` of the `UGameInstance`, or adding a Gameplay Tag to a container
    /// (`FGameplayTagContainer::AddTag` / `RemoveTag`).
    pub fn set_flag(mut self, name: &str, on: bool) {
        self.values().set_flag(name, on);
    }

    /// Whether the flag is on: false unless set. Unreal:
    /// `FGameplayTagContainer::HasTagExact`.
    pub fn flag(self, name: &str) -> bool {
        self.ctx.ecs.get_resource::<GameValues>().is_some_and(|v| v.flag(name))
    }

    /// Sets a count of the game, a whole number, by name as a flag is. Unreal:
    /// an `int32` of the `UGameInstance`.
    pub fn set_count(mut self, name: &str, value: i32) {
        self.values().set_count(name, value);
    }

    /// The count: 0 unless set.
    pub fn count(self, name: &str) -> i32 {
        self.ctx.ecs.get_resource::<GameValues>().map_or(0, |v| v.count(name))
    }

    /// Adds `amount` (less than 0 takes away) to a count and gives what it is
    /// now, kept within an `i32`. 0 for an empty name. Unreal: `++` on the game
    /// instance's variable.
    pub fn add_to_count(mut self, name: &str, amount: i32) -> i32 {
        let mut values = self.values();
        let now = values.count(name).saturating_add(amount);
        values.set_count(name, now);
        values.count(name)
    }

    /// Sets a number of the game, any (2.5, -1), by name as a flag is: where the
    /// player stood, how much light a battery has left. What isn't a number (NaN,
    /// infinite) is left out. Unreal: a `float` of the `UGameInstance`; Unity:
    /// `PlayerPrefs.SetFloat`.
    pub fn set_number(mut self, name: &str, value: f32) {
        self.values().set_number(name, value);
    }

    /// The number: 0 unless set. Unity: `PlayerPrefs.GetFloat`.
    pub fn number(self, name: &str) -> f32 {
        self.ctx.ecs.get_resource::<GameValues>().map_or(0.0, |v| v.number(name))
    }

    /// Sets a text of the game by name as a flag is: the level the player is in,
    /// the names of what they carry; "" takes it away. Unreal: an `FString` of the
    /// `UGameInstance`; Unity: `PlayerPrefs.SetString`.
    pub fn set_text(mut self, name: &str, value: &str) {
        self.values().set_text(name, value);
    }

    /// The text: "" unless set. Unity: `PlayerPrefs.GetString`.
    pub fn text(self, name: &str) -> String {
        self.ctx.ecs.get_resource::<GameValues>().map_or(String::new(), |v| v.text(name).to_owned())
    }

    /// Every flag off, every count and number 0 and every text "", as play starts:
    /// for a new game from a menu. Unreal: a new `UGameInstance` (a game started
    /// again).
    pub fn clear(mut self) {
        *self.values() = GameValues::default();
    }
}

impl SavesGroup<'_, '_> {
    fn file_of(&self, slot: &str) -> Option<std::path::PathBuf> {
        self.ctx.ecs.get_resource::<SaveFolder>().cloned().unwrap_or_default().file_of(slot)
    }

    /// Saves the game's flags, counts, numbers and texts ([`GameGroup`]) in the slot, a file of
    /// the player's save folder (`%LOCALAPPDATA%\<game>\SaveGames\<slot>.sav`;
    /// in the editor's Play, `EditorSaveGames`), over what it held. A slot's
    /// name is 1 to 64 English letters, digits, spaces, `_` and `-`. Written whole or
    /// not at all; false if it couldn't be (the log says why). Unreal:
    /// `UGameplayStatics::SaveGameToSlot`.
    pub fn save(self, slot: &str) -> bool {
        let Some(file) = self.file_of(slot) else { return false };
        let values = self.ctx.ecs.get_resource::<GameValues>().cloned().unwrap_or_default();
        match saves::write_save(&file, &values) {
            Ok(()) => true,
            Err(e) => {
                warn!("{}: can't save: {e}", file.display());
                false
            }
        }
    }

    /// Puts the values saved in the slot in place of the game's now.
    /// False if there's no such save or it can't be read (then they stay as
    /// they are; a broken file is said in the log). The level isn't changed:
    /// what reads them reads them from now on. Unreal:
    /// `UGameplayStatics::LoadGameFromSlot`.
    pub fn load(self, slot: &str) -> bool {
        let Some(file) = self.file_of(slot) else { return false };
        if !file.exists() {
            return false;
        }
        match saves::read_save(&file) {
            Ok(values) => {
                self.ctx.ecs.insert_resource(values);
                true
            }
            Err(e) => {
                warn!("{}: can't read the save: {e}", file.display());
                false
            }
        }
    }

    /// Whether the slot holds a save; false, without a word in the log, in a run
    /// that saves nothing. Unreal: `UGameplayStatics::DoesSaveGameExist`.
    pub fn exists(self, slot: &str) -> bool {
        let saves_nothing = self.ctx.ecs.get_resource::<SaveFolder>().is_none_or(|f| f.0.is_none());
        !saves_nothing && self.file_of(slot).is_some_and(|f| f.is_file())
    }

    /// Deletes the slot's save; true if there was one and it's gone. Called
    /// `remove`, as `delete` is a word of C++'s own. Unreal:
    /// `UGameplayStatics::DeleteGameInSlot`.
    pub fn remove(self, slot: &str) -> bool {
        let Some(file) = self.file_of(slot) else { return false };
        file.is_file() && std::fs::remove_file(&file).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bevy::prelude::*;

    use crate::{
        actor::ActorContext,
        level::{replace_level, spawn_object, Level, LevelObjectData, ObjectKind},
        saves::{GameValues, SaveFolder},
        testing::{run, stop, test_app},
        EngineMode,
    };

    fn someone(app: &mut App) -> Entity {
        let data = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let e = spawn_object(app.world_mut(), &data);
        run(app, 0.05);
        e
    }

    fn with<R>(app: &mut App, f: impl FnOnce(&mut ActorContext) -> R) -> R {
        let entity = someone(app);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity };
        f(&mut ctx)
    }

    fn temp_folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_engine_game_values_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn flags_and_counts_last_across_levels_until_stop() {
        let mut app = test_app(60.0);
        run(&mut app, 0.05);
        with(&mut app, |ctx| {
            ctx.game().set_flag("tape taken", true);
            assert_eq!(ctx.game().add_to_count("cold spots", 1), 1);
            assert_eq!(ctx.game().add_to_count("cold spots", 2), 3);
            assert_eq!(ctx.game().add_to_count("", 2), 0, "no name, no count");
            ctx.game().set_count("lives", i32::MAX);
            assert_eq!(ctx.game().add_to_count("lives", 1), i32::MAX, "kept within");
        });
        // Another level.
        app.init_resource::<crate::bake::BakeCountdown>().init_resource::<crate::level::CurrentLevel>();
        replace_level(app.world_mut(), &Level::empty("Next"));
        run(&mut app, 0.1);
        with(&mut app, |ctx| {
            assert!(ctx.game().flag("tape taken") && !ctx.game().flag("tape"));
            assert_eq!(ctx.game().count("cold spots"), 3);
            ctx.game().set_flag("tape taken", false);
            assert!(!ctx.game().flag("tape taken"));
        });
        stop(&mut app);
        assert_eq!(*app.world().resource::<GameValues>(), GameValues::default(), "none after Stop");

        // Play again starts with none, also if something set some meanwhile.
        app.world_mut().resource_mut::<GameValues>().set_flag("left over", true);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.05);
        with(&mut app, |ctx| {
            assert!(!ctx.game().flag("left over"), "Play starts with none");
            ctx.game().set_flag("a", true);
            ctx.game().set_count("b", 4);
            ctx.game().clear();
            assert!(!ctx.game().flag("a") && ctx.game().count("b") == 0, "cleared");
        });
    }

    #[test]
    fn a_slot_keeps_the_values_until_loaded_or_deleted() {
        let folder = temp_folder("slots");
        let mut app = test_app(60.0);
        app.insert_resource(SaveFolder(Some(folder.clone())));
        run(&mut app, 0.05);
        with(&mut app, |ctx| {
            assert!(!ctx.saves().exists("Slot 1"));
            assert!(!ctx.saves().load("Slot 1"), "nothing to load");
            ctx.game().set_flag("tape taken", true);
            ctx.game().set_count("cold spots", 2);
            assert!(ctx.saves().save("Slot 1"));
            assert!(ctx.saves().exists("Slot 1"));
            ctx.game().clear();
            ctx.game().set_flag("later", true);
            assert!(ctx.saves().load("Slot 1"));
            assert!(ctx.game().flag("tape taken") && !ctx.game().flag("later"), "in place of what there was");
            assert_eq!(ctx.game().count("cold spots"), 2);
        });
        assert!(folder.join("Slot 1.sav").is_file(), "the slot's own file");

        // After Stop and Play again (none then), and through another run's values.
        stop(&mut app);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.05);
        with(&mut app, |ctx| {
            assert!(!ctx.game().flag("tape taken"));
            assert!(ctx.saves().load("Slot 1"));
            assert!(ctx.game().flag("tape taken"));

            // Names that aren't one file of the folder are refused, nothing written.
            for bad in ["", "../Slot 1", "a/b", "C:\\x", "CON", " Slot 1"] {
                assert!(!ctx.saves().save(bad), "{bad:?}");
                assert!(!ctx.saves().exists(bad) && !ctx.saves().load(bad) && !ctx.saves().remove(bad));
            }
            // A broken save is left alone, and so are the values.
            ctx.game().set_count("cold spots", 7);
            std::fs::write(folder.join("Broken.sav"), "(flags: [").unwrap();
            assert!(ctx.saves().exists("Broken") && !ctx.saves().load("Broken"));
            assert_eq!(ctx.game().count("cold spots"), 7);

            assert!(ctx.saves().remove("Slot 1"));
            assert!(!ctx.saves().exists("Slot 1") && !ctx.saves().remove("Slot 1"), "gone");
        });
        let mut left: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name()).collect();
        left.sort();
        assert_eq!(left, ["Broken.sav"], "nothing written outside, nothing left beside");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn without_a_save_folder_nothing_is_saved() {
        let mut app = test_app(60.0);
        app.insert_resource(SaveFolder(None));
        run(&mut app, 0.05);
        with(&mut app, |ctx| {
            ctx.game().set_flag("a", true);
            assert!(!ctx.saves().save("Slot 1") && !ctx.saves().exists("Slot 1"));
            assert!(!ctx.saves().load("Slot 1") && !ctx.saves().remove("Slot 1"));
            assert!(ctx.game().flag("a"));
        });
        // A test app has none of its own: a test never writes a player's saves.
        assert!(test_app(60.0).world().get_resource::<SaveFolder>().is_none());
    }
}
