//! Hot Reload: a game's C++ library loaded again while the editor runs, when its
//! file changes (built again from Visual Studio, CMake or the editor) or when
//! asked ([`CppHotReload::reload_now`]: the editor's Build > C++ > Hot
//! Reload; its Build C++, Ctrl+Alt+F11, builds and then reloads). Unreal: Live Coding, and the hot reload of a game module
//! whose DLL was built again outside the editor (`IHotReloadModule`).
//!
//! - The file is used once it's whole: nothing wrote it for
//!   [`CPP_GAME_SETTLE`](super::cpp::CPP_GAME_SETTLE) and nothing has it open to
//!   write, so a library a linker is still writing isn't loaded.
//! - A new copy is loaded and checked as at start (`cpp_game`). If it can't be
//!   (a failed build, another API version, a class that throws while the
//!   classes are made), the old one stays as it was, and the reason is told.
//! - Else the old library's classes leave the registry and the new one's come
//!   in. Each placed object keeps its fields by name; one the class no longer
//!   has, or of another kind, is dropped ([`ActorClass::fit`]); a new one has
//!   its default. An object whose class is gone keeps its data (Play then says
//!   there's no such class, as for a Rust class taken out).
//! - Its kinds of data ([`GameData`](super::GameData)) come and go the same way.
//!   Their files aren't touched: a field or kind that's gone stays in them.
//! - While editing there are no C++ objects: a placed object is its data, and
//!   its class's object is made from it when play starts. So nothing is left
//!   of the old library once the registry lets it go, and it's unloaded then.
//! - **While playing, it waits until play stops.** The objects of play keep
//!   their state in memory laid out by the old classes, with their timers,
//!   widgets, routines and the functions they hold, which a changed class
//!   can't take over. Unreal's Live Coding patches the functions in place
//!   while playing, which keeps that memory but can't change a class's
//!   fields. To reload at once instead, stop play first (the editor's Stop):
//!   [`reload_cpp_game`] is where that choice is made.
//! - A game's exe doesn't watch its library ([`CppHotReload::watch`] is off
//!   unless the editor turns it on), and plays from start to end, so it never
//!   reloads.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use bevy::prelude::*;

use super::{
    cpp::{add_library, Added, CppGameError, CppGameLibraries},
    cpp_game::{self, Stamp},
    ActorClass, ActorData, ActorRegistry, DataKind, DataRegistry, FieldList,
};
use crate::EngineMode;

/// How often the libraries' files are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// Hot Reload of the C++ game libraries the app loaded
/// ([`load_cpp_game`](super::cpp::CppAppExt::load_cpp_game)). Unreal:
/// `ILiveCodingModule`, `IHotReloadModule`.
#[derive(Resource, Default)]
pub struct CppHotReload {
    /// Reload a library when its file changes. Off in a game's exe; the editor
    /// turns it on. Unreal: the editor reloading a module built outside it.
    pub watch: bool,
    by_hand: bool,
    games: Vec<Watched>,
    next_look: Option<Instant>,
    /// Play was running at the last look: a reload waiting for it is due as
    /// soon as it stops.
    was_playing: bool,
}

/// A library loaded with `load_cpp_game`, and where its reloading is.
struct Watched {
    file: PathBuf,
    /// Its classes and kinds of data in the registries.
    added: Added,
    /// The file as it was when last loaded or tried: changed if it differs.
    tried: Option<Stamp>,
    /// Asked by hand.
    by_hand: bool,
    /// Whole and due, waiting for play to stop.
    waiting: bool,
    /// Asked by hand while the file was still being written: said once.
    told_unsettled: bool,
}

impl CppHotReload {
    /// Loads every C++ game library again, once its file is whole, even if it
    /// hasn't changed; while playing, when play stops. Each outcome is a
    /// [`CppHotReloadReport`]. Unreal: `ILiveCodingModule::Compile`
    /// (Ctrl+Alt+F11).
    pub fn reload_now(&mut self) {
        self.by_hand = true;
    }

    fn game(&mut self, file: &Path) -> &mut Watched {
        if let Some(i) = self.games.iter().position(|game| game.file == file) {
            return &mut self.games[i];
        }
        self.games.push(Watched {
            file: file.to_path_buf(),
            added: Added::default(),
            tried: None,
            by_hand: false,
            waiting: false,
            told_unsettled: false,
        });
        self.games.last_mut().expect("just added")
    }
}

/// What a Hot Reload of one library did: sent for each library reloaded or
/// tried, by hand or because its file changed. Unreal: `IHotReloadInterface::
/// OnHotReload`, and Live Coding's notification.
#[derive(Event, Clone, Debug)]
pub struct CppHotReloadReport {
    /// The library's file.
    pub file: PathBuf,
    /// Asked with [`CppHotReload::reload_now`], not seen to change.
    pub by_hand: bool,
    pub outcome: CppReloadOutcome,
}

