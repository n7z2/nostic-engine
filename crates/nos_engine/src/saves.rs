//! The game's own values and saving them: flags, counts, numbers and text by name that last
//! the whole game, across levels, until play stops (Unreal: variables of a
//! `UGameInstance`, Gameplay Tags for flags; Godot: an autoload's variables),
//! and a save of them in a slot of the player's save folder (Unreal:
//! `USaveGame` with `UGameplayStatics::SaveGameToSlot` and the rest; Unity:
//! `PlayerPrefs` for the simplest). Game code uses the `game` and `saves`
//! groups (`ctx.game()`, `ctx.saves()`; C++ `game`, `saves`).
//!
//! A save holds what game code put in those values: where the player is, what
//! they carry and which level they're in are the game's to put there (numbers and
//! text), as Unreal's `USaveGame` holds a game's own fields.
//!
//! Where saves go ([`SaveFolder`]): the player's own folder for this game,
//! `%LOCALAPPDATA%\<project name>\SaveGames` on Windows, never the project's;
//! the editor's Play its own, `EditorSaveGames` beside it, so testing never
//! touches a player's saves; `--save-folder <folder>` another. A run with nobody
//! at it (`--unattended`, a picture) has none unless given one: it saves nothing.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{project::ProjectSettings, settings};

/// The game's flags, counts, numbers and text, by name, as game code set them:
/// what lasts from one level to the next, empty again as play starts and stops. A
/// flag is on or off (off unless set); a count a whole number and a number any (0
/// unless set); a text "" unless set. Unreal: a `UGameInstance`'s variables,
/// Gameplay Tags for flags.
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameValues {
    /// The flags that are on.
    flags: BTreeSet<String>,
    /// The counts that aren't 0.
    counts: BTreeMap<String, i32>,
    /// The numbers that aren't 0.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    numbers: BTreeMap<String, f32>,
    /// The texts that aren't empty.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    texts: BTreeMap<String, String>,
}

impl GameValues {
    /// Turns a flag on or off; a name that's empty is none.
    pub fn set_flag(&mut self, name: &str, on: bool) {
        if name.is_empty() {
            return;
        }
        if on {
            self.flags.insert(name.to_owned());
        } else {
            self.flags.remove(name);
        }
    }

    /// Whether the flag is on: false unless set.
    pub fn flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }

    /// Sets a count; a name that's empty is none.
    pub fn set_count(&mut self, name: &str, value: i32) {
        if name.is_empty() {
            return;
        }
        if value == 0 {
            self.counts.remove(name);
        } else {
            self.counts.insert(name.to_owned(), value);
        }
    }

    /// The count: 0 unless set.
    pub fn count(&self, name: &str) -> i32 {
        self.counts.get(name).copied().unwrap_or(0)
    }

    /// Sets a number; a name that's empty is none, and what isn't a number (NaN,
    /// infinite) is left out.
    pub fn set_number(&mut self, name: &str, value: f32) {
        if name.is_empty() || !value.is_finite() {
            return;
        }
        if value == 0.0 {
            self.numbers.remove(name);
        } else {
            self.numbers.insert(name.to_owned(), value);
        }
    }

    /// The number: 0 unless set.
    pub fn number(&self, name: &str) -> f32 {
        self.numbers.get(name).copied().unwrap_or(0.0)
    }

    /// Sets a text; a name that's empty is none.
    pub fn set_text(&mut self, name: &str, value: &str) {
        if name.is_empty() {
            return;
        }
        if value.is_empty() {
            self.texts.remove(name);
        } else {
            self.texts.insert(name.to_owned(), value.to_owned());
        }
    }

    /// The text: "" unless set.
    pub fn text(&self, name: &str) -> &str {
        self.texts.get(name).map_or("", String::as_str)
    }

    /// The flags that are on, by name.
    pub fn flags(&self) -> impl Iterator<Item = &str> {
        self.flags.iter().map(String::as_str)
    }

    /// The counts that aren't 0, by name.
    pub fn counts(&self) -> impl Iterator<Item = (&str, i32)> {
        self.counts.iter().map(|(name, count)| (name.as_str(), *count))
    }
}

/// A save's file is its slot's name with this extension: `<slot>.sav`.
pub const SAVE_EXTENSION: &str = "sav";

/// The command line's flag for another save folder, after it.
pub const SAVE_FOLDER_FLAG: &str = "--save-folder";

/// The folder of the player's saves, in their own folder for this game
/// ([`settings::player_folder`]). Unreal: `Saved/SaveGames`.
pub const PLAYER_SAVES: &str = "SaveGames";

/// The editor's Play's, beside the player's.
pub const EDITOR_SAVES: &str = "EditorSaveGames";

/// Characters a slot's name has at most.
pub const SLOT_NAME_MAX: usize = 64;

