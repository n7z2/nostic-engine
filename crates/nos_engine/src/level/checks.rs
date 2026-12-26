//! The level's problems: what checking it finds (files it uses that aren't there,
//! classes the game doesn't have, objects named that are gone, things placed outside
//! the world or twice), and what the engine said while it opened, baked, built its
//! navigation or read its files. Unreal: Map Check (`MAP CHECK`, `AActor::CheckForErrors`,
//! the Message Log's "Map Check" page) and the Message Log's Load Errors and Lighting
//! Results pages.
//!
//! A check is never run every frame: the editor runs [`check_open_level`] as a level
//! opens, as it's saved and when asked (Build > Check Level, the Messages tab's
//! button). What the engine says ([`LevelProblems::reported`]) is taken from the log as
//! it comes, by category: only the lines that are new are looked at.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

use bevy::{asset::UntypedAssetLoadFailedEvent, ecs::event::EventCursor, prelude::*};
use ron::Value;

use super::{collect_level, places_together, CurrentLevel, Level, LevelObjectData, ObjectKind, BUILTIN_CHECKER};
use crate::{
    actor::{name_slots, name_trouble, object_fields, ActorData, ActorRegistry, LogLevel},
    console::OutputLog,
};

/// How bad a problem is. Unreal: `EMessageSeverity` (Error, Warning, Info).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Something won't work: a file or class that isn't there, an object named that's gone.
    Error,
    /// Something probably isn't as meant: placed twice, below the Kill Height.
    Warning,
    /// Worth knowing: a value kept for a field its class no longer has.
    Info,
}

/// What found a problem: a check of the level, or what the engine said doing one of
/// its jobs. Unreal: the Message Log's pages (Map Check, Load Errors, Lighting Results,
/// Asset Tools).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProblemSource {
    /// [`check_level`].
    Check,
    /// Opening or saving the level, reading its models and other files.
    Load,
    /// Baking its lighting or lightmaps.
    Bake,
    /// Building its navigation mesh.
    Navigation,
    /// Importing files (their import settings, reading them again).
    Import,
}

impl ProblemSource {
    /// Its name, as the Messages tab shows it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Check => "Check",
            Self::Load => "Load",
            Self::Bake => "Bake",
            Self::Navigation => "Navigation",
            Self::Import => "Import",
        }
    }
}

/// One problem of the level. Unreal: a line of the Message Log (`FTokenizedMessage`),
/// with its object and asset as links (`FUObjectToken`, `FAssetNameToken`).
#[derive(Clone, Debug, PartialEq)]
pub struct LevelProblem {
    pub severity: Severity,
    pub source: ProblemSource,
    /// The object of the level it's about, by name, if any: the text follows its name
    /// ("uses ..., which isn't in the game's assets").
    pub object: Option<String>,
    /// That object's place in the level's list, as [`level_objects`](super::level_objects)
    /// gives them (and [`level_object_entities`](super::level_object_entities) their
    /// entities): which of several objects of one name it is. Unreal's message token
    /// holds the actor itself.
    pub object_at: Option<usize>,
    /// A file of `assets/` it's about that's there to be shown, if any: the text
    /// follows it (after the object's name, if both).
    pub asset: Option<String>,
    /// What's wrong, in plain words.
    pub text: String,
}

impl LevelProblem {
    fn on(severity: Severity, object: &str, text: impl Into<String>) -> Self {
        Self { severity, source: ProblemSource::Check, object: Some(object.to_owned()), object_at: None, asset: None, text: text.into() }
    }

    fn of_level(severity: Severity, text: impl Into<String>) -> Self {
        Self { severity, source: ProblemSource::Check, object: None, object_at: None, asset: None, text: text.into() }
    }

    /// The engine's own line about the level, from `source`, and the file it's about.
    fn said(severity: Severity, source: ProblemSource, asset: Option<String>, text: impl Into<String>) -> Self {
        Self { severity, source, object: None, object_at: None, asset, text: text.into() }
    }

    /// On the `at`-th object of the level's list.
    fn at(mut self, at: usize) -> Self {
        self.object_at = Some(at);
        self
    }

    /// The whole line, the object's name and the file first: for the log and tests.
    pub fn line(&self) -> String {
        let object = self.object.as_ref().map(|o| format!("\"{o}\" "));
        let asset = self.asset.as_ref().map(|a| format!("{a} "));
        format!("{}{}{}", object.unwrap_or_default(), asset.unwrap_or_default(), self.text)
    }
}

/// The open level's problems: the last check's ([`check_open_level`]) and what the
/// engine said since the level opened ([`ProblemSource`]: loading, baking, navigation,
/// imports). Unreal: the Message Log's Map Check page and those beside it.
#[derive(Resource, Debug, Default)]
pub struct LevelProblems {
    /// What the last check found, errors first.
    pub checked: Vec<LevelProblem>,
    /// The level the last check was of ("" for none yet).
    pub checked_level: String,
    /// How many checks have run: changes with each.
    pub checks: u32,
    /// How long the last check took, in milliseconds.
    pub check_ms: f32,
    /// The engine's warnings and errors about the level since it opened, oldest first
    /// (at most [`LevelProblems::KEPT`]).
    pub reported: Vec<LevelProblem>,
    /// The files of `assets/` the level used at the last check that are there.
    used_files: BTreeSet<String>,
    /// Files the asset server couldn't read that the level didn't use at the last
    /// check (a thumbnail's, a preview's): kept in case the next check finds it does.
    unclaimed: Vec<LevelProblem>,
    /// The check `unclaimed` was last looked at after.
    claimed_at: u32,
    /// The log line looked at next.
    log_seen: u64,
    /// The level they're of ([`CurrentLevel::generation`]).
    generation: Option<u32>,
    asset_failures: EventCursor<UntypedAssetLoadFailedEvent>,
}

impl LevelProblems {
    /// How many of [`reported`](Self::reported) it keeps.
    pub const KEPT: usize = 500;

    /// The last check's, then what the engine said.
    pub fn all(&self) -> impl Iterator<Item = &LevelProblem> {
        self.checked.iter().chain(&self.reported)
    }

    /// How many of all are this bad.
    pub fn count(&self, severity: Severity) -> usize {
        self.all().filter(|p| p.severity == severity).count()
    }

    /// Adds a problem the engine (or a tool) found doing its job, as a line of its
    /// page. Unreal: `FMessageLog("LoadErrors").Error(...)`.
    pub fn report(&mut self, problem: LevelProblem) {
        self.reported.push(problem);
        if self.reported.len() > Self::KEPT {
            self.reported.remove(0);
        }
    }
}