/// How a Hot Reload went.
#[derive(Clone, Debug)]
pub enum CppReloadOutcome {
    /// Play is running: it reloads when play stops.
    WaitsForPlayToStop,
    /// Asked by hand while the file is still being written (by a linker):
    /// it reloads once the file is whole. Said once.
    WaitsForFile,
    Reloaded {
        /// Its classes now, as the editor shows them.
        classes: Vec<String>,
        /// Its kinds of data now.
        data_kinds: Vec<String>,
        /// Something to know though it works: a debug build in a release engine.
        note: Option<String>,
        /// Fields its classes and kinds of data no longer have, as
        /// `Class.field`: dropped from the objects placed with them; a data
        /// asset's file keeps them.
        fields_gone: Vec<String>,
        /// Classes it no longer has. Their objects keep their data.
        classes_gone: Vec<String>,
        /// Kinds of data it no longer has. Their files stay as they are.
        data_kinds_gone: Vec<String>,
        /// Classes and kinds of data it has whose constructor threw an exception: left out, as
        /// if gone, until it's built again. Their objects keep their data.
        left_out: Vec<String>,
    },
    /// It couldn't be loaded: the library loaded before is still the one used.
    Failed(CppGameError),
}

/// Adds the library `file` to those Hot Reload looks after, as
/// `load_cpp_game` loaded it, with what it registered.
pub(crate) fn add(app: &mut App, file: &Path, added: Added) {
    if !app.world().contains_resource::<CppHotReload>() {
        app.init_resource::<CppHotReload>().add_event::<CppHotReloadReport>().add_systems(Update, look_at_files);
    }
    let tried = cpp_game::stamp_of(file).ok();
    let mut hot = app.world_mut().resource_mut::<CppHotReload>();
    let game = hot.game(file);
    game.added = added;
    // As it was when loaded (or tried and failed): only a change, or asking,
    // loads it again.
    game.tried = tried;
}

/// Loads the C++ game library `file` (one the app loaded with
/// [`load_cpp_game`](super::cpp::CppAppExt::load_cpp_game), which adds the
/// systems its classes run in) again, now, as [`CppHotReload`] does when it
/// changes: a new copy, checked; its classes in the registry instead of
/// those it had, the objects placed with them keeping their fields
/// ([`ActorClass::fit`]); the old library unloaded once nothing of it is left.
/// If it can't be loaded, the one loaded before stays. While playing it only
/// waits (said in the outcome), and [`CppHotReload`] reloads it when play stops.
/// Unreal: `IHotReloadInterface::DoHotReloadFromEditor`.
pub fn reload_cpp_game(world: &mut World, file: &Path) -> CppReloadOutcome {
    world.init_resource::<CppHotReload>();
    world.init_resource::<ActorRegistry>();
    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing);
    if playing {
        let mut hot = world.resource_mut::<CppHotReload>();
        if !std::mem::replace(&mut hot.game(file).waiting, true) {
            info!("Hot Reload: {} is reloaded when play stops", file.display());
        }
        return CppReloadOutcome::WaitsForPlayToStop;
    }
    let stamp = cpp_game::stamp_of(file).ok();
    let loaded = cpp_game::load(file, true);
    let mut hot = world.resource_mut::<CppHotReload>();
    let game = hot.game(file);
    (game.tried, game.waiting, game.by_hand, game.told_unsettled) = (stamp, false, false, false);
    let game = match loaded {
        Ok(game) => game,
        Err(error) => {
            warn!("Hot Reload: {error}. The game's C++ loaded before is kept");
            // How it is now: the library still in use, else this failure.
            let mut libraries = world.get_resource_or_init::<CppGameLibraries>();
            if !libraries.get(file).is_some_and(|now| now.is_ok()) {
                libraries.set(Err(error.clone()));
            }
            return CppReloadOutcome::Failed(error);
        }
    };
    world.get_resource_or_init::<CppGameLibraries>().set(Ok(game.told()));
    let old_names = std::mem::take(&mut world.resource_mut::<CppHotReload>().game(file).added);

    // The old classes out (kept until the end, to compare), the new ones in.
    let old: Vec<(String, ActorClass)> = {
        let mut registry = world.resource_mut::<ActorRegistry>();
        old_names.classes.iter().filter_map(|name| registry.0.remove(name).map(|class| (name.clone(), class))).collect()
    };
    let old_data: Vec<(String, DataKind)> = {
        let mut registry = world.get_resource_or_init::<DataRegistry>();
        old_names.data.iter().filter_map(|name| registry.0.remove(name).map(|kind| (name.clone(), kind))).collect()
    };
    let added = add_library(world, &game);
    world.resource_mut::<CppHotReload>().game(file).added = added.clone();
    let Added { classes: names, data: data_kinds, left_out } = added;

    let mut fields_gone = Vec::new();
    // Whether `name` is gone: no longer there, nor left out.
    let mut is_gone = |name: &str, before: &FieldList, now: Option<&FieldList>| -> bool {
        let Some(now) = now else { return !left_out.iter().any(|out| out == name) };
        let gone = before.defaults.iter().filter(|(field, _)| !now.has(field));
        fields_gone.extend(gone.map(|(field, _)| format!("{name}.{field}")));
        false
    };
    let registry = world.resource::<ActorRegistry>();
    let classes_gone = old
        .iter()
        .filter(|(name, before)| is_gone(name, before, registry.0.get(name).filter(|_| names.contains(name)).map(|now| &now.fields)))
        .map(|(name, _)| name.clone())
        .collect();
    let registry = world.resource::<DataRegistry>();
    let data_kinds_gone = old_data
        .iter()
        .filter(|(name, before)| {
            is_gone(name, &before.fields, registry.0.get(name).filter(|_| data_kinds.contains(name)).map(|now| &now.fields))
        })
        .map(|(name, _)| name.clone())
        .collect();

    // Each placed object of its classes keeps what still fits.
    world.resource_scope(|world, registry: Mut<ActorRegistry>| {
        let mut placed = world.query::<&mut ActorData>();
        for mut data in placed.iter_mut(world) {
            let Some(class) = registry.0.get(&data.class).filter(|_| names.contains(&data.class)) else { continue };
            let mut fitted = data.bypass_change_detection().clone();
            if !class.fit(&mut fitted).is_empty() {
                *data = fitted;
            }
        }
        // And the classes of components as their objects keep them (the level's).
        let mut objects = world.query::<&mut crate::level::components::ObjectComponents>();
        for mut components in objects.iter_mut(world) {
            let mut fitted = components.bypass_change_detection().clone();
            let mut any = false;
            for actor in fitted.0.iter_mut().filter_map(|c| c.actor.as_mut()) {
                if let Some(class) = registry.0.get(&actor.class).filter(|_| names.contains(&actor.class)) {
                    any |= !class.fit(actor).is_empty();
                }
            }
            if any {
                *components = fitted;
            }
        }
    });
    // The old classes go: with them, the last of the old library.
    drop((old, old_data));
    info!(
        "Hot Reload: loaded the game's C++ again from {} ({} classes{})",
        file.display(),
        names.len(),
        if fields_gone.is_empty() { String::new() } else { format!("; fields gone: {}", fields_gone.join(", ")) }
    );
    if let Some(note) = &game.note {
        warn!("{}: {note}", file.display());
    }
    CppReloadOutcome::Reloaded {
        classes: names,
        data_kinds,
        note: game.note.clone(),
        fields_gone,
        classes_gone,
        data_kinds_gone,
        left_out,
    }
}

