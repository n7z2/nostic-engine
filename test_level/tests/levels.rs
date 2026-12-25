//! The Apartment's level files as the editor opens and saves them.

use std::path::{Path, PathBuf};

use apartment_tests::{asset_root, test_app_with, GamePlugin};
use bevy::prelude::*;
use nos_engine::{
    level::{level_objects, LevelCommand, LevelObjectData, LevelPlugin},
    testing::stop,
};

/// Opens `file` in the editor (with the Apartment's classes), saves it as Save does
/// to `save_to`, and gives its objects as they were opened.
fn open_and_save(file: &Path, save_to: &Path) -> Vec<LevelObjectData> {
    let mut app = test_app_with(60.0, (GamePlugin, LevelPlugin));
    app.init_asset::<bevy::gltf::Gltf>().init_resource::<nos_engine::bake::BakeCountdown>();
    stop(&mut app);
    app.world_mut().send_event(LevelCommand::Load(file.to_path_buf()));
    app.update();
    let objects = level_objects(app.world_mut());
    app.world_mut().send_event(LevelCommand::Save(save_to.to_path_buf()));
    app.update();
    objects
}

/// Every level of the game's, opened and saved in the editor, then opened again: the
/// same objects (so the same fingerprint for the navigation mesh kept beside it), and
/// saved again, the same file. (A rotation written by hand to a few digits read back
/// a little different each time.)
#[test]
fn every_level_reads_back_as_the_same_objects() {
    let dir = std::env::temp_dir().join(format!("apartment_levels_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut levels: Vec<PathBuf> = std::fs::read_dir(asset_root().join("levels"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().ends_with(".level.ron"))
        .collect();
    levels.sort();
    assert!(levels.len() > 1, "{levels:?}");
    let mut differ = Vec::new();
    for level in &levels {
        let name = level.file_name().unwrap().to_string_lossy().into_owned();
        let (saved, again) = (dir.join("saved").join(&name), dir.join("again").join(&name));
        let first = open_and_save(level, &saved);
        let second = open_and_save(&saved, &again);
        let texts = (std::fs::read_to_string(&saved).unwrap_or_default(), std::fs::read_to_string(&again).unwrap_or_default());
        assert!(!first.is_empty() && !texts.0.is_empty(), "{name}: opened and saved");
        if first != second || texts.0 != texts.1 {
            let at = first.iter().zip(&second).position(|(a, b)| a != b);
            differ.push(format!("{name}: {} and {} objects, the first that differs {at:?}", first.len(), second.len()));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(differ.is_empty(), "{differ:#?}");
}