/// The log categories whose warnings and errors are about the level, and the job they
/// come from ([`crate::console::log::category_of`]).
const REPORTED: [(&str, ProblemSource); 6] = [
    ("level", ProblemSource::Load),
    ("models", ProblemSource::Load),
    ("import", ProblemSource::Import),
    ("bake", ProblemSource::Bake),
    ("lightmap", ProblemSource::Bake),
    ("nav", ProblemSource::Navigation),
];

/// Places further from the level's middle than this many metres (along any axis) lose
/// too much precision to show and move smoothly. Unreal: `WORLD_MAX` (its world bounds).
pub const WORLD_EXTENT: f32 = 10_000.0;

/// An object this many metres below the lowest Static object, in a level without a
/// Kill Height, is reported as fallen out of it.
pub const FAR_BELOW: f32 = 100.0;

/// How close two objects' places must be to be the same (metres; a scale or a turn the same).
const SAME_PLACE: f32 = 0.001;

/// Keeps [`LevelProblems::reported`]: emptied as a level opens, then the warnings and
/// errors of [`REPORTED`]'s categories as the log says them (only its new lines are
/// looked at), and the files of `assets/` the level uses that the asset server couldn't
/// read (those that aren't there are the check's, with the object that uses them; those
/// it doesn't use, a thumbnail's or a preview's, aren't the level's).
pub(crate) fn keep_reported_problems(
    mut problems: ResMut<LevelProblems>,
    current: Res<CurrentLevel>,
    log: Option<Res<OutputLog>>,
    failures: Option<Res<Events<UntypedAssetLoadFailedEvent>>>,
) {
    let problems = &mut *problems;
    if problems.generation != Some(current.generation) {
        problems.generation = Some(current.generation);
        problems.reported.clear();
        problems.unclaimed.clear();
        problems.used_files.clear();
        problems.log_seen = log.as_ref().map_or(0, |log| log.next_number());
    }
    if let Some(log) = log.filter(|log| log.next_number() != problems.log_seen) {
        let mut found = Vec::new();
        for line in log.since(problems.log_seen) {
            let severity = match line.level {
                LogLevel::Error => Severity::Error,
                LogLevel::Warning => Severity::Warning,
                LogLevel::Info => continue,
            };
            let Some((_, source)) = REPORTED.iter().find(|(category, _)| *category == line.category) else { continue };
            found.push(LevelProblem::said(severity, *source, None, line.message.clone()));
        }
        problems.log_seen = log.next_number();
        for problem in found {
            problems.report(problem);
        }
    }
    let mut fresh = false;
    if let Some(failures) = failures {
        let failed: Vec<LevelProblem> = problems
            .asset_failures
            .read(&failures)
            .map(|failure| {
                let path = failure.path.path().to_string_lossy().replace('\\', "/");
                LevelProblem::said(Severity::Error, ProblemSource::Load, Some(path), format!("couldn't be read: {}", failure.error))
            })
            .collect();
        fresh = !failed.is_empty();
        problems.unclaimed.extend(failed);
    }
    // Those of the files the level uses, now or as the next check finds: looked at only
    // when one comes or a check ran.
    if !problems.unclaimed.is_empty() && (fresh || problems.claimed_at != problems.checks) {
        problems.claimed_at = problems.checks;
        let (used, other): (Vec<_>, Vec<_>) = std::mem::take(&mut problems.unclaimed)
            .into_iter()
            .partition(|p| p.asset.as_ref().is_some_and(|a| problems.used_files.contains(a)));
        problems.unclaimed = other;
        problems.unclaimed.truncate(LevelProblems::KEPT);
        for problem in used {
            problems.report(problem);
        }
    }
}

/// Checks the open level ([`check_level`] of it as it would be saved, with the game's
/// classes and `assets/`), keeps what it finds in [`LevelProblems`] and says how it
/// went in the log. Unreal: `MAP CHECK` (Build > Map Check).
pub fn check_open_level(world: &mut World) {
    let started = Instant::now();
    let name = world.resource::<CurrentLevel>().name.clone();
    let level = collect_level(world, &name);
    let (found, used_files) = match world.get_resource::<ActorRegistry>() {
        Some(classes) => check_level_and_files(&level, classes, &crate::asset_root()),
        None => check_level_and_files(&level, &ActorRegistry::default(), &crate::asset_root()),
    };
    let check_ms = started.elapsed().as_secs_f32() * 1000.0;
    let count = |severity| found.iter().filter(|p: &&LevelProblem| p.severity == severity).count();
    let shown = if name.is_empty() { "the level" } else { &name };
    info!(
        "Checked {shown}: {} errors, {} warnings, {} notes, in {check_ms:.1} ms",
        count(Severity::Error),
        count(Severity::Warning),
        count(Severity::Info)
    );
    let mut problems = world.get_resource_or_init::<LevelProblems>();
    problems.checked = found;
    problems.used_files = used_files;
    problems.checked_level = name;
    problems.checks += 1;
    problems.check_ms = check_ms;
}

/// Everything wrong with `level` that can be told without playing it, errors first:
/// - files of `assets/` it uses that aren't there (models, textures, sounds, videos,
///   sequences, shaders, Animation States, its classes' asset and data fields);
/// - classes the game doesn't have (`classes`), its own and Level Settings > Game's,
///   and values kept for fields a class no longer has;
/// - names of objects that aren't in the level, or not of the class wanted, or that
///   several objects have (a class's object and event call fields, a Sequence
///   Player's When Finished, a TV's camera, what it's attached to);
/// - places that aren't numbers, beyond [`WORLD_EXTENT`], below the Kill Height
///   (characters and physics objects) or [`FAR_BELOW`] the lowest Static object;
/// - the same object (all but its name) placed twice at the same place, two components of an object with
///   one name; models, sounds and Sequence
///   Players with no file chosen; a second sun, ambient light or height fog, of which
///   only the first counts.
///
/// Each line on an object knows which of the list it is ([`LevelProblem::object_at`]).
///
/// Unreal: Map Check, each actor's `CheckForErrors`.
pub fn check_level(level: &Level, classes: &ActorRegistry, assets: &Path) -> Vec<LevelProblem> {
    check_level_and_files(level, classes, assets).0
}