/// Where saves are written and read: none for a run that saves nothing (tests,
/// a picture), which then says so in the log.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveFolder(pub Option<PathBuf>);

impl SaveFolder {
    /// The running game's: the folder after `--save-folder`, else none in a run
    /// with nobody at it ([`settings::is_unattended`]), else the player's own
    /// (`%LOCALAPPDATA%\<project name>\SaveGames` on Windows).
    pub fn for_game(project: &ProjectSettings, args: &[String]) -> Self {
        Self::chosen(project, args, PLAYER_SAVES)
    }

    /// The editor's Play's, as [`SaveFolder::for_game`] with `EditorSaveGames`
    /// in place of the player's `SaveGames`.
    pub fn for_editor(project: &ProjectSettings, args: &[String]) -> Self {
        Self::chosen(project, args, EDITOR_SAVES)
    }

    fn chosen(project: &ProjectSettings, args: &[String], folder: &str) -> Self {
        if let Some(given) = args.iter().position(|a| a == SAVE_FOLDER_FLAG).and_then(|i| args.get(i + 1)) {
            return Self(Some(PathBuf::from(given)));
        }
        if settings::unattended_arg(args) {
            return Self(None);
        }
        Self(settings::player_folder(project).map(|p| p.join(folder)))
    }

    /// The file of a slot, if there's a folder and the name is one
    /// ([`is_slot_name`]); else says why in the log.
    pub fn file_of(&self, slot: &str) -> Option<PathBuf> {
        if !is_slot_name(slot) {
            warn!(
                "\"{slot}\" isn't a save slot's name: 1 to {SLOT_NAME_MAX} English letters, digits, spaces, _ and -, \
                 not starting or ending with a space"
            );
            return None;
        }
        let Some(folder) = &self.0 else {
            warn!("this run has no save folder ({SAVE_FOLDER_FLAG} gives one): slot \"{slot}\" isn't saved or read");
            return None;
        };
        Some(folder.join(format!("{slot}.{SAVE_EXTENSION}")))
    }
}

/// Whether `slot` can name a save: 1 to [`SLOT_NAME_MAX`] characters, each an
/// English letter (`A`-`Z`, `a`-`z`), a digit `0`-`9`, a space, `_` or `-`,
/// not starting or ending with a space, and not a name Windows keeps for a
/// device (`CON`, `NUL`, `COM1`...; it takes `COM¹` for one too, so only ASCII).
/// So it's always one file in the save folder, never a path elsewhere.
pub fn is_slot_name(slot: &str) -> bool {
    let length = slot.chars().count();
    (1..=SLOT_NAME_MAX).contains(&length)
        && slot.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'))
        && !slot.starts_with(' ')
        && !slot.ends_with(' ')
        && !settings::is_device_name(slot)
}

/// Writes the values to the file, safely: to a file beside it first, then put
/// in its place, so a crash or a full disk never leaves half a save. Unreal:
/// `UGameplayStatics::SaveGameToSlot`.
pub fn write_save(file: &Path, values: &GameValues) -> Result<(), String> {
    let text = ron::ser::to_string_pretty(values, ron::ser::PrettyConfig::new()).map_err(|e| e.to_string())?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let mut beside = file.as_os_str().to_owned();
    beside.push(".tmp");
    let beside = PathBuf::from(beside);
    let written = std::fs::File::create(&beside).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    // Replaces the save that's there (on Windows too: MoveFileEx's replace).
    let result = written.and_then(|()| std::fs::rename(&beside, file)).map_err(|e| e.to_string());
    if result.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    result
}

/// The values in a save file. Unreal: `UGameplayStatics::LoadGameFromSlot`.
pub fn read_save(file: &Path) -> Result<GameValues, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    ron::from_str(&text).map_err(|e| e.to_string())
}

/// The running game's save folder ([`SaveFolder::for_game`]), unless the app
/// has one already (the editor puts its own).
pub struct SavesPlugin;

