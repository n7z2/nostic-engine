//! Reimport: models, textures and sounds read again when their file, or its import
//! settings, change while the editor runs. (Unreal: Auto Reimport, and Reimport in the
//! Content Browser.) Not in a game, whose files don't change: only where assets are
//! watched ([`AssetServer::watching_for_changes`]).
//!
//! Seen by looking at the folders twice a second, on another thread, and not by the
//! system's own messages (Bevy's watcher): those come while a file is still being
//! written, and none come that Bevy understands for one another program puts in its
//! place (as many do, to never leave half a file). A changed file is read once it's the
//! same two looks in a row.
//!
//! What's read again is the same asset as before, so all that shows it, plays it or
//! names it has the new one; nothing of the level changes, and there's nothing to undo.
//! A file that's broken, or deleted, leaves the one from before. It's tried again a few
//! times, then when it changes.
//!
//! While playing, textures and sounds at once. A model that's in the level after Stop:
//! its body is made of its old shape, things are attached to its bones, and game code
//! may be in the middle of something with it.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    time::SystemTime,
};

use bevy::{
    asset::{io::AssetSourceId, UntypedAssetLoadFailedEvent},
    ecs::{entity_disabling::Disabled, system::SystemParam},
    gltf::Gltf,
    prelude::*,
    tasks::{block_on, poll_once, IoTaskPool, Task},
};

use super::{asset_of_settings, settings_file, ClipEvent, ImportSettings, ModelImport, ModelImports, ModelPoint, MODEL_EXTENSIONS};
use crate::{
    bake::{BakeCountdown, StaticGeometry},
    level::{components::kind_of, LevelObject, ObjectComponent, ObjectKind},
    physics::{has_parts, NotParts},
    render::NosMaterial,
    sound::SoundFile,
    EngineMode,
};

/// Seconds between two looks at the files.
const EVERY: f32 = 0.5;

/// How often a file that can't be read is tried, a look apart, before it's said.
const TRIES: u32 = 3;

/// Seconds after which a file that was to be read and gave no answer is forgotten: it
/// isn't used any more.
const FORGET: f32 = 30.0;

pub struct ReimportPlugin;

impl Plugin for ReimportPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Reimports>()
            .add_event::<FileReimported>()
            // (Those an app without sounds or pictures hasn't.)
            .add_event::<AssetEvent<Image>>()
            .add_event::<AssetEvent<Scene>>()
            .add_event::<AssetEvent<Gltf>>()
            .add_event::<AssetEvent<SoundFile>>()
            .add_event::<UntypedAssetLoadFailedEvent>()
            .add_systems(Update, (hear_answers.in_set(HearAnswers), look_at_files, read_waiting, bake_again).chain().run_if(resource_exists::<AssetServer>));
    }
}

/// When it's heard that a file was read: what does something for it goes before.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct HearAnswers;

/// What became of an asset's file that changed, for a tool to say. Also in the log.
#[derive(Event, Clone, Debug, PartialEq, Eq)]
pub struct FileReimported {
    /// In `assets/`.
    pub path: String,
    pub outcome: Reimported,
    /// A tool asked for it ([`reimport`]); else its file changed.
    pub asked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reimported {
    /// The new one is there.
    Read,
    /// It's in the level that plays: read after Stop.
    AfterStop,
    /// It can't be read, why: the one from before stays.
    Failed(String),
    /// It's gone: what was read of it stays.
    Deleted,
}

/// A file as it was when last looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Stamp {
    file: Option<(u64, SystemTime)>,
    settings: Option<(u64, SystemTime)>,
    /// A `.gltf`'s `.bin` of the same name.
    data: Option<(u64, SystemTime)>,
}

/// A file being read again.
struct Reading {
    asked: bool,
    tries: u32,
    since: f32,
    /// It failed: again at the next look.
    again: bool,
}