/// [`check_level`], and the files of `assets/` the level uses that are there.
fn check_level_and_files(level: &Level, classes: &ActorRegistry, assets: &Path) -> (Vec<LevelProblem>, BTreeSet<String>) {
    let mut problems = Vec::new();
    let mut files = FileCheck { assets, there: BTreeMap::new(), materials: BTreeMap::new() };
    let named = Names::of(&level.objects);
    for (i, object) in level.objects.iter().enumerate() {
        let before = problems.len();
        check_files(object, &mut files, &mut problems);
        check_kind(object, &named, &mut problems);
        check_classes(object, classes, &named, &mut files, &mut problems);
        for problem in &mut problems[before..] {
            problem.object_at = Some(i);
        }
    }
    for (role, class) in [
        ("Rules Class", &level.game.rules_class),
        ("Player Class", &level.game.player_class),
        ("HUD Class", &level.game.hud_class),
    ] {
        if let Some(class) = class.as_deref().filter(|c| !c.is_empty() && !classes.0.contains_key(*c)) {
            let text = format!("Level Settings > Game's {role} is \"{class}\", which the game doesn't have (not built yet, or renamed)");
            problems.push(LevelProblem::of_level(Severity::Error, text));
        }
    }
    check_places(level, classes, &mut problems);
    check_only_firsts(&level.objects, &mut problems);
    problems.sort_by_key(|p| p.severity);
    (problems, files.there.into_iter().filter(|(_, there)| *there).map(|(file, _)| file).collect())
}

/// Whether files of `assets/` are there, each looked at once.
struct FileCheck<'a> {
    assets: &'a Path,
    there: BTreeMap<String, bool>,
    /// Material files read, each once: what they say, or why they can't be read.
    materials: BTreeMap<String, Result<crate::material::MaterialAsset, String>>,
}

impl FileCheck<'_> {
    /// A material file of `assets/` that's there, as it reads.
    fn material(&mut self, path: &str) -> &Result<crate::material::MaterialAsset, String> {
        let assets = self.assets;
        self.materials.entry(path.to_owned()).or_insert_with(|| crate::material::MaterialAsset::load(&assets.join(path)))
    }

    /// Whether `path` names a file or folder that isn't there (an empty one and the
    /// engine's own, `builtin:`, are fine).
    fn missing(&mut self, path: &str) -> bool {
        let path = path.split('#').next().unwrap_or_default().trim();
        if path.is_empty() || path == BUILTIN_CHECKER || path.starts_with("builtin:") {
            return false;
        }
        let assets = self.assets;
        !*self.there.entry(path.to_owned()).or_insert_with(|| assets.join(path).exists())
    }
}

/// Each object's name, its class ("" for none) and its kind.
struct Names<'a>(Vec<(&'a str, &'a str, &'a ObjectKind)>);

impl<'a> Names<'a> {
    fn of(objects: &'a [LevelObjectData]) -> Self {
        Self(objects.iter().map(|o| (o.name.as_str(), o.actor.as_ref().map_or("", |a| a.class.as_str()), &o.kind)).collect())
    }

    /// What's wrong with naming `name` where an object of the class `wants` ("" for
    /// any) is wanted, with how bad it is, by the rules and words play finds objects
    /// with (`actor::name_trouble`): one that isn't there or of another class an
    /// error, several of the name a warning. None for an empty name.
    fn problem(&self, name: &str, wants: &str) -> Option<(Severity, String)> {
        if name.is_empty() {
            return None;
        }
        let named = self.0.iter().filter(|(n, ..)| *n == name).count();
        let fitting = self.0.iter().filter(|(n, class, _)| *n == name && (wants.is_empty() || *class == wants)).count();
        name_trouble(name, wants, named, fitting).map(|(several, text)| (if several { Severity::Warning } else { Severity::Error }, text))
    }
}

/// Files it uses that aren't there: its kind's, its look's, its components'... (not
/// its classes' fields: [`check_classes`]).
fn check_files(object: &LevelObjectData, files: &mut FileCheck, problems: &mut Vec<LevelProblem>) {
    let mut own = object.clone();
    own.actor = None;
    for component in &mut own.components {
        component.actor = None;
    }
    let mut paths: Vec<String> = own.asset_paths_mut().into_iter().map(|p| p.clone()).collect();
    paths.sort();
    paths.dedup();
    for path in paths.into_iter().filter(|p| files.missing(p)) {
        problems.push(LevelProblem::on(Severity::Error, &object.name, format!("uses {path}, which isn't in the game's assets")));
    }
    let mut read = BTreeSet::new();
    for (slot, path) in &object.materials {
        if !crate::material::is_material_file(path) {
            let text = format!("shows {path} in its slot \"{slot}\", which isn't a material's file (.{}): it shows its own", crate::material::MATERIAL_EXTENSION);
            problems.push(LevelProblem::on(Severity::Error, &object.name, text));
            continue;
        }
        // What the file uses, once for all the slots that show it (one that isn't there
        // is said above).
        if files.missing(path) || !read.insert(path) {
            continue;
        }
        let material = match files.material(path) {
            Ok(material) => material.clone(),
            Err(why) => {
                let text = format!("shows {path} in its slot \"{slot}\", which can't be read ({why}): it shows its own");
                problems.push(LevelProblem::on(Severity::Error, &object.name, text));
                continue;
            }
        };
        // An instance: its parents there, readable and not round in a loop.
        let find = |parent: &str| match files.missing(parent) {
            true => crate::material::Found::Missing,
            false => files.material(parent).clone().map_or(crate::material::Found::Missing, crate::material::Found::Read),
        };
        let resolved = material.resolve(path, find);
        let plain = "it shows a plain white material, as a new one is";
        match resolved.as_ref().and_then(|resolved| resolved.trouble.as_ref()) {
            Some(crate::material::ParentTrouble::Missing(parent)) => {
                let text = format!("shows {path}, whose parent {parent} isn't in the game's assets, isn't a material's file or can't be read: {plain}");
                problems.push(LevelProblem::on(Severity::Error, &object.name, text));
            }
            Some(crate::material::ParentTrouble::Loop(round)) => {
                let text = format!("shows {path}, whose parents go round in a loop ({}): {plain}", round.join(" → "));
                problems.push(LevelProblem::on(Severity::Error, &object.name, text));
            }
            None => {}
        }
        let Some(material) = resolved.map(|resolved| resolved.material) else { continue };
        // Built from blocks: nothing wrong in them (the Material tab says what, on them).
        let compiled = material.compiled_graph();
        if let Some(compiled) = compiled.filter(|compiled| !compiled.is_usable()) {
            let first = compiled.trouble.iter().chain(compiled.mistakes.values().flatten()).next().cloned().unwrap_or_default();
            let text = format!("shows {path}, whose blocks have a mistake ({first}): it's drawn without them, from its settings alone");
            problems.push(LevelProblem::on(Severity::Error, &object.name, text));
        }
        // (One that's there is then the level's: if it can't be read, the asset server's
        // failure is on its page.)
        for texture in material.textures().into_iter().flatten().filter(|texture| files.missing(texture)) {
            let text = match material.graph.is_some() {
                false => format!("shows {path}, whose texture {texture} isn't in the game's assets: it shows that material's colour alone"),
                true => format!("shows {path}, whose blocks read {texture}, which isn't in the game's assets: they read white there"),
            };
            problems.push(LevelProblem::on(Severity::Error, &object.name, text));
        }
    }
}