impl Plugin for SavesPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<SaveFolder>() {
            let project = app.world().get_resource::<ProjectSettings>().cloned().unwrap_or_default();
            let args: Vec<String> = std::env::args().collect();
            app.insert_resource(SaveFolder::for_game(&project, &args));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| a.to_string()).collect()
    }

    fn temp_folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_engine_saves_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn flags_and_counts_are_off_and_zero_until_set() {
        let mut values = GameValues::default();
        assert!(!values.flag("tape"));
        assert_eq!(values.count("fuses"), 0);
        values.set_flag("tape", true);
        values.set_count("fuses", 2);
        values.set_flag("", true);
        values.set_count("", 5);
        assert!(values.flag("tape") && !values.flag("Tape"), "names as they are");
        assert_eq!(values.count("fuses"), 2);
        assert_eq!(values.flags().collect::<Vec<_>>(), ["tape"], "an empty name is none");
        values.set_flag("tape", false);
        values.set_count("fuses", 0);
        assert_eq!(values, GameValues::default(), "off and 0 are as if never set");
    }

    /// Numbers and texts are saved with the flags and counts and read back as they were;
    /// a save written before them still reads, with none.
    #[test]
    fn numbers_and_texts_are_saved_and_read_back() {
        let folder = temp_folder("numbers");
        let file = folder.join("Slot 1.sav");
        let mut values = GameValues::default();
        values.set_flag("tape", true);
        values.set_number("Save: Place x", -1.25);
        values.set_number("nothing", 0.0);
        values.set_text("Save: Level", "levels/Apartment.level.ron");
        values.set_text("Inventory: Carried", "Video Tape\nBedroom Key");
        write_save(&file, &values).unwrap();
        let read = read_save(&file).unwrap();
        assert_eq!(read, values);
        assert_eq!((read.number("Save: Place x"), read.number("nothing")), (-1.25, 0.0));
        assert_eq!(read.text("Inventory: Carried"), "Video Tape\nBedroom Key");
        let older = GameValues { numbers: Default::default(), texts: Default::default(), ..values.clone() };
        write_save(&file, &older).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("numbers") && !text.contains("texts"), "none written when there are none: {text}");
        assert_eq!(read_save(&file).unwrap(), older);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn slot_names_are_one_file_in_the_folder() {
        for good in ["Slot 1", "auto-save", "Kapitel_2", &"x".repeat(SLOT_NAME_MAX)] {
            assert!(is_slot_name(good), "{good}");
        }
        let long = "x".repeat(SLOT_NAME_MAX + 1);
        for bad in ["", " Slot", "Slot ", "..", "../x", "a/b", "a\\b", "C:x", "x.sav", "CON", "nul", "Com1", "COM¹", "LPT²", "Ä", "a\0b", "tab\t", &long] {
            assert!(!is_slot_name(bad), "{bad:?}");
        }
        let folder = SaveFolder(Some(PathBuf::from("saves")));
        assert_eq!(folder.file_of("Slot 1"), Some(PathBuf::from("saves").join("Slot 1.sav")));
        assert_eq!(folder.file_of("../up"), None);
        assert_eq!(SaveFolder(None).file_of("Slot 1"), None, "no folder: nothing");
    }

    #[test]
    fn the_folder_is_the_players_the_editors_or_the_one_given() {
        let project = ProjectSettings::default();
        let game = SaveFolder::for_game(&project, &args(&["game"]));
        let editor = SaveFolder::for_editor(&project, &args(&["editor"]));
        let (Some(game), Some(editor)) = (game.0, editor.0) else { panic!("this machine has a folder for its user") };
        assert!(game.ends_with(PLAYER_SAVES) && editor.ends_with(EDITOR_SAVES));
        assert_eq!(game.parent(), editor.parent(), "side by side in the player's folder");
        assert_eq!(game.parent(), settings::player_folder(&project).as_deref());
        let given = args(&["game", "--unattended", SAVE_FOLDER_FLAG, "D:/my saves"]);
        assert_eq!(SaveFolder::for_game(&project, &given).0, Some(PathBuf::from("D:/my saves")), "given wins");
        assert_eq!(SaveFolder::for_editor(&project, &given).0, Some(PathBuf::from("D:/my saves")));
        for nobody in [&["game", "--unattended"][..], &["editor", "--ui-screenshot", "x.png"], &["game", "--screenshot", "x.png"]] {
            assert_eq!(SaveFolder::for_game(&project, &args(nobody)).0, None, "{nobody:?}: nobody's saves touched");
            assert_eq!(SaveFolder::for_editor(&project, &args(nobody)).0, None);
        }
    }

    #[test]
    fn a_save_is_written_whole_and_read_back() {
        let folder = temp_folder("write");
        let file = folder.join("Slot 1.sav");
        let mut values = GameValues::default();
        values.set_flag("tape taken", true);
        values.set_count("cold \"spots\"", 3);
        write_save(&file, &values).unwrap();
        assert_eq!(read_save(&file).unwrap(), values);
        values.set_count("cold \"spots\"", -1);
        write_save(&file, &values).unwrap();
        assert_eq!(read_save(&file).unwrap(), values, "written over");
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["Slot 1.sav"], "nothing left beside it");

        std::fs::write(&file, "(flags: [\"half").unwrap();
        assert!(read_save(&file).is_err(), "a broken file");
        assert!(read_save(&folder.join("none.sav")).is_err());
        // A file with more in it (written by a later version) still gives its values.
        std::fs::write(&file, "(flags: [\"a\"], counts: {\"b\": 2}, place: (1, 2, 3))").unwrap();
        let read = read_save(&file).unwrap();
        assert!(read.flag("a") && read.count("b") == 2);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