/// The files in use and how they were when they were read.
#[derive(Resource)]
pub struct Reimports {
    folder: PathBuf,
    seen: HashMap<String, Stamp>,
    /// Changed, and how: read once they're still the same at the next look.
    changing: HashMap<String, Stamp>,
    /// Those that could never be read, or not as they are now: looked at too.
    failed: HashSet<String>,
    reading: HashMap<String, Reading>,
    /// Read again just now, and for how many frames that still counts: what Bevy says of
    /// their assets comes a frame or so later.
    just_read: HashMap<String, u32>,
    after_stop: BTreeSet<String>,
    look: Option<Task<HashMap<String, Stamp>>>,
    wait: f32,
    /// Light baked with a texture that changed is baked again.
    bake: bool,
}

impl Default for Reimports {
    fn default() -> Self {
        Self::of_folder(crate::asset_root())
    }
}

impl Reimports {
    /// Those of another folder than the project's assets (tests).
    pub fn of_folder(folder: PathBuf) -> Self {
        Self {
            folder,
            seen: default(),
            changing: default(),
            failed: default(),
            reading: default(),
            just_read: default(),
            after_stop: default(),
            look: None,
            wait: 0.0,
            bake: false,
        }
    }

    /// `path` was moved or deleted by the tool itself, which knows: nothing's said of it.
    pub fn is_gone(&mut self, path: &str) {
        self.look = None; // it may have seen it still
        self.changing.remove(path);
        self.failed.remove(path);
        self.after_stop.remove(path);
        self.seen.insert(path.to_owned(), Stamp::default());
    }

    /// Where the files are: the project's `assets/`.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whether what's new of `asset` is so as its file was read again, not only once more
    /// for something else that asked for it.
    pub(crate) fn was_read_again(&self, server: &AssetServer, asset: bevy::asset::UntypedAssetId) -> bool {
        file_of(server, asset).is_none_or(|file| self.reading.contains_key(&file) || self.just_read.contains_key(&file))
    }

    /// The models that wait for Stop.
    pub fn after_stop(&self) -> impl Iterator<Item = &str> {
        self.after_stop.iter().map(String::as_str)
    }
}

/// Whether [`Reimports`] looks after this file, so nothing else needs to: assets with
/// import settings, their settings, and the data of `.gltf` files.
pub fn looks_after(path: &Path) -> bool {
    let path = path.to_string_lossy();
    ImportSettings::usual(&path).is_some() || asset_of_settings(&path).is_some() || path.to_ascii_lowercase().ends_with(".bin")
}

/// Reads the asset file `path` (in `assets/`) again now, as a tool asks for it: its
/// settings were changed, or it was replaced. False if nothing uses it, so it will be
/// read when something does. A model in a level that plays waits for Stop.
pub fn reimport(world: &mut World, path: &str) -> bool {
    let run = |In(path): In<String>, mut reimports: ResMut<Reimports>, files: Files, models: PlayedModels, mut said: EventWriter<FileReimported>| {
        if !files.in_use().contains(&path) && !reimports.failed.contains(&path) {
            return false;
        }
        reimports.look = None;
        // As it is now, or later, is how it's read: a change after this is seen.
        let now = look(&reimports.folder, HashSet::from([path.clone()]));
        match now.get(&path) {
            Some(now) => reimports.seen.insert(path.clone(), *now),
            None => reimports.seen.remove(&path),
        };
        reimports.changing.remove(&path);
        reimports.read(path, true, &files.server, &models, &mut said);
        true
    };
    world.run_system_cached_with(run, path.to_owned()).unwrap_or(false)
}

/// A tool changed only the points in the settings of the model `path` (in `assets/`),
/// and wrote them: all that's attached to them has the new ones at once, also while
/// playing, and the file isn't read again for it.
pub fn points_changed(world: &mut World, path: &str, points: &[ModelPoint]) {
    added_changed(world, path, |model| model.points = points.to_vec());
}

/// As [`points_changed`], for the events in the model's clips: what plays one of them has
/// the new ones at once.
pub fn events_changed(world: &mut World, path: &str, events: &[ClipEvent]) {
    added_changed(world, path, |model| model.events = events.to_vec());
}