/// What its kind needs: a file chosen, the objects it names there.
fn check_kind(object: &LevelObjectData, named: &Names, problems: &mut Vec<LevelProblem>) {
    let name = &object.name;
    match &object.kind {
        ObjectKind::Model { path, .. } if path.trim().is_empty() => {
            problems.push(LevelProblem::on(Severity::Warning, name, "is a Model with no file chosen: it shows nothing"));
        }
        ObjectKind::Sound(source) if source.sound.trim().is_empty() => {
            problems.push(LevelProblem::on(Severity::Warning, name, "is a Sound with no file chosen: it plays nothing"));
        }
        ObjectKind::SequencePlayer(placed) => {
            if placed.sequence.trim().is_empty() {
                problems.push(LevelProblem::on(Severity::Warning, name, "is a Sequence Player with no sequence chosen"));
            }
            for call in &placed.when_finished {
                if let Some((severity, text)) = named.problem(call.object.name(), "") {
                    problems.push(LevelProblem::on(severity, name, format!("calls \"{}\" When Finished, but {text}", call.event)));
                }
            }
        }
        ObjectKind::Tv { camera: Some(camera), .. } if !camera.is_empty() => {
            let cameras = named.0.iter().filter(|(n, _, kind)| *n == camera && matches!(kind, ObjectKind::Camera(_))).count();
            let text = match (named.0.iter().any(|(n, ..)| *n == camera), cameras) {
                (false, _) => Some((Severity::Error, format!("shows the camera \"{camera}\", which isn't in the level"))),
                (true, 0) => Some((Severity::Error, format!("shows \"{camera}\", which isn't a Camera"))),
                (_, 1) => None,
                (_, n) => Some((Severity::Warning, format!("shows the camera \"{camera}\", and {n} cameras are called that: the first is used"))),
            };
            if let Some((severity, text)) = text {
                problems.push(LevelProblem::on(severity, name, text));
            }
        }
        _ => {}
    }
    // Components are found by name, one of a name per object.
    let mut seen = std::collections::BTreeSet::new();
    for component in object.components.iter().filter(|c| !seen.insert(c.name.as_str())) {
        let text = format!("has more than one component called \"{}\": game code finds only the first", component.name);
        problems.push(LevelProblem::on(Severity::Warning, name, text));
    }
    if let Some(attach) = object.attach.as_ref().filter(|a| !a.to.is_empty()) {
        if attach.to == *name {
            problems.push(LevelProblem::on(Severity::Warning, name, "is attached to itself: it stays where it is"));
        } else if !named.0.iter().any(|(n, ..)| *n == attach.to) {
            let text = format!("is attached to \"{}\", which isn't in the level: it stays where it is", attach.to);
            problems.push(LevelProblem::on(Severity::Warning, name, text));
        }
    }
}

/// Its class and its components' classes: there, their asset and data fields' files
/// there, the objects their fields name in the level, no values kept for fields they
/// don't have.
fn check_classes(object: &LevelObjectData, classes: &ActorRegistry, named: &Names, files: &mut FileCheck, problems: &mut Vec<LevelProblem>) {
    let own = object.actor.iter().map(|actor| (actor, String::new()));
    let components = object.components.iter().filter_map(|c| Some((c.actor.as_ref()?, format!("its component \"{}\": ", c.name))));
    for (actor, whose) in own.chain(components) {
        if actor.class.is_empty() {
            continue;
        }
        let Some(class) = classes.0.get(&actor.class) else {
            let text = format!("{whose}has the class \"{}\", which the game doesn't have (not built yet, or renamed)", actor.class);
            problems.push(LevelProblem::on(Severity::Error, &object.name, text));
            continue;
        };
        let value = |field: &str| actor.fields.get(field).or_else(|| class.default_of(field)).cloned();
        let shown = |field: &str| class.display_name(field);
        let asset_fields = class.info.iter().filter(|(_, info)| info.asset.is_some()).map(|(field, _)| field);
        for field in asset_fields.chain(class.data.keys()) {
            for path in texts_in(value(field)).into_iter().filter(|p| files.missing(p)) {
                let text = format!("{whose}its {} uses {path}, which isn't in the game's assets", shown(field));
                problems.push(LevelProblem::on(Severity::Error, &object.name, text));
            }
        }
        for (field, wants, call) in object_fields(&actor.class, classes) {
            let Some(mut saved) = value(&field) else { continue };
            for slot in name_slots(&mut saved, call) {
                let Value::String(target) = &*slot else { continue };
                if let Some((severity, text)) = named.problem(target, &wants) {
                    problems.push(LevelProblem::on(severity, &object.name, format!("{whose}its {} {text}", shown(&field))));
                }
            }
        }
        check_kept_fields(actor, class, &whose, &object.name, problems);
    }
}

/// Values the level keeps for fields the class no longer has (renamed or taken out):
/// they're left out as it's made.
fn check_kept_fields(actor: &ActorData, class: &crate::actor::ActorClass, whose: &str, object: &str, problems: &mut Vec<LevelProblem>) {
    for field in actor.fields.keys().filter(|f| !class.has(f)) {
        let text = format!("{whose}keeps a value for \"{field}\", which its class {} doesn't have: it's left out", actor.class);
        problems.push(LevelProblem::on(Severity::Info, object, text));
    }
}

