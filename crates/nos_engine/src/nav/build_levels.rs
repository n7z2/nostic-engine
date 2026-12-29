//! A game's levels' navigation meshes built again where they aren't up to date, as
//! Unreal builds a map's paths (Build > Build Paths, part of Build All) before it's
//! packaged: by the engine's game program run for it alone, hidden
//! (`nos_game --project <game> --unattended --build-navigation <folder> <level>...`;
//! Unreal: a commandlet of `UnrealEditor-Cmd`, its navigation data builder). Export
//! Game runs it before it copies the game (`crate::export`).
//!
//! Each level is opened as the editor opens it (nothing of it plays), its files read,
//! and its mesh looked at as the editor builds it ([`super::editing`]): from what's
//! solid in its Navigation Bounds as the level is saved, for the project's walker.
//! The mesh kept beside the level ([`super::saved`]) is up to date when it was built
//! from the level's objects as they're saved, for that walker, and from the same
//! bounds and solid triangles (their fingerprint, which a model's collision changed
//! since changes): then nothing is built. Else it's built, and unless it's the mesh
//! kept, written into the folder given at the level's place (`levels/Hall.navmesh`),
//! never beside the level itself: the game's own files are only written by the
//! editor, as it saves a level. A level without Navigation Bounds has no mesh.
//!
//! A mesh that couldn't be built as the game will have it fails, and the program ends
//! with an error: a level some of whose files weren't read in time (its models would
//! be missing from it), or a game whose C++ didn't load (what becomes a pawn, and is
//! left out, wouldn't be known). Not in a game handed out (the `final` feature), as
//! Unreal's Shipping has no commandlets.

use std::path::{Path, PathBuf};

use bevy::prelude::*;

use super::{
    build::{bounds_of, build_mesh, Navigation},
    saved::{navigation_file, to_bytes, SavedMesh},
};
use crate::{
    actor::cpp_game::CppGameLibraries,
    level::{
        opening::{LevelLoading, MAX_LOADING_SECONDS},
        write_safely, CurrentLevel, Level, LevelCommand, ObjectKind,
    },
};

/// The game program's command-line flag that builds the levels' navigation meshes,
/// followed by the folder to write them into and the levels, as paths in `assets/`.
pub const BUILD_NAVIGATION_FLAG: &str = "--build-navigation";

/// Frames a level is given to be opened before it counts as not opened.
const OPENING_FRAMES: u32 = 5;

/// Frames waited after a level's files are read, for what's made of them to be in
/// place (a model's parts, where they are).
const SETTLING_FRAMES: u32 = 3;

/// The levels whose navigation meshes are built again where they aren't up to date
/// (inserted by the game program for [`BUILD_NAVIGATION_FLAG`]): each opened in turn
/// while editing; when all are looked at, the program ends (with an error if one
/// failed). Unreal: a navigation build commandlet's run.
#[derive(Resource, Debug)]
pub struct LevelsNavigationBuild {
    /// The game's `assets/` folder.
    pub assets: PathBuf,
    /// The levels, as paths in it (`levels/Hall.level.ron`).
    pub levels: Vec<String>,
    /// The folder each mesh built goes into, at its level's place.
    pub into: PathBuf,
    results: Vec<(String, LevelNavigation)>,
    step: Step,
}

/// What became of one level's navigation mesh.
#[derive(Clone, Debug, PartialEq)]
pub enum LevelNavigation {
    /// It has no Navigation Bounds, so no mesh.
    NoBounds,
    /// The mesh kept beside it is up to date: nothing was built.
    UpToDate,
    /// Built, and the same as the mesh kept beside it (kept without what it was
    /// built from: by an engine before this one): nothing written.
    SameAsKept,
    /// Built again and written into the folder: its file there, how many polygons.
    Built { file: PathBuf, polygons: usize },
    /// Why it couldn't be looked at or written.
    Failed(String),
}