fn added_changed(world: &mut World, path: &str, change: impl FnOnce(&mut ModelImport)) {
    world.get_resource_or_init::<ModelImports>().change_added(path, change);
    let Some(mut reimports) = world.get_resource_mut::<Reimports>() else { return };
    let now = look(&reimports.folder, HashSet::from([path.to_owned()])).remove(path).unwrap_or_default();
    reimports.look = None; // it may have seen them change
    let reimports = &mut *reimports;
    for seen in [&mut reimports.seen, &mut reimports.changing].into_iter().filter_map(|all| all.get_mut(path)) {
        seen.settings = now.settings;
    }
}

/// The files something uses.
#[derive(SystemParam)]
struct Files<'w> {
    server: Res<'w, AssetServer>,
    images: Option<Res<'w, Assets<Image>>>,
    scenes: Option<Res<'w, Assets<Scene>>>,
    models: Option<Res<'w, Assets<Gltf>>>,
    sounds: Option<Res<'w, Assets<SoundFile>>>,
}

impl Files<'_> {
    fn in_use(&self) -> HashSet<String> {
        let mut files = HashSet::new();
        let mut add = |id: bevy::asset::UntypedAssetId| {
            files.extend(file_of(&self.server, id));
        };
        self.images.iter().for_each(|all| all.ids().for_each(|id| add(id.untyped())));
        self.scenes.iter().for_each(|all| all.ids().for_each(|id| add(id.untyped())));
        self.models.iter().for_each(|all| all.ids().for_each(|id| add(id.untyped())));
        self.sounds.iter().for_each(|all| all.ids().for_each(|id| add(id.untyped())));
        files
    }
}

/// The asset file something loaded is from, if it's one of the project's.
fn file_of(server: &AssetServer, id: bevy::asset::UntypedAssetId) -> Option<String> {
    let path = server.get_path(id)?;
    name_of(&path)
}

fn name_of(path: &bevy::asset::AssetPath) -> Option<String> {
    let name = path.path().to_string_lossy().replace('\\', "/");
    (*path.source() == AssetSourceId::Default && ImportSettings::usual(&name).is_some()).then_some(name)
}

/// The models shown in a level that plays.
#[derive(SystemParam)]
struct PlayedModels<'w, 's> {
    mode: Option<Res<'w, State<EngineMode>>>,
    // (Also those destroyed until Stop, which brings them back as they were.)
    objects: Query<'w, 's, (Option<&'static LevelObject>, Option<&'static ObjectComponent>, Option<&'static Children>, Has<Disabled>), NotParts>,
    is_object: Query<'w, 's, (), NotParts>,
}

impl PlayedModels<'_, '_> {
    fn is_playing(&self) -> bool {
        self.mode.as_ref().is_some_and(|mode| *mode.get() == EngineMode::Playing)
    }

    fn shows(&self, path: &str) -> bool {
        self.is_playing()
            && self.objects.iter().any(|(object, component, children, _)| {
                matches!(kind_of(object, component), Some(ObjectKind::Model { path: shown, .. }) if shown == path)
                    && has_parts(children, |e| self.is_object.contains(e))
            })
    }
}

fn is_model(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ending)| MODEL_EXTENSIONS.iter().any(|e| ending.eq_ignore_ascii_case(e)))
}

impl Reimports {
    fn read(&mut self, path: String, asked: bool, server: &AssetServer, models: &PlayedModels, said: &mut EventWriter<FileReimported>) {
        if is_model(&path) && models.shows(&path) {
            info!("{path} has changed: it's in the level that plays, so it's read after Stop");
            if self.after_stop.insert(path.clone()) {
                said.write(FileReimported { path, outcome: Reimported::AfterStop, asked });
            }
            return;
        }
        server.reload(path.clone());
        self.reading.insert(path, Reading { asked, tries: 0, since: 0.0, again: false });
    }
}

