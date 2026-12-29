//! The player's settings that aren't the screen's: their sound volumes and the
//! game's own values kept for them (a mouse speed, an inverted look), in their
//! file `game_settings.ron` beside `user_settings.ron`. Unreal: what a game keeps
//! in a `UGameUserSettings` subclass's config properties (`SaveConfig`), as Lyra
//! keeps its volumes and mouse settings; Unity: `PlayerPrefs`. Game code reaches
//! them through the `settings` group, as the screen's. The keys they chose in
//! place of the game's are kept here too ([`PlayerKeys`], set through the
//! `input` group, as Unreal's `UEnhancedInputUserSettings`).

use std::{collections::BTreeMap, path::Path};

use ron::extensions::Extensions;
use serde::{Deserialize, Serialize};

use crate::{input_actions::PlayerKeys, project::clamp_group_volume};

/// The player's file of these, in their own folder for the game, beside
/// [`USER_SETTINGS_FILE`](super::USER_SETTINGS_FILE).
pub const GAME_SETTINGS_FILE: &str = "game_settings.ron";

/// The player's sound volumes, 0 to 1: everything, and each sound group by its
/// name, on top of the group's own volume, the editor's Tools > Sound Volumes
/// and game code's `sound.set_group_volume`. A group not listed is at 1.
/// Unreal: a game's volume settings pushed to its Sound Classes (Lyra's
/// `SetOverallVolume`, `SetMusicVolume`); Unity: an Audio Mixer's exposed volumes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerVolumes {
    pub master: f32,
    pub groups: BTreeMap<String, f32>,
}

impl Default for PlayerVolumes {
    fn default() -> Self {
        Self { master: 1.0, groups: BTreeMap::new() }
    }
}

impl PlayerVolumes {
    /// The group called `name`'s volume, 1 if none was chosen.
    pub fn group(&self, name: &str) -> f32 {
        self.groups.get(name.trim()).copied().unwrap_or(1.0)
    }

    /// Chooses the group `name`'s volume, kept between 0 and 1.
    pub fn set_group(&mut self, name: &str, volume: f32) {
        self.groups.insert(name.trim().to_owned(), clamp_group_volume(volume));
    }

    /// Every volume kept between 0 and 1.
    pub fn clamped(mut self) -> Self {
        self.master = clamp_group_volume(self.master);
        self.groups = self.groups.into_iter().map(|(name, v)| (name.trim().to_owned(), clamp_group_volume(v))).collect();
        self
    }
}

/// The game's own values kept for the player by name, as the game names them
/// ("mouse_speed"; capitals count, an empty name is none): numbers, flags and
/// texts. Unity: `PlayerPrefs`; Unreal: config properties of a game's
/// `UGameUserSettings` subclass.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerValues {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    numbers: BTreeMap<String, f32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    flags: BTreeMap<String, bool>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    texts: BTreeMap<String, String>,
}

impl PlayerValues {
    /// Keeps a number; what isn't one (NaN, infinite) and an empty name are left out.
    pub fn set_number(&mut self, name: &str, value: f32) {
        if !name.is_empty() && value.is_finite() {
            self.numbers.insert(name.to_owned(), value);
        }
    }

    /// The number kept as `name`, if there is one.
    pub fn number(&self, name: &str) -> Option<f32> {
        self.numbers.get(name).copied()
    }

    /// Keeps a flag, on or off; an empty name is left out.
    pub fn set_flag(&mut self, name: &str, on: bool) {
        if !name.is_empty() {
            self.flags.insert(name.to_owned(), on);
        }
    }

    /// The flag kept as `name`, if there is one.
    pub fn flag(&self, name: &str) -> Option<bool> {
        self.flags.get(name).copied()
    }

    /// Keeps a text ("" too: it's kept as empty); an empty name is left out.
    pub fn set_text(&mut self, name: &str, value: &str) {
        if !name.is_empty() {
            self.texts.insert(name.to_owned(), value.to_owned());
        }
    }

    /// The text kept as `name`, if there is one.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }

    /// Whether nothing is kept.
    pub fn is_empty(&self) -> bool {
        self.numbers.is_empty() && self.flags.is_empty() && self.texts.is_empty()
    }

    /// What can't be kept left out (a file written by hand).
    fn cleaned(mut self) -> Self {
        self.numbers.retain(|name, v| !name.is_empty() && v.is_finite());
        self.flags.retain(|name, _| !name.is_empty());
        self.texts.retain(|name, _| !name.is_empty());
        self
    }
}

/// What `game_settings.ron` holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct GameSettingsFile {
    pub volumes: PlayerVolumes,
    pub values: PlayerValues,
    /// The keys the player chose in place of the game's.
    #[serde(skip_serializing_if = "PlayerKeys::is_empty")]
    pub keys: PlayerKeys,
}