impl LevelNavigation {
    /// In words, after the level's name.
    pub fn words(&self) -> String {
        match self {
            Self::NoBounds => "no Navigation Bounds, no navigation mesh".into(),
            Self::UpToDate => "its navigation mesh is up to date".into(),
            Self::SameAsKept => "its navigation mesh built again is the one it has".into(),
            Self::Built { polygons, .. } => format!("its navigation mesh built again: {polygons} polygons"),
            Self::Failed(why) => format!("its navigation mesh wasn't built: {why}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// The next level is to be opened.
    Next,
    /// Asked to open, while the level open had this generation, so many frames ago.
    Opening { before: u32, frames: u32 },
    /// Opened; so many frames since its files were read.
    Settling { frames: u32 },
    Finished,
}

impl LevelsNavigationBuild {
    /// The `levels` of the game whose `assets/` folder is `assets`, their meshes
    /// written into `into`.
    pub fn new(assets: PathBuf, levels: Vec<String>, into: PathBuf) -> Self {
        Self { assets, levels, into, results: Vec::new(), step: Step::Next }
    }

    /// The program's arguments for it: [`BUILD_NAVIGATION_FLAG`], the folder, the levels.
    pub fn args(into: &Path, levels: &[String]) -> Vec<String> {
        let mut args = vec![BUILD_NAVIGATION_FLAG.to_string(), into.display().to_string()];
        args.extend(levels.iter().cloned());
        args
    }

    /// The build [`args`](Self::args) ask for, in the game whose `assets/` folder is
    /// `assets`: none without the flag; why not if it has no folder or no level after it.
    pub fn in_args(args: &[String], assets: PathBuf) -> Option<Result<Self, String>> {
        let at = args.iter().position(|arg| arg == BUILD_NAVIGATION_FLAG)?;
        let after: Vec<&String> = args[at + 1..].iter().take_while(|arg| !arg.starts_with("--")).collect();
        Some(match after.split_first() {
            Some((into, levels)) if !levels.is_empty() => {
                Ok(Self::new(assets, levels.iter().map(|level| level.to_string()).collect(), PathBuf::from(into)))
            }
            _ => Err(format!("{BUILD_NAVIGATION_FLAG} needs the folder to write into, then the levels (paths in assets/)")),
        })
    }

    /// What became of each level looked at so far, in order.
    pub fn results(&self) -> &[(String, LevelNavigation)] {
        &self.results
    }

    /// Every level has been looked at.
    pub fn is_finished(&self) -> bool {
        self.step == Step::Finished
    }
}

/// Which of `levels` (paths in `assets`) have Navigation Bounds, so a mesh to build;
/// why if one can't be read (the game couldn't open it either).
pub fn levels_with_bounds(assets: &Path, levels: &[String]) -> Result<Vec<String>, String> {
    let mut with = Vec::new();
    for level in levels {
        let read = Level::load(&assets.join(level)).map_err(|why| format!("{level} couldn't be read: {why}"))?;
        if read.objects.iter().any(|object| matches!(object.kind, ObjectKind::NavigationBounds(_))) {
            with.push(level.clone());
        }
    }
    Ok(with)
}

/// Each frame while there's a [`LevelsNavigationBuild`]: opens its next level, waits
/// for its files, looks at its mesh and builds it if it isn't up to date; once all
/// are done, ends the program.
pub(crate) fn build_levels_navigation(world: &mut World) {
    let Some(build) = world.get_resource::<LevelsNavigationBuild>() else { return };
    let (step, level, assets, into) = (build.step, build.levels.get(build.results.len()).cloned(), build.assets.clone(), build.into.clone());
    let failed = build.results.iter().any(|(_, result)| matches!(result, LevelNavigation::Failed(_)));
    let generation = world.get_resource::<CurrentLevel>().map_or(0, |level| level.generation);
    let step = match (step, level) {
        (Step::Finished, _) => return,
        (_, None) => {
            world.send_event(if failed { AppExit::from_code(1) } else { AppExit::Success });
            Step::Finished
        }
        (Step::Next, Some(level)) => {
            let unloaded = world.get_resource::<CppGameLibraries>().and_then(|libraries| libraries.0.iter().find_map(|library| library.as_ref().err()));
            if let Some(why) = unloaded {
                let why = format!("what becomes a pawn isn't known without the game's C++ ({why})");
                return finish_level(world, &level, LevelNavigation::Failed(why));
            }
            world.send_event(LevelCommand::Load(assets.join(level)));
            Step::Opening { before: generation, frames: 0 }
        }
        (Step::Opening { before, .. }, Some(_)) if generation != before => Step::Settling { frames: 0 },
        (Step::Opening { frames, .. }, Some(level)) if frames >= OPENING_FRAMES => {
            let said = world.get_resource::<CurrentLevel>().and_then(|level| level.message.clone()).unwrap_or_default();
            return finish_level(world, &level, LevelNavigation::Failed(format!("the level couldn't be opened ({said})")));
        }
        (Step::Opening { before, frames }, Some(_)) => Step::Opening { before, frames: frames + 1 },
        (Step::Settling { .. }, Some(_)) if world.get_resource::<LevelLoading>().is_some_and(LevelLoading::is_loading) => Step::Settling { frames: 0 },
        (Step::Settling { frames }, Some(level)) if frames >= SETTLING_FRAMES => {
            let not_read = world.get_resource::<LevelLoading>().map_or(0, LevelLoading::files_not_read);
            let result = match not_read {
                0 => look_at_level(world, &level, &into),
                n => LevelNavigation::Failed(format!("{n} of its files weren't read in {MAX_LOADING_SECONDS} s")),
            };
            return finish_level(world, &level, result);
        }
        (Step::Settling { frames }, Some(_)) => Step::Settling { frames: frames + 1 },
    };
    world.resource_mut::<LevelsNavigationBuild>().step = step;
}

/// Notes what became of `level` (and says it, for whoever ran the program); the next
/// one is opened.
fn finish_level(world: &mut World, level: &str, result: LevelNavigation) {
    println!("{level}: {}", result.words());
    let mut build = world.resource_mut::<LevelsNavigationBuild>();
    build.results.push((level.to_string(), result));
    build.step = Step::Next;
}

/// The open level's mesh: up to date, or built and written into `into` at `level`'s
/// place.
fn look_at_level(world: &mut World, level: &str, into: &Path) -> LevelNavigation {
    if bounds_of(world).is_empty() {
        return LevelNavigation::NoBounds;
    }
    let navigation = world.resource::<Navigation>();
    // Its objects as the level opened, as the editor keeps a mesh of them.
    let Some(objects) = navigation.level_file.as_ref().map(|(_, objects)| *objects) else {
        return LevelNavigation::Failed("the level has no file".into());
    };
    let kept = navigation.saved.as_ref().map(|(_, kept)| kept.clone());
    let input = world.run_system_cached(super::editing::gather_meshes).unwrap_or_default();
    let inputs = input.fingerprint();
    let of_this = |kept: &SavedMesh| kept.objects == objects && kept.walker.same_walker(&input.walker);
    if kept.as_ref().is_some_and(|kept| of_this(kept) && kept.inputs == Some(inputs)) {
        return LevelNavigation::UpToDate;
    }
    let mesh = build_mesh(&input);
    if kept.as_ref().is_some_and(|kept| of_this(kept) && *kept.mesh == mesh) {
        return LevelNavigation::SameAsKept;
    }
    let polygons = mesh.polygon_count();
    let built = SavedMesh { objects, walker: input.walker.clone(), inputs: Some(inputs), mesh: std::sync::Arc::new(mesh) };
    let file = into.join(navigation_file(Path::new(level)));
    match write_safely(&file, to_bytes(&built)) {
        Ok(()) => LevelNavigation::Built { file, polygons },
        Err(why) => LevelNavigation::Failed(format!("it couldn't be written ({why})")),
    }
}