/// What became of the files being read.
fn hear_answers(
    mut reimports: ResMut<Reimports>,
    files: Files,
    mut images: EventReader<AssetEvent<Image>>,
    mut scenes: EventReader<AssetEvent<Scene>>,
    mut models: EventReader<AssetEvent<Gltf>>,
    mut sounds: EventReader<AssetEvent<SoundFile>>,
    mut failed: EventReader<UntypedAssetLoadFailedEvent>,
    baked: Query<&MeshMaterial3d<NosMaterial>, With<StaticGeometry>>,
    materials: Option<Res<Assets<NosMaterial>>>,
    mut said: EventWriter<FileReimported>,
) {
    let reimports = &mut *reimports;
    let mut read: Vec<String> = Vec::new();
    let mut textures: Vec<AssetId<Image>> = Vec::new();
    for event in images.read() {
        let AssetEvent::LoadedWithDependencies { id } = event else { continue };
        let Some(file) = file_of(&files.server, id.untyped()) else { continue };
        if reimports.reading.contains_key(&file) {
            textures.push(*id);
        }
        // (A model's are there before the model is.)
        read.extend(Some(file).filter(|file| !is_model(file)));
    }
    let mut loaded = |id: bevy::asset::UntypedAssetId| read.extend(file_of(&files.server, id));
    scenes.read().for_each(|e| if let AssetEvent::LoadedWithDependencies { id } = e { loaded(id.untyped()) });
    models.read().for_each(|e| if let AssetEvent::LoadedWithDependencies { id } = e { loaded(id.untyped()) });
    sounds.read().for_each(|e| if let AssetEvent::LoadedWithDependencies { id } = e { loaded(id.untyped()) });

    reimports.just_read.retain(|_, frames| {
        *frames -= 1;
        *frames > 0
    });
    for path in read {
        reimports.failed.remove(&path);
        if let Some(reading) = reimports.reading.remove(&path) {
            info!("{path} was read again");
            reimports.just_read.insert(path.clone(), 4);
            said.write(FileReimported { path, outcome: Reimported::Read, asked: reading.asked });
        }
    }
    if let (false, Some(materials)) = (textures.is_empty(), materials) {
        let shows = |material: &NosMaterial| {
            let layers = material.layers.iter().flat_map(|l| l.textures.iter().chain([&l.mask]));
            layers.chain([&material.texture, &material.full_texture_of]).flatten().any(|t| textures.contains(&t.id()))
        };
        reimports.bake |= baked.iter().filter_map(|material| materials.get(&material.0)).any(shows);
    }
    for event in failed.read() {
        let Some(path) = name_of(&event.path) else { continue };
        reimports.failed.insert(path.clone());
        let Some(reading) = reimports.reading.get_mut(&path).filter(|reading| !reading.again) else { continue };
        reading.tries += 1;
        if reading.tries < TRIES {
            reading.again = true;
            continue;
        }
        let asked = reading.asked;
        reimports.reading.remove(&path);
        warn!("{path} can't be read, so the one from before stays until it changes: {}", event.error);
        let why = plainly(&event.error.to_string(), &path);
        said.write(FileReimported { path, outcome: Reimported::Failed(why), asked });
    }
}

/// What an error of reading `path` says after which file, which loader and which of
/// Bevy's parts it is.
fn plainly(error: &str, path: &str) -> String {
    let why = error.split_once("with asset loader '").and_then(|(_, rest)| rest.split_once("': ")).map_or(error, |(_, why)| why);
    let why = why.split_once(&format!("{path}: ")).map_or(why, |(_, why)| why);
    let why = why.strip_prefix("failed to load an image: ").unwrap_or(why);
    let why = why.split_once(", this is an error in `").map_or(why, |(why, _)| why).trim();
    why.chars().take(1).flat_map(char::to_uppercase).chain(why.chars().skip(1)).collect()
}

