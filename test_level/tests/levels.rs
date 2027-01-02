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

/// The Apartment's level, opened in the editor with its classes, checked as Check Level
/// does: what it found.
fn check(level: nos_engine::level::Level) -> Vec<nos_engine::level::checks::LevelProblem> {
    let mut app = test_app_with(60.0, (GamePlugin, LevelPlugin));
    app.init_asset::<bevy::gltf::Gltf>().init_resource::<nos_engine::bake::BakeCountdown>();
    stop(&mut app);
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    nos_engine::level::checks::check_open_level(app.world_mut());
    app.world_mut().resource_mut::<nos_engine::level::checks::LevelProblems>().checked.drain(..).collect()
}

fn apartment_text() -> String {
    std::fs::read_to_string(apartment_tests::level_path("Apartment")).unwrap()
}

/// The committed Apartment comes up with no errors from Check Level (Unreal's Map
/// Check), nor warnings or notes. (Its two zones in one place, "Zone: slam storage
/// door" and "Zone: wake stalker", do different things: not placed twice.)
#[test]
fn the_apartment_checks_with_no_errors() {
    use nos_engine::level::checks::Severity;
    let level = nos_engine::level::Level::from_ron(&apartment_text()).unwrap();
    let found = check(level);
    let errors: Vec<String> = found.iter().filter(|p| p.severity == Severity::Error).map(|p| p.line()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let others: Vec<String> = found.iter().map(|p| format!("{:?}: {}", p.severity, p.line())).collect();
    assert!(others.is_empty(), "the Apartment's warnings and notes: {others:#?}");
}

/// A copy of the Apartment with a model's file gone, a class's object field and the
/// intro's When Finished naming objects it doesn't have: each found, as an error on
/// its object.
#[test]
fn a_broken_apartment_says_what_is_broken() {
    use nos_engine::level::checks::Severity;
    let text = apartment_text()
        .replacen("\"Meshes/Living Room/Living Room Furniture/sofa.glb\"", "\"Meshes/Living Room/gone.glb\"", 1)
        .replacen("\"sequence_player\": \"Intro Sequence\"", "\"sequence_player\": \"Gone Player\"", 1)
        .replacen("object: \"Intro\",", "object: \"Nobody\",", 1);
    let found = check(nos_engine::level::Level::from_ron(&text).unwrap());
    let errors: Vec<String> = found.iter().filter(|p| p.severity == Severity::Error).map(|p| p.line()).collect();
    let sofa = found.iter().find(|p| p.text.contains("gone.glb")).and_then(|p| p.object.clone());
    assert_eq!(
        errors,
        [
            format!("\"{}\" uses Meshes/Living Room/gone.glb, which isn't in the game's assets", sofa.clone().unwrap_or_default()),
            "\"Intro\" its Sequence Player names \"Gone Player\", which isn't in the level".to_owned(),
            "\"Intro Sequence\" calls \"finished\" When Finished, but names \"Nobody\", which isn't in the level".to_owned(),
        ]
    );
    assert_eq!(sofa.as_deref(), Some("Sofa"));
}

/// The Apartment's surface types (Wood, Tile, Carpet, Concrete, in `surface_types.ron`
/// beside its `project.ron`) and a physics material of each for its floors: each written as
/// the editor writes it, and naming one of them.
#[test]
fn the_apartments_physics_materials_are_of_its_surface_types() {
    use nos_engine::physics::material::{PhysicsMaterial, SurfaceTypes, SURFACE_TYPES_FILE};
    let file = asset_root().parent().unwrap().join(SURFACE_TYPES_FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    let listed = SurfaceTypes::from_text(&text).unwrap();
    assert_eq!(listed.to_text().unwrap(), text, "as Project Settings > Physics writes it");
    assert_eq!(listed.names, ["Wood", "Tile", "Carpet", "Concrete"]);
    for surface in &listed.names {
        let path = asset_root().join(format!("Physics/{surface}.physmat.ron"));
        let text = std::fs::read_to_string(&path).unwrap();
        let material = PhysicsMaterial::from_text(&text).unwrap();
        assert_eq!(material.to_text().unwrap(), text, "{surface}: as the Physics Material tab writes it");
        assert_eq!(material.surface_type(), surface);
        assert!(listed.has(material.surface_type()));
    }
}

/// The Apartment's shared looks are material files: each reads as the Material tab writes
/// it, names a texture that's there, and is shown by more than one of its objects, which
/// keep the same texture of their own (so they look the same where it's left out). Its
/// Neon names the parameters its instance (the kitchen tube's) changes and its GlowSwitch
/// sets. Its Neon Buzz and Storage Vignette (a screen effect) are built from blocks, with
/// nothing wrong in them, sharing the block group Flicker; its Tape Band is a widget's. The
/// living room TV's screen shows TV Static, an animated texture (Frames); the kitchen
/// sink and tap shine with Steel Shine, a fake reflection of an environment picture
/// (Reflection UV) left out at Low Material Quality (By Quality).
#[test]
fn the_apartments_materials_are_files_its_objects_share() {
    use nos_engine::{
        level::ObjectKind,
        material::{Found, MaterialAsset, MaterialKind, MaterialSetting, SHAPE_SLOT},
    };
    let level = nos_engine::level::Level::from_ron(&apartment_text()).unwrap();
    let folder = asset_root().join("Materials");
    let mut files: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert!(files.len() >= 6, "{files:?}");
    for name in files {
        let text = std::fs::read_to_string(folder.join(&name)).unwrap();
        let material = MaterialAsset::from_text(&text).unwrap();
        assert_eq!(material.to_text(), text, "{name}: as the Material tab writes it");
        let path = format!("Materials/{name}");
        let users: Vec<_> = level.objects.iter().filter(|object| object.materials.get(SHAPE_SLOT) == Some(&path)).collect();
        // Built from blocks: the bedroom's neon strip, its glow buzzing along it, and the
        // storage room's screen effect, both flickering as their shared block group says.
        if material.graph.is_some() {
            let find = |at: &str| MaterialAsset::load(&asset_root().join(at)).map_or(Found::Missing, Found::Read);
            let drawn = material.resolve(&path, find).unwrap().material;
            let compiled = drawn.compiled_graph().unwrap();
            assert!(compiled.is_usable(), "{name}: {:?} {:?}", compiled.mistakes, compiled.trouble);
            assert!(compiled.textures.iter().flatten().all(|texture| asset_root().join(texture).is_file()), "{name}: its textures there");
            let moves = name != "Steel Shine.material.ron";
            assert_eq!(compiled.code.contains("time"), moves, "{name}: moving");
            let in_slot = |slot: &str| level.objects.iter().filter(|object| object.materials.get(slot) == Some(&path)).map(|object| object.name.clone()).collect::<Vec<_>>();
            let named: Vec<String> = material.named_parameters().into_iter().map(|parameter| parameter.name).collect();
            let groups: Vec<&str> = material.graph.as_ref().unwrap().groups().collect();
            match material.kind {
                MaterialKind::BlockGroup => {
                    assert_eq!(name, "Flicker.blocks.ron");
                    assert!(named.is_empty() && users.is_empty(), "{name}: only its inputs, and only in materials");
                }
                MaterialKind::Widget => {
                    assert_eq!(name, "Tape Band.material.ron");
                    assert_eq!(named, ["Colour", "Strength"], "{name}");
                    let band = level.objects.iter().find(|object| object.name == "Storage Camera").and_then(|object| object.actor.as_ref());
                    assert!(band.is_some_and(|overlay| overlay.fields.contains_key("band")), "{name}: the storage camera's tracking band");
                }
                MaterialKind::ScreenEffect => {
                    assert_eq!(name, "Storage Vignette.material.ron");
                    assert_eq!(named, ["Desaturate", "Strength", "Edge Colour"], "{name}: its settings");
                    assert_eq!(groups, ["Materials/Flicker.blocks.ron"], "{name}");
                    assert!(users.is_empty(), "{name}: on the storage room's Post Process Volume, not a mesh");
                    assert!(compiled.code.contains("nos_noise"), "{name}: flickering, from its group");
                }
                MaterialKind::Surface if name == "TV Static.material.ron" => {
                    assert_eq!(named, ["Tint", "Brightness"], "{name}");
                    assert_eq!(in_slot("Screen"), ["TV Stand"], "{name}: the living room TV's screen");
                    assert!(compiled.code.contains("_frame") && compiled.values.contains(&[4.0, 2.0, 10.0, 0.0]), "{name}: 4 by 2 frames, 10 a second");
                }
                MaterialKind::Surface if name == "Steel Shine.material.ron" => {
                    assert_eq!(named, ["Shine"], "{name}");
                    assert_eq!(in_slot("Metal"), ["Counter"], "{name}: the kitchen sink, tap and handles");
                    assert!(compiled.code.contains("view.view_from_world"), "{name}: a reflection");
                    assert_eq!((compiled.cost.by_quality, compiled.cost.texture_reads), (1, 2), "{name}: left out at Low");
                    assert!(compiled.textures.contains(&Some("Textures/Shared/shine_room.png".into())), "{name}: the environment picture");
                }
                kind => {
                    assert_eq!((name.as_str(), kind), ("Neon Buzz.material.ron", MaterialKind::Surface));
                    assert_eq!(named, ["Colour", "Brightness"], "{name}: what game code may change");
                    assert_eq!(groups, ["Materials/Flicker.blocks.ron"], "{name}");
                    assert_eq!(users.iter().map(|user| user.name.as_str()).collect::<Vec<_>>(), ["Neon Strip Bedroom"], "{name}");
                    assert!(compiled.code.contains("nos_noise"), "{name}: flickering, from its group");
                }
            }
            continue;
        }
        if name.starts_with("Neon") {
            let drawn = material.resolve(&path, |parent| MaterialAsset::load(&asset_root().join(parent)).map_or(Found::Missing, Found::Read)).unwrap();
            assert!(drawn.trouble.is_none(), "{name}: its parent there");
            assert!(drawn.material.glow && drawn.material.setting_named("Glow") == Some(MaterialSetting::Glow) && drawn.material.setting_named("Colour") == Some(MaterialSetting::Colour));
            if material.is_instance() {
                assert_eq!(users.iter().map(|user| user.name.as_str()).collect::<Vec<_>>(), ["Ceiling Tube"], "{name}");
                assert_eq!(users[0].actor.as_ref().map(|actor| actor.class.as_str()), Some("GlowSwitch"));
            }
            continue;
        }
        let texture = material.texture.clone().unwrap();
        assert!(asset_root().join(&texture).is_file(), "{name}: {texture}");
        assert!(users.len() > 1, "{name}: shown by {}", users.len());
        for user in users {
            let ObjectKind::Primitive { texture: own, color, .. } = &user.kind else { panic!("{}: a shape", user.name) };
            assert_eq!((own.as_ref(), *color), (Some(&texture), material.colour), "{}: as its own", user.name);
        }
    }
}