/// Looks at the libraries' files (every [`LOOK_EVERY`]; at once when asked by
/// hand, or when play has stopped with a reload waiting) and reloads those
/// that changed and are whole, or were asked for. One asked for whose file
/// isn't whole yet is looked at again every [`LOOK_EVERY`], not every frame.
fn look_at_files(world: &mut World) {
    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing);
    let now = Instant::now();
    let mut hot = world.resource_mut::<CppHotReload>();
    let asked = std::mem::take(&mut hot.by_hand);
    if asked {
        hot.games.iter_mut().for_each(|game| game.by_hand = true);
    }
    let stopped = std::mem::replace(&mut hot.was_playing, playing) && !playing;
    let now_due = asked || (stopped && hot.games.iter().any(|game| game.waiting));
    if !now_due && hot.next_look.is_some_and(|next| now < next) {
        return;
    }
    hot.next_look = Some(now + LOOK_EVERY);
    let watch = hot.watch;
    let mut due = Vec::new();
    let mut reports = Vec::new();
    for game in &mut hot.games {
        let stamp = cpp_game::stamp_of(&game.file);
        let changed = watch && stamp.as_ref().ok() != game.tried.as_ref();
        if !(changed || game.by_hand || game.waiting) {
            continue;
        }
        let by_hand = std::mem::take(&mut game.by_hand);
        match stamp {
            // Asked for by hand and not there: said at once.
            Err(message) if by_hand => {
                let failure = cpp_game::missing_or_other(&game.file);
                let error = CppGameError { file: game.file.clone(), failure, message };
                reports.push(CppHotReloadReport { file: game.file.clone(), by_hand, outcome: CppReloadOutcome::Failed(error) });
                continue;
            }
            // Else only once it's whole; asked by hand, that's said once.
            _ if !cpp_game::is_settled(&game.file) => {
                game.by_hand |= by_hand;
                if by_hand && !std::mem::replace(&mut game.told_unsettled, true) {
                    info!("Hot Reload: {} is still being written; reloaded once it's whole", game.file.display());
                    let outcome = CppReloadOutcome::WaitsForFile;
                    reports.push(CppHotReloadReport { file: game.file.clone(), by_hand, outcome });
                }
                continue;
            }
            _ => {}
        }
        if playing && game.waiting && !by_hand {
            continue; // said already
        }
        due.push((game.file.clone(), by_hand));
    }
    for (file, by_hand) in due {
        // While playing: only waits (said once, and again when asked by hand).
        let outcome = reload_cpp_game(world, &file);
        reports.push(CppHotReloadReport { file, by_hand, outcome });
    }
    world.send_event_batch(reports);
}