/// The texts of a field's value: itself, or each of an array's.
fn texts_in(value: Option<Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => vec![text],
        Some(Value::Seq(items)) => items.into_iter().filter_map(|item| if let Value::String(text) = item { Some(text) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// Places that aren't numbers, too far out or below the level, and objects placed twice.
fn check_places(level: &Level, classes: &ActorRegistry, problems: &mut Vec<LevelProblem>) {
    let places = places_together(&level.objects);
    let lowest_static = level
        .objects
        .iter()
        .zip(&places)
        .filter(|(o, place)| o.static_geometry && place.translation.is_finite())
        .map(|(_, place)| place.translation.y)
        .reduce(f32::min);
    let falls = |object: &LevelObjectData| {
        let pawn = object.actor.as_ref().and_then(|a| classes.0.get(&a.class)).is_some_and(|c| c.pawn);
        matches!(object.kind, ObjectKind::Player) || object.physics.is_some() || pawn
    };
    // Where each is, to the centimetre, for those placed twice.
    let mut at: BTreeMap<[i64; 3], Vec<usize>> = BTreeMap::new();
    for (i, (object, place)) in level.objects.iter().zip(&places).enumerate() {
        let name = &object.name;
        let at_all = place.translation.is_finite() && place.rotation.is_finite() && place.scale.is_finite();
        if !at_all {
            problems.push(LevelProblem::on(Severity::Error, name, "has a place, turn or scale that isn't a number").at(i));
            continue;
        }
        let far = place.translation.abs().max_element();
        if far > WORLD_EXTENT {
            let text = format!("is {:.1} km from the level's middle: beyond {:.0} km it shakes as it moves", far / 1000.0, WORLD_EXTENT / 1000.0);
            problems.push(LevelProblem::on(Severity::Warning, name, text).at(i));
        }
        let y = place.translation.y;
        match (level.world.kill_height, lowest_static) {
            (Some(kill), _) if y < kill && falls(object) => {
                let text = format!("is below the level's Kill Height ({kill} m): it's out of the level as play starts");
                problems.push(LevelProblem::on(Severity::Warning, name, text).at(i));
            }
            (None, Some(floor)) if y < floor - FAR_BELOW => {
                let text = format!("is {:.0} m below the lowest Static object: fallen out of the level?", floor - y);
                problems.push(LevelProblem::on(Severity::Warning, name, text).at(i));
            }
            _ => {}
        }
        at.entry(place.translation.to_array().map(|v| (v * 100.0).round() as i64)).or_default().push(i);
    }
    for together in at.values().filter(|t| t.len() > 1) {
        for (n, &i) in together.iter().enumerate() {
            let twin = together[..n].iter().find(|&&j| same_and_together(&level.objects[i], &places[i], &level.objects[j], &places[j]));
            if let Some(&j) = twin {
                let text = format!("is in the same place as \"{}\", and the same: placed twice?", level.objects[j].name);
                problems.push(LevelProblem::on(Severity::Warning, &level.objects[i].name, text).at(i));
            }
        }
    }
}

/// The same in all but their names and folders (two zones in one place that do
/// different things aren't), in the same place, turned and scaled the same.
fn same_and_together(a: &LevelObjectData, a_at: &Transform, b: &LevelObjectData, b_at: &Transform) -> bool {
    let together = a_at.translation.distance(b_at.translation) < SAME_PLACE
        && a_at.rotation.angle_between(b_at.rotation) < SAME_PLACE
        && (a_at.scale - b_at.scale).abs().max_element() < SAME_PLACE;
    let but_named = |o: &LevelObjectData| LevelObjectData { name: String::new(), folder: String::new(), transform: b.transform, ..o.clone() };
    together && a.kind == b.kind && but_named(a) == but_named(b)
}

/// A second sun, ambient light or height fog shown in the game: only the first counts
/// (`render::world_light`).
fn check_only_firsts(objects: &[LevelObjectData], problems: &mut Vec<LevelProblem>) {
    let kinds: [(&str, fn(&ObjectKind) -> bool); 3] = [
        ("Directional Light", |k| matches!(k, ObjectKind::DirectionalLight(_))),
        ("Ambient Light", |k| matches!(k, ObjectKind::AmbientLight(_))),
        ("Height Fog", |k| matches!(k, ObjectKind::HeightFog(_))),
    ];
    for (kind, is) in kinds {
        let mut shown = objects.iter().enumerate().filter(|(_, o)| is(&o.kind) && !o.hidden_in_game);
        let Some((_, first)) = shown.next() else { continue };
        for (i, other) in shown {
            let text = format!("is another {kind}: only the first shown counts, \"{}\"", first.name);
            problems.push(LevelProblem::on(Severity::Warning, &other.name, text).at(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorData, AssetKind, ClassFields, EventCall, Fields, ObjectRef},
        level::LevelAttach,
        sound::SoundSource,
    };

    fn model(name: &str, path: &str, at: Vec3) -> LevelObjectData {
        LevelObjectData::new(name, Transform::from_translation(at), ObjectKind::Model { path: path.into(), animated: false, autoplay: None })
    }

    fn level(objects: Vec<LevelObjectData>) -> Level {
        Level { objects, ..Level::empty("Test") }
    }

    fn assets() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_level_checks_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Meshes")).unwrap();
        std::fs::write(dir.join("Meshes/chair.glb"), b"").unwrap();
        dir
    }

    fn lines(problems: &[LevelProblem]) -> Vec<String> {
        problems.iter().map(|p| format!("{:?}: {}", p.severity, p.line())).collect()
    }

    #[test]
    fn a_tidy_level_has_no_problems() {
        let tidy = level(vec![model("Chair", "Meshes/chair.glb", Vec3::ZERO)]);
        let found = check_level(&tidy, &ActorRegistry::default(), &assets());
        assert!(found.is_empty(), "{:#?}", lines(&found));
    }

    #[test]
    fn files_not_there_are_errors_with_their_object() {
        let mut lamp = model("Lamp", "Meshes/lamp.glb", Vec3::X);
        lamp.footsteps = "Sounds/Steps".into();
        let found = check_level(&level(vec![lamp, model("Chair", "Meshes/chair.glb", Vec3::ZERO)]), &ActorRegistry::default(), &assets());
        assert_eq!(
            lines(&found),
            [
                "Error: \"Lamp\" uses Meshes/lamp.glb, which isn't in the game's assets",
                "Error: \"Lamp\" uses Sounds/Steps, which isn't in the game's assets"
            ]
        );
        assert_eq!(found[0].object.as_deref(), Some("Lamp"));
    }

    /// A material slot naming a file that's gone, or one that isn't a material's.
    #[test]
    fn material_slots_name_material_files_that_are_there() {
        let dir = assets();
        std::fs::create_dir_all(dir.join("Materials")).unwrap();
        std::fs::write(dir.join("Materials/Wall.material.ron"), b"()").unwrap();
        let mut chair = model("Chair", "Meshes/chair.glb", Vec3::ZERO);
        chair.materials.insert("Seat".into(), "Materials/Wall.material.ron".into());
        assert!(check_level(&level(vec![chair.clone()]), &ActorRegistry::default(), &dir).is_empty());
        chair.materials.insert("Legs".into(), "Materials/Gone.material.ron".into());
        chair.materials.insert("Seat".into(), "Meshes/chair.glb".into());
        assert_eq!(
            lines(&check_level(&level(vec![chair]), &ActorRegistry::default(), &dir)),
            [
                "Error: \"Chair\" uses Materials/Gone.material.ron, which isn't in the game's assets",
                "Error: \"Chair\" shows Meshes/chair.glb in its slot \"Seat\", which isn't a material's file (.material.ron): it shows its own"
            ]
        );
    }

    /// What a material file a slot shows uses: its texture there, the file readable; said
    /// once for all the slots that show it, of the object that shows it.
    #[test]
    fn material_files_slots_show_have_their_textures() {
        // A folder of its own: its texture comes and goes.
        let dir = std::env::temp_dir().join(format!("nos_level_checks_material_textures_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Meshes")).unwrap();
        std::fs::write(dir.join("Meshes/chair.glb"), b"").unwrap();
        std::fs::create_dir_all(dir.join("Materials")).unwrap();
        let brick = crate::material::MaterialAsset { texture: Some("Textures/brick.png".into()), ..default() };
        std::fs::write(dir.join("Materials/Brick.material.ron"), brick.to_text()).unwrap();
        std::fs::write(dir.join("Materials/Broken.material.ron"), b"(colour: 3)").unwrap();
        let mut chair = model("Chair", "Meshes/chair.glb", Vec3::ZERO);
        chair.materials.insert("Seat".into(), "Materials/Brick.material.ron".into());
        chair.materials.insert("Legs".into(), "Materials/Brick.material.ron".into());
        let found = check_level(&level(vec![chair.clone()]), &ActorRegistry::default(), &dir);
        assert_eq!(
            lines(&found),
            ["Error: \"Chair\" shows Materials/Brick.material.ron, whose texture Textures/brick.png isn't in the game's assets: it shows that material's colour alone"]
        );
        assert_eq!(found[0].object.as_deref(), Some("Chair"));
        // Its texture there: nothing to say, and the texture is a file the level uses (a
        // failure reading it is the level's).
        std::fs::create_dir_all(dir.join("Textures")).unwrap();
        std::fs::write(dir.join("Textures/brick.png"), b"not a picture").unwrap();
        let (found, used) = check_level_and_files(&level(vec![chair.clone()]), &ActorRegistry::default(), &dir);
        assert!(found.is_empty(), "{:?}", lines(&found));
        assert!(used.contains("Textures/brick.png") && used.contains("Materials/Brick.material.ron"));
        chair.materials.insert("Seat".into(), "Materials/Broken.material.ron".into());
        let found = check_level(&level(vec![chair]), &ActorRegistry::default(), &dir);
        assert_eq!(found.len(), 1);
        assert!(lines(&found)[0].starts_with("Error: \"Chair\" shows Materials/Broken.material.ron in its slot \"Seat\", which can't be read ("), "{:?}", lines(&found));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A material of blocks a slot shows: its blocks' textures there, nothing wrong in them.
    #[test]
    fn material_blocks_have_their_textures_and_no_mistakes() {
        use crate::material::graph::{BlockKind, MaterialGraph};
        let dir = std::env::temp_dir().join(format!("nos_level_checks_material_blocks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Materials")).unwrap();
        std::fs::create_dir_all(dir.join("Meshes")).unwrap();
        std::fs::write(dir.join("Meshes/chair.glb"), b"").unwrap();
        let blocks = MaterialGraph::from_settings([1.0; 4], Some("Textures/static.png".into()), [1.0; 2], [0.0; 2], false);
        let screen = crate::material::MaterialAsset { graph: Some(blocks), ..default() };
        std::fs::write(dir.join("Materials/Screen.material.ron"), screen.to_text()).unwrap();
        let mut tv = model("TV", "Meshes/chair.glb", Vec3::ZERO);
        tv.materials.insert("Screen".into(), "Materials/Screen.material.ron".into());
        assert_eq!(
            lines(&check_level(&level(vec![tv.clone()]), &ActorRegistry::default(), &dir)),
            ["Error: \"TV\" shows Materials/Screen.material.ron, whose blocks read Textures/static.png, which isn't in the game's assets: they read white there"]
        );
        let mut wrong = screen.clone();
        let blocks = wrong.graph.as_mut().unwrap();
        let uv = blocks.add(BlockKind::Uv { tiling: [1.0; 2] }, [0.0; 2]);
        blocks.join(uv, 0, 0, 2);
        std::fs::write(dir.join("Materials/Screen.material.ron"), wrong.to_text()).unwrap();
        std::fs::create_dir_all(dir.join("Textures")).unwrap();
        std::fs::write(dir.join("Textures/static.png"), b"").unwrap();
        assert_eq!(
            lines(&check_level(&level(vec![tv]), &ActorRegistry::default(), &dir)),
            ["Error: \"TV\" shows Materials/Screen.material.ron, whose blocks have a mistake (Its See-through takes a number, not a UV (two numbers)): it's drawn without them, from its settings alone"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An instance a slot shows: its parent there and not round in a loop, the texture it
    /// shows (its parent's) there.
    #[test]
    fn material_instances_have_their_parents() {
        use crate::material::MaterialAsset;
        let dir = std::env::temp_dir().join(format!("nos_level_checks_material_parents_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Materials")).unwrap();
        std::fs::write(dir.join("Meshes.glb"), b"").unwrap();
        let write = |name: &str, material: MaterialAsset| std::fs::write(dir.join("Materials").join(name), material.to_text()).unwrap();
        write("Brick.material.ron", MaterialAsset { texture: Some("Textures/brick.png".into()), ..default() });
        write("Brick Red.material.ron", MaterialAsset::instance_of("Materials/Brick.material.ron"));
        write("Orphan.material.ron", MaterialAsset::instance_of("Materials/Gone.material.ron"));
        write("A.material.ron", MaterialAsset::instance_of("Materials/B.material.ron"));
        write("B.material.ron", MaterialAsset::instance_of("Materials/A.material.ron"));
        let mut chair = model("Chair", "Meshes.glb", Vec3::ZERO);
        chair.materials.insert("Seat".into(), "Materials/Brick Red.material.ron".into());
        chair.materials.insert("Legs".into(), "Materials/Orphan.material.ron".into());
        chair.materials.insert("Back".into(), "Materials/A.material.ron".into());
        let (found, used) = check_level_and_files(&level(vec![chair]), &ActorRegistry::default(), &dir);
        let plain = "it shows a plain white material, as a new one is";
        assert_eq!(
            lines(&found),
            [
                format!("Error: \"Chair\" shows Materials/A.material.ron, whose parents go round in a loop (Materials/A.material.ron → Materials/B.material.ron → Materials/A.material.ron): {plain}"),
                format!("Error: \"Chair\" shows Materials/Orphan.material.ron, whose parent Materials/Gone.material.ron isn't in the game's assets, isn't a material's file or can't be read: {plain}"),
                "Error: \"Chair\" shows Materials/Brick Red.material.ron, whose texture Textures/brick.png isn't in the game's assets: it shows that material's colour alone".to_owned(),
            ]
        );
        assert!(used.contains("Materials/Brick.material.ron"), "a parent is a file the level uses");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_of_objects_that_are_gone_or_twice() {
        let mut tv = LevelObjectData::new("TV", Transform::IDENTITY, ObjectKind::Tv { video: None, camera: Some("Hall Camera".into()) });
        tv.attach = Some(LevelAttach::to("Stand"));
        let glow = crate::level::ObjectComponentData::new("Collision Volume", "Glow").unwrap();
        tv.components = vec![glow.clone(), glow];
        let calls = vec![EventCall { object: ObjectRef::named("Door"), event: "open".into() }, EventCall { object: ObjectRef::named("Light"), event: "turn_on".into() }];
        let player = crate::anim::sequence::PlacedSequence { sequence: String::new(), play_on_start: false, looping: false, when_finished: calls };
        let sequence = LevelObjectData::new("Intro", Transform::from_xyz(1.0, 0.0, 0.0), ObjectKind::SequencePlayer(player));
        let lights = [2.0, 3.0].map(|x| LevelObjectData::new("Light", Transform::from_xyz(x, 0.0, 0.0), ObjectKind::Empty));
        let mut objects = vec![tv, sequence];
        objects.extend(lights);
        let found = check_level(&level(objects), &ActorRegistry::default(), &assets());
        assert_eq!(
            lines(&found),
            [
                "Error: \"TV\" shows the camera \"Hall Camera\", which isn't in the level",
                "Error: \"Intro\" calls \"open\" When Finished, but names \"Door\", which isn't in the level",
                "Warning: \"TV\" has more than one component called \"Glow\": game code finds only the first",
                "Warning: \"TV\" is attached to \"Stand\", which isn't in the level: it stays where it is",
                "Warning: \"Intro\" is a Sequence Player with no sequence chosen",
                "Warning: \"Intro\" calls \"turn_on\" When Finished, but names \"Light\", and 2 objects are called that: the first is used",
            ]
        );
    }

    #[derive(Component, Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Keypad {
        door: ObjectRef,
        when_right: EventCall,
        beep: String,
    }

    impl Actor for Keypad {
        const TICKS: bool = false;
        fn fields(f: &mut Fields) {
            f.field("beep").asset(AssetKind::Sound);
        }
    }

    fn classes() -> ActorRegistry {
        let mut app = crate::testing::test_app(60.0);
        app.add_actor::<Keypad>();
        app.world_mut().remove_resource::<ActorRegistry>().unwrap()
    }

    #[test]
    fn classes_their_files_and_the_objects_they_name() {
        let mut keypad = ActorData::new("Keypad");
        keypad.set("door", "\"Front Door\"").unwrap();
        keypad.set("when_right", "{\"object\": \"Chair\", \"event\": \"open\"}").unwrap();
        keypad.set("beep", "\"Sounds/beep.wav\"").unwrap();
        keypad.set("code", "1234").unwrap();
        let pad = model("Pad", "Meshes/chair.glb", Vec3::Y).with_actor(keypad);
        let ghost = model("Ghost", "Meshes/chair.glb", Vec3::X).with_actor(ActorData::new("Ghost"));
        let mut tidy = level(vec![pad, ghost, model("Chair", "Meshes/chair.glb", Vec3::ZERO)]);
        tidy.game.hud_class = Some("Hud".into());
        let found = check_level(&tidy, &classes(), &assets());
        assert_eq!(
            lines(&found),
            [
                "Error: \"Pad\" its Beep uses Sounds/beep.wav, which isn't in the game's assets",
                "Error: \"Pad\" its Door names \"Front Door\", which isn't in the level",
                "Error: \"Ghost\" has the class \"Ghost\", which the game doesn't have (not built yet, or renamed)",
                "Error: Level Settings > Game's HUD Class is \"Hud\", which the game doesn't have (not built yet, or renamed)",
                "Info: \"Pad\" keeps a value for \"code\", which its class Keypad doesn't have: it's left out",
            ]
        );
    }

    #[test]
    fn places_out_of_the_world_below_it_and_twice() {
        let floor = model("Floor", "Meshes/chair.glb", Vec3::ZERO).with_static();
        let far = model("Far", "Meshes/chair.glb", Vec3::new(20_000.0, 0.0, 0.0));
        let fallen = model("Fallen", "Meshes/chair.glb", Vec3::new(0.0, -150.0, 0.0));
        let twice = model("Chair 2", "Meshes/chair.glb", Vec3::new(1.0, 0.0, 0.0));
        let once = model("Chair", "Meshes/chair.glb", Vec3::new(1.0, 0.0, 0.0));
        let other = model("Crate", "Meshes/crate.glb", Vec3::new(1.0, 0.0, 0.0));
        let mut tagged = model("Chair 3", "Meshes/chair.glb", Vec3::new(1.0, 0.0, 0.0));
        tagged.tags = vec!["Sit".into()];
        let mut broken = model("Broken", "Meshes/chair.glb", Vec3::ZERO);
        broken.transform.translation[1] = f32::NAN;
        let found = check_level(&level(vec![floor, far, fallen, once, twice, other, tagged, broken]), &ActorRegistry::default(), &assets());
        let found: Vec<String> = lines(&found).into_iter().filter(|l| !l.contains("crate.glb")).collect();
        assert_eq!(
            found,
            [
                "Error: \"Broken\" has a place, turn or scale that isn't a number",
                "Warning: \"Far\" is 20.0 km from the level's middle: beyond 10 km it shakes as it moves",
                "Warning: \"Fallen\" is 150 m below the lowest Static object: fallen out of the level?",
                "Warning: \"Chair 2\" is in the same place as \"Chair\", and the same: placed twice?",
            ]
        );
    }

    #[test]
    fn below_the_kill_height_only_what_falls() {
        let player = LevelObjectData::new("Player", Transform::from_xyz(0.0, -12.0, 0.0), ObjectKind::Player);
        let ground = model("Ground", "Meshes/chair.glb", Vec3::new(0.0, -12.0, 0.0)).with_static();
        let mut low = level(vec![player, ground]);
        low.world.kill_height = Some(-10.0);
        let found = check_level(&low, &ActorRegistry::default(), &assets());
        assert_eq!(lines(&found), ["Warning: \"Player\" is below the level's Kill Height (-10 m): it's out of the level as play starts"]);
    }

    #[test]
    fn a_second_sun_and_a_sound_with_no_file() {
        let mut objects = crate::level::default_world_light();
        let mut second = objects.iter().find(|o| matches!(o.kind, ObjectKind::DirectionalLight(_))).unwrap().clone();
        second.name = "Moon".into();
        second.transform.translation = [5.0, 5.0, 5.0];
        objects.push(second);
        objects.push(LevelObjectData::new("Hum", Transform::IDENTITY, ObjectKind::Sound(SoundSource::default())));
        let found = check_level(&level(objects), &ActorRegistry::default(), &assets());
        let found = lines(&found);
        assert!(found.iter().any(|l| l.starts_with("Warning: \"Moon\" is another Directional Light: only the first shown counts")), "{found:#?}");
        assert!(found.contains(&"Warning: \"Hum\" is a Sound with no file chosen: it plays nothing".to_owned()), "{found:#?}");
    }

    #[test]
    fn a_line_knows_which_of_the_objects_of_one_name_it_is() {
        let mut lamp = model("Lamp", "Meshes/lamp.glb", Vec3::X);
        lamp.attach = Some(LevelAttach::to("Lamp"));
        let objects = vec![model("Lamp", "Meshes/chair.glb", Vec3::ZERO), lamp, model("Lamp", "Meshes/chair.glb", Vec3::ZERO)];
        let found = check_level(&level(objects), &ActorRegistry::default(), &assets());
        let at: Vec<_> = found.iter().map(|p| (p.object_at, p.line())).collect();
        assert_eq!(
            at,
            [
                (Some(1), "\"Lamp\" uses Meshes/lamp.glb, which isn't in the game's assets".to_owned()),
                (Some(1), "\"Lamp\" is attached to itself: it stays where it is".to_owned()),
                (Some(2), "\"Lamp\" is in the same place as \"Lamp\", and the same: placed twice?".to_owned()),
            ]
        );
        let (_, used) = check_level_and_files(&level(vec![model("Lamp", "Meshes/lamp.glb", Vec3::X), model("Chair", "Meshes/chair.glb", Vec3::ZERO)]), &ActorRegistry::default(), &assets());
        assert_eq!(used.into_iter().collect::<Vec<_>>(), ["Meshes/chair.glb"], "only those there");
    }

    #[test]
    fn only_files_the_level_uses_that_cant_be_read_are_its() {
        let mut app = App::new();
        app.init_resource::<CurrentLevel>().init_resource::<LevelProblems>().add_event::<UntypedAssetLoadFailedEvent>();
        app.add_systems(Update, keep_reported_problems);
        app.update();
        let fail = |path: &str| UntypedAssetLoadFailedEvent {
            id: Handle::<Image>::default().id().untyped(),
            path: bevy::asset::AssetPath::from(path.to_owned()),
            error: bevy::asset::AssetLoadError::AssetMetaReadError,
        };
        app.world_mut().resource_mut::<LevelProblems>().used_files = ["Meshes/chair.glb".to_owned()].into();
        app.world_mut().send_event(fail("Meshes/chair.glb"));
        app.world_mut().send_event(fail("Thumbs/preview.png"));
        app.world_mut().send_event(fail("Meshes/stool.glb"));
        app.update();
        let assets = |app: &App| app.world().resource::<LevelProblems>().reported.iter().map(|p| p.asset.clone().unwrap()).collect::<Vec<_>>();
        assert_eq!(assets(&app), ["Meshes/chair.glb"]);
        // A check that finds the level uses the stool too.
        let mut problems = app.world_mut().resource_mut::<LevelProblems>();
        problems.used_files.insert("Meshes/stool.glb".into());
        problems.checks += 1;
        app.update();
        assert_eq!(assets(&app), ["Meshes/chair.glb", "Meshes/stool.glb"]);
        assert_eq!(app.world().resource::<LevelProblems>().reported[0].line(), "Meshes/chair.glb couldn't be read: Encountered an error while reading asset metadata bytes");
    }

    #[test]
    fn the_engines_warnings_about_the_level_are_kept_until_another_opens() {
        let mut app = App::new();
        app.init_resource::<CurrentLevel>().init_resource::<LevelProblems>().init_resource::<OutputLog>();
        app.add_systems(Update, keep_reported_problems);
        app.world_mut().resource_mut::<OutputLog>().push(0.0, LogLevel::Warning, "bake", "before it opened");
        app.update();
        let mut log = app.world_mut().resource_mut::<OutputLog>();
        log.push(0.0, LogLevel::Error, "bake", "Baking the lighting failed");
        log.push(0.0, LogLevel::Warning, "sound", "not the level's");
        log.push(0.0, LogLevel::Info, "nav", "only said");
        log.push(0.0, LogLevel::Warning, "nav", "Couldn't build the level's navigation mesh");
        app.update();
        let reported = &app.world().resource::<LevelProblems>().reported;
        let said: Vec<_> = reported.iter().map(|p| (p.severity, p.source, p.text.as_str())).collect();
        assert_eq!(
            said,
            [
                (Severity::Error, ProblemSource::Bake, "Baking the lighting failed"),
                (Severity::Warning, ProblemSource::Navigation, "Couldn't build the level's navigation mesh")
            ]
        );
        app.world_mut().resource_mut::<CurrentLevel>().generation += 1;
        app.update();
        assert!(app.world().resource::<LevelProblems>().reported.is_empty(), "another level");
    }

    #[test]
    fn checking_the_open_level_keeps_what_it_found() {
        let mut app = crate::testing::test_app_with(60.0, crate::level::LevelPlugin);
        app.init_resource::<crate::bake::BakeCountdown>();
        let mut broken = level(vec![model("Lamp", "Meshes/not_there.glb", Vec3::ZERO)]);
        broken.name = "Broken".into();
        app.world_mut().send_event(crate::level::LevelCommand::Replace(broken));
        app.update();
        check_open_level(app.world_mut());
        let problems = app.world().resource::<LevelProblems>();
        assert_eq!((problems.checks, problems.checked_level.as_str(), problems.count(Severity::Error)), (1, "Broken", 1));
        assert_eq!(problems.checked[0].line(), "\"Lamp\" uses Meshes/not_there.glb, which isn't in the game's assets");
    }
}