impl GameSettingsFile {
    /// The file at `path`: none there is the defaults; one that can't be read is
    /// an error, said by the caller.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
        let file: Self = options.from_str(&text).map_err(|e| e.to_string())?;
        Ok(Self { volumes: file.volumes.clamped(), values: file.values.cleaned(), keys: file.keys })
    }

    /// Writes it at `path`, making its folder; whole or not at all.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let pretty = ron::ser::PrettyConfig::new().extensions(Extensions::IMPLICIT_SOME);
        let text = ron::ser::to_string_pretty(self, pretty).map_err(|e| e.to_string())?;
        super::write_safely(path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes_are_kept_in_range_and_unlisted_groups_are_at_full() {
        let mut volumes = PlayerVolumes::default();
        assert_eq!((volumes.master, volumes.group("Music")), (1.0, 1.0));
        volumes.set_group(" Music ", 0.25);
        volumes.set_group("Voice", 7.0);
        volumes.set_group("Effects", f32::NAN);
        assert_eq!((volumes.group("Music"), volumes.group("Voice"), volumes.group("Effects")), (0.25, 1.0, 1.0));
        let read = PlayerVolumes { master: -2.0, groups: [(" Wind".to_owned(), 0.5)].into() }.clamped();
        assert_eq!((read.master, read.group("Wind")), (0.0, 0.5));
    }

    #[test]
    fn values_are_kept_by_name_as_they_are() {
        let mut values = PlayerValues::default();
        assert!(values.is_empty());
        values.set_number("mouse_speed", 1.5);
        values.set_number("broken", f32::INFINITY);
        values.set_number("", 3.0);
        values.set_flag("invert_mouse", true);
        values.set_flag("", true);
        values.set_text("name", "");
        assert_eq!(values.number("mouse_speed"), Some(1.5));
        assert_eq!((values.number("broken"), values.number(""), values.number("Mouse_speed")), (None, None, None));
        assert_eq!((values.flag("invert_mouse"), values.flag("")), (Some(true), None));
        assert_eq!(values.text("name"), Some(""), "an empty text is kept");
        assert_eq!(values.text("other"), None);
        values.set_flag("invert_mouse", false);
        assert_eq!(values.flag("invert_mouse"), Some(false), "off is kept too");
    }

    #[test]
    fn the_file_is_written_and_read_back_and_a_missing_one_is_the_defaults() {
        let dir = std::env::temp_dir().join(format!("nos_engine_game_settings_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("inside").join(GAME_SETTINGS_FILE);
        assert_eq!(GameSettingsFile::read(&path), Ok(GameSettingsFile::default()), "none there");

        let mut file = GameSettingsFile::default();
        file.volumes.master = 0.5;
        file.volumes.set_group("Music", 0.0);
        file.values.set_number("mouse_speed", 2.0);
        file.values.set_flag("invert_mouse", true);
        file.values.set_text("language", "Deutsch");
        file.keys.bind("Player", "Move", crate::input_actions::InputKey::from_name("Up").unwrap(), bevy::math::Vec3::Y);
        file.keys.unbind("Player", "Jump", bevy::math::Vec3::X);
        file.write(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("key: \"Up\"") && text.contains("key: \"\""), "by name, \"\" for none: {text}");
        assert_eq!(GameSettingsFile::read(&path), Ok(file));

        // Written by hand: out of range, a nameless value, a line left out.
        std::fs::write(&path, "(volumes: (master: 3.0, groups: {\"Voice\": -1.0}), values: (numbers: {\"\": 1.0, \"a\": 2.0}))").unwrap();
        let read = GameSettingsFile::read(&path).unwrap();
        assert_eq!((read.volumes.master, read.volumes.group("Voice")), (1.0, 0.0));
        assert_eq!((read.values.number(""), read.values.number("a")), (None, Some(2.0)));
        // Keys: one no key is called, one without an action, two for one row.
        std::fs::write(
            &path,
            "(keys: [(context: \"A\", action: \"B\", value: (1.0, 0.0, 0.0), key: \"Nope\"), \
             (context: \"A\", value: (1.0, 0.0, 0.0), key: \"Q\"), \
             (context: \"A\", action: \"B\", value: (1.0, 0.0, 0.0), key: \"Q\"), \
             (context: \"A\", action: \"B\", value: (1.0, 0.0, 0.0004), key: \"Tab\")])",
        )
        .unwrap();
        let read = GameSettingsFile::read(&path).unwrap();
        assert_eq!(read.keys.rows().len(), 1, "{:?}", read.keys);
        assert_eq!(read.keys.key("A", "B", bevy::math::Vec3::X), Some(crate::input_actions::InputKey::from_name("Tab")), "the later");
        std::fs::write(&path, "(volumes: oops").unwrap();
        assert!(GameSettingsFile::read(&path).is_err(), "broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