/// Looks at the files in use, on another thread, and reads those that changed.
fn look_at_files(
    mut reimports: ResMut<Reimports>,
    files: Files,
    models: PlayedModels,
    time: Res<Time<Real>>,
    mut said: EventWriter<FileReimported>,
) {
    if !files.server.watching_for_changes() {
        return;
    }
    let reimports = &mut *reimports;
    let dt = time.delta_secs();
    reimports.reading.retain(|_, reading| {
        reading.since += dt;
        reading.since < FORGET
    });
    if let Some(look) = &mut reimports.look {
        let Some(found) = block_on(poll_once(look)) else { return };
        reimports.look = None;
        reimports.wait = EVERY;
        let mut changed: Vec<(String, Stamp)> = found.into_iter().filter(|(path, now)| reimports.has_changed(path, *now)).collect();
        changed.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, now) in changed {
            if now.file.is_some() {
                reimports.read(path, false, &files.server, &models, &mut said);
                continue;
            }
            reimports.after_stop.remove(&path);
            warn!("{path} was deleted: what was read of it stays until the level is opened again");
            said.write(FileReimported { path, outcome: Reimported::Deleted, asked: false });
        }
        for (path, reading) in reimports.reading.iter_mut().filter(|(_, reading)| reading.again) {
            reading.again = false;
            files.server.reload(path.clone());
        }
        return;
    }
    reimports.wait -= dt;
    if reimports.wait > 0.0 {
        return;
    }
    let mut paths = files.in_use();
    paths.extend(reimports.failed.iter().cloned());
    // What isn't used any more is read anew when it is.
    reimports.seen.retain(|path, _| paths.contains(path));
    reimports.changing.retain(|path, _| paths.contains(path));
    let folder = reimports.folder.clone();
    reimports.look = Some(IoTaskPool::get().spawn(async move { look(&folder, paths) }));
}

impl Reimports {
    /// `path` is as `now`: whether it's to be read again.
    fn has_changed(&mut self, path: &str, now: Stamp) -> bool {
        match self.seen.get(path) {
            // Read a moment ago.
            None => {
                self.seen.insert(path.to_owned(), now);
                false
            }
            Some(seen) if *seen == now => {
                self.changing.remove(path);
                false
            }
            Some(_) if self.changing.get(path) == Some(&now) => {
                self.changing.remove(path);
                self.seen.insert(path.to_owned(), now);
                true
            }
            Some(_) => {
                self.changing.insert(path.to_owned(), now);
                false
            }
        }
    }
}

/// How the files are now. One whose folder can't be looked into is left out.
fn look(root: &Path, files: HashSet<String>) -> HashMap<String, Stamp> {
    let mut by_folder: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for file in files {
        by_folder.entry(root.join(&file).parent().unwrap_or(root).to_owned()).or_default().push(file);
    }
    let mut found = HashMap::new();
    for (folder, files) in by_folder {
        let mut there: HashMap<String, (u64, SystemTime)> = HashMap::new();
        match std::fs::read_dir(&folder) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let Ok(about) = entry.metadata() else { continue };
                    let changed = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    there.insert(entry.file_name().to_string_lossy().to_lowercase(), (about.len(), changed));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => continue,
        }
        for file in files {
            let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
            let path = Path::new(&file);
            let data = file.to_ascii_lowercase().ends_with(".gltf").then(|| name(&path.with_extension("bin")));
            let stamp = Stamp {
                file: there.get(&name(path)).copied(),
                settings: there.get(&name(&settings_file(path))).copied(),
                data: data.and_then(|data| there.get(&data).copied()),
            };
            found.insert(file, stamp);
        }
    }
    found
}

/// Play has stopped: the models that waited for it.
fn read_waiting(mut reimports: ResMut<Reimports>, server: Res<AssetServer>, models: PlayedModels, mut said: EventWriter<FileReimported>) {
    if reimports.after_stop.is_empty() || models.is_playing() {
        return;
    }
    for path in std::mem::take(&mut reimports.after_stop) {
        reimports.read(path, false, &server, &models, &mut said);
    }
}

/// A texture on something with baked light was read again: the light it gives back may
/// be another, so it's baked again (after Stop). Models do so themselves
/// ([`crate::models`]).
fn bake_again(mut reimports: ResMut<Reimports>, bake: Option<ResMut<BakeCountdown>>, models: PlayedModels) {
    if !reimports.bake || models.is_playing() {
        return;
    }
    reimports.bake = false;
    if let Some(mut bake) = bake {
        bake.0 = Some(20);
    }
}
