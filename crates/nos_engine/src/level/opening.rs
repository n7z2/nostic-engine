//! A level opened by game code while playing (Unreal: `UGameplayStatics::OpenLevel`), and
//! play waiting for a level's files before it begins (Unreal: `BeginPlay` once the map is
//! loaded).
//!
//! - **Play begins once the level's files are read** ([`LevelLoading`]): its models, the
//!   material files its objects show (with their parents and block groups) and those
//!   materials' textures. Until then its objects' classes don't begin, so `on_begin` can
//!   read a material's values; nothing of the level moves. Objects kept across levels
//!   ([`KeptAcrossLevels`]) go on meanwhile: a loading screen is one, shown while
//!   `world.is_loading_level()`. A file that never comes is waited for
//!   [`MAX_LOADING_SECONDS`] at most.
//! - **Another level opened** ([`LevelToLoad`], `world.load_level`): at the start of the
//!   next frame every object of the level ends (`on_end`) and goes, but those kept across
//!   levels; so do the screen's widgets but those made by a kept object, a pause, a
//!   sequence playing, the view through a camera and the input mode ([`LevelClosedInPlay`]).
//!   The new level's objects are made, its settings in place, and its play begins once
//!   its files are read. The game's flags, counts and values stay (`game`).
//! - **In the editor's Play** the editor's level isn't lost: its objects are only hidden
//!   (as `world.despawn` hides), the new level's are made as if spawned while playing, and
//!   Stop puts the editor's level back as it was before Play, its settings too
//!   ([`put_editors_level_back`]). A game on its own ([`crate::PlayingOnItsOwn`]) removes the
//!   old level's objects for good. Unreal: Play In Editor's world travels, the editor's
//!   stays as it was.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use bevy::{asset::UntypedAssetId, ecs::{entity_disabling::Disabled, schedule::ScheduleLabel}, prelude::*};

use super::{components::kind_of, level_name_from_path, InLevel, Level, LevelFolders, LevelObject, ObjectComponent, ObjectKind};
use crate::{
    actor::{game_classes::GameClasses, PlaySet, SpawnedInPlay, StopSet},
    anim::AnimatedModel,
    asset_root,
    material::{is_material_file, MaterialAsset, MaterialFiles, MaterialSlots},
    physics::{has_parts, NotParts},
    render::{NosEnvironment, NosMaterial},
    widget::element::{ElementOf, WidgetElement},
    EngineMode, PlayingOnItsOwn,
};

/// A level's files are waited for this long at most before play begins without them.
pub const MAX_LOADING_SECONDS: f32 = 10.0;

pub(crate) fn build(app: &mut App) {
    app.init_resource::<LevelLoading>()
        .init_resource::<LevelToLoad>()
        .init_schedule(LevelClosedInPlay)
        .add_systems(PreUpdate, open_asked_level.after(super::LevelCommandSet))
        .add_systems(Update, check_files_read.before(PlaySet::Begin))
        .add_systems(OnExit(EngineMode::Playing), put_editors_level_back.in_set(StopSet::Restore))
        // An ask left from a Play that stopped first, and what game code kept.
        .add_systems(OnExit(EngineMode::Playing), forget_asked_and_kept.in_set(StopSet::Cleanup));
}

/// Stop: nothing is kept across levels any more, and no level is asked for.
fn forget_asked_and_kept(mut commands: Commands, mut asked: ResMut<LevelToLoad>, kept: Query<Entity, With<KeptAcrossLevels>>) {
    asked.0 = None;
    for object in &kept {
        commands.entity(object).remove::<KeptAcrossLevels>();
    }
}

/// Whether the open level's files are still being read, so its play hasn't begun:
/// set as a level is put in place ([`super::replace_level`], another opened while
/// playing), over once its models, material files and textures are read
/// ([`check_files_read`]). Unreal: `IsAsyncLoading` while a map loads.
#[derive(Resource, Default, Debug)]
pub struct LevelLoading {
    loading: bool,
    /// Seconds it has waited.
    waited: f32,
    /// Files read of those it waits for, as last counted.
    read: usize,
    of: usize,
}

impl LevelLoading {
    /// The level's files are still being read: its objects haven't begun.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// How much of the level's files has been read, 0 to 1: 1 once it's loaded.
    pub fn progress(&self) -> f32 {
        match (self.loading, self.of) {
            (false, _) => 1.0,
            (true, 0) => 0.0,
            (true, of) => self.read as f32 / of as f32,
        }
    }

    /// How many of the level's files weren't read when play began: some if it
    /// stopped waiting after [`MAX_LOADING_SECONDS`], none once all were read.
    pub fn files_not_read(&self) -> usize {
        if self.loading { 0 } else { self.of.saturating_sub(self.read) }
    }

    /// Given up waiting with `read` of `of` files read (tests).
    #[cfg(test)]
    pub(crate) fn given_up(read: usize, of: usize) -> Self {
        Self { loading: false, waited: MAX_LOADING_SECONDS, read, of }
    }

    /// A level was put in place: its files are waited for.
    pub(crate) fn start(&mut self) {
        *self = Self { loading: true, ..default() };
    }
}

/// A run condition: no level's files are being waited for ([`LevelLoading`]).
pub fn level_loaded(loading: Option<Res<LevelLoading>>) -> bool {
    !loading.is_some_and(|l| l.loading)
}

/// On an object that stays when another level opens while playing
/// (`world.keep_across_levels`), with what's attached to it and the widgets it made on
/// the screen. Unity: `Object.DontDestroyOnLoad`; Unreal: what lives in the
/// `UGameInstance` (or the actors of `AGameModeBase::GetSeamlessTravelActorList`).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct KeptAcrossLevels;

/// The object whose class made something that isn't a level object: a screen widget
/// root (`widgets.create_on_screen`), a sound it played (`sound.play`...), a sequence's
/// sound (its Sequence Player). It stays when another level opens while playing if that
/// object is kept across levels, and goes with the old level otherwise. Unreal: a user
/// widget's owning player, a sound's owner.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MadeBy(pub Entity);

/// The level game code asked to open while playing (`world.load_level`): opened at the
/// start of the next frame. The last asked wins.
#[derive(Resource, Default, Debug)]
pub struct LevelToLoad(pub Option<PathBuf>);

/// Runs as another level opens while playing, after the old level's objects have
/// ended and before the new one's are made: each module puts back what belonged to the
/// old level (a pause, sequences playing, the view through a camera, the input mode).
/// Unreal: what a world's cleanup and a new player controller reset on `OpenLevel`.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LevelClosedInPlay;

/// The editor's level as it was before another opened while playing, for Stop.
#[derive(Resource)]
struct LevelBeforeOpening {
    environment: NosEnvironment,
    game: GameClasses,
    folders: LevelFolders,
    name: String,
    path: Option<PathBuf>,
    generation: u32,
}

/// The file of a level game code names: a path in `assets/` (`levels/Hall.level.ron`),
/// or a whole one; none if it isn't a level's file that's there.
pub fn level_file(path: &str) -> Option<PathBuf> {
    let path = path.trim();
    if !path.ends_with(super::LEVEL_EXTENSION) {
        return None;
    }
    let given = Path::new(path);
    let file = if given.is_absolute() { given.to_path_buf() } else { asset_root().join(given) };
    file.is_file().then_some(file)
}

/// The path of a level's file as game code names it: in `assets/` with `/`, else whole.
pub fn level_name_in_assets(file: &Path) -> String {
    let root = asset_root();
    let relative = file.strip_prefix(&root).unwrap_or(file);
    relative.to_string_lossy().replace('\\', "/")
}

fn open_asked_level(world: &mut World) {
    let Some(path) = world.resource_mut::<LevelToLoad>().0.take() else { return };
    // Only while playing: one asked for while editing (by a tool) is forgotten.
    if !world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing) {
        return;
    }
    match Level::load(&path) {
        Ok(level) => open_in_play(world, &level, &path),
        Err(e) => error!("world.load_level: can't open {}: {e}", path.display()),
    }
}

/// Whether `e` is kept across levels, or attached under one that is.
pub(crate) fn is_kept(world: &World, mut e: Entity) -> bool {
    loop {
        if world.get::<KeptAcrossLevels>(e).is_some() {
            return true;
        }
        match world.get::<ChildOf>(e) {
            Some(parent) => e = parent.parent(),
            None => return false,
        }
    }
}

/// Puts `level` (read from `path`) in place of the open one while playing, as
/// `world.load_level` does: see the module's notes.
pub(crate) fn open_in_play(world: &mut World, level: &Level, path: &Path) {
    let on_its_own = world.contains_resource::<PlayingOnItsOwn>();
    if !on_its_own && !world.contains_resource::<LevelBeforeOpening>() {
        let current = world.resource::<super::CurrentLevel>().clone();
        let mut environment = world.resource::<NosEnvironment>().clone();
        // What game code changed of the level's settings goes back first.
        if let Some(wind) = crate::actor::sky::wind_before_game(world) {
            environment.wind = wind;
        }
        let before = LevelBeforeOpening {
            environment,
            game: world.get_resource::<GameClasses>().cloned().unwrap_or_default(),
            folders: world.get_resource::<LevelFolders>().cloned().unwrap_or_default(),
            name: current.name,
            path: current.path,
            generation: current.generation,
        };
        world.insert_resource(before);
    }
    // The level's objects end, but those kept across levels. Those game code destroyed
    // (hidden until Stop) have ended; on its own they go now for good too.
    let mut objects = world.query_filtered::<(Entity, Has<Disabled>), InLevel>();
    let objects: Vec<(Entity, bool)> = objects.iter(world).collect();
    let going: Vec<Entity> = objects
        .iter()
        .filter(|(e, hidden)| !is_kept(world, *e) && (on_its_own || !hidden))
        .map(|(e, _)| *e)
        .collect();
    for (e, hidden) in &objects {
        if !hidden && going.contains(e) {
            crate::actor::end_object_classes(world, *e, None);
        }
    }
    for e in &going {
        match on_its_own {
            true => {
                if let Ok(entity) = world.get_entity_mut(*e) {
                    entity.despawn();
                }
            }
            false => crate::actor::hide_until_stop(world, *e),
        }
    }
    // The screen's widgets, but those of what stays.
    let mut roots = world.query_filtered::<(Entity, Option<&MadeBy>), (With<WidgetElement>, Without<ElementOf>)>();
    let roots: Vec<(Entity, Option<Entity>)> = roots.iter(world).map(|(e, by)| (e, by.map(|by| by.0))).collect();
    for (root, by) in roots {
        let stays = by.is_some_and(|by| world.get_entity(by).is_ok() && is_kept(world, by));
        if !stays {
            world.despawn(root);
        }
    }
    world.try_run_schedule(LevelClosedInPlay).ok();

    // The new level, as `replace_level` puts one in place.
    *world.resource_mut::<NosEnvironment>() = (&level.environment).into();
    world.insert_resource(level.world.cleaned());
    world.insert_resource(level.game.clone());
    world.remove_resource::<crate::actor::sky::BeforeGame>();
    world.insert_resource(LevelFolders(level.folders.clone()));
    for object in &level.objects {
        let made = super::spawn_object(world, object);
        world.entity_mut(made).insert(SpawnedInPlay);
    }
    crate::actor::attach_waiting(world);
    if let Some(mut countdown) = world.get_resource_mut::<crate::bake::BakeCountdown>() {
        countdown.0 = Some(3);
    }
    if let Some(mut build) = world.get_resource_mut::<crate::bake::LightingBuild>() {
        build.drop_bake();
    }
    if let Some(mut ready) = world.get_resource_mut::<crate::physics::CollisionReady>() {
        *ready = default();
    }
    let mut current = world.resource_mut::<super::CurrentLevel>();
    current.name = level_name_from_path(path);
    current.path = Some(path.to_path_buf());
    current.message = None;
    current.generation += 1;
    world.resource_mut::<LevelLoading>().start();
    info!("Opened {} while playing", path.display());
}

/// Stop after another level opened in the editor's Play: the editor's level's settings,
/// name and file are as they were before Play (its objects come back with Stop's
/// own restore).
fn put_editors_level_back(world: &mut World) {
    let Some(before) = world.remove_resource::<LevelBeforeOpening>() else { return };
    *world.resource_mut::<NosEnvironment>() = before.environment;
    world.insert_resource(before.game);
    world.insert_resource(before.folders);
    let mut current = world.resource_mut::<super::CurrentLevel>();
    (current.name, current.path, current.generation, current.message) = (before.name, before.path, before.generation, None);
    world.resource_mut::<LevelLoading>().loading = false;
    if let Some(mut countdown) = world.get_resource_mut::<crate::bake::BakeCountdown>() {
        countdown.0 = Some(3);
    }
}

/// Counts what the level's play waits for and ends the wait once it's all read.
#[allow(clippy::type_complexity)]
fn check_files_read(
    mut loading: ResMut<LevelLoading>,
    time: Res<Time<Real>>,
    server: Option<Res<AssetServer>>,
    objects: Query<(Option<&LevelObject>, Option<&ObjectComponent>, Option<&Children>, Option<&SceneRoot>, Option<&AnimatedModel>, Option<&MaterialSlots>), NotParts>,
    is_object: Query<(), NotParts>,
    mut material_files: Option<ResMut<MaterialFiles>>,
    files_read: Option<Res<Assets<MaterialAsset>>>,
    surfaces: Query<&MeshMaterial3d<NosMaterial>>,
    materials: Option<Res<Assets<NosMaterial>>>,
) {
    if !loading.loading {
        return;
    }
    let Some(server) = server else {
        loading.loading = false;
        return;
    };
    // A file that can't be read (or a part of one: a model's scene) is as good as read.
    let failed = |id: UntypedAssetId| {
        let failed_by_id = |id| server.get_load_state(id).is_some_and(|s| s.is_failed());
        let file = server.get_path(id).map(|path| path.without_label().into_owned());
        failed_by_id(id) || file.and_then(|file| server.get_path_id(&file)).is_some_and(failed_by_id)
    };
    let (mut read, mut of) = (0, 0);
    let mut files = HashSet::new();
    for (object, component, children, scene, animated, slots) in &objects {
        // A model with no file has nothing to wait for.
        let model = matches!(kind_of(object, component), Some(ObjectKind::Model { path, .. }) if !path.is_empty());
        if model {
            of += 1;
            // A model's meshes are its children, made once it's read.
            let there = has_parts(children, |e| is_object.contains(e))
                || scene.is_some_and(|s| failed(s.0.id().untyped()))
                || animated.is_some_and(|a| failed(a.gltf.id().untyped()));
            read += usize::from(there);
        }
        // (What isn't a material's file is said by the level's checks.)
        files.extend(slots.into_iter().flat_map(|slots| slots.0.values().filter(|path| is_material_file(path)).cloned()));
    }
    if let (Some(held), Some(files_read)) = (&mut material_files, &files_read) {
        for file in &files {
            of += 1;
            read += usize::from(held.is_read(file, files_read, &server));
        }
    }
    if let Some(materials) = &materials {
        let mut textures = HashSet::new();
        for surface in &surfaces {
            let Some(material) = materials.get(&surface.0) else { continue };
            let layers = material.layers.iter().flat_map(|l| l.textures.iter().chain([&l.mask]));
            textures.extend(layers.chain([&material.texture]).flatten().map(|t| t.id()));
        }
        for texture in textures {
            of += 1;
            read += usize::from(!server.get_load_state(texture).is_some_and(|s| s.is_loading()));
        }
    }
    (loading.read, loading.of) = (read, of);
    loading.waited += time.delta_secs();
    if read == of || loading.waited > MAX_LOADING_SECONDS {
        if read < of {
            warn!("{} of the level's {of} files still aren't read after {MAX_LOADING_SECONDS} s: play begins without them", of - read);
        }
        loading.loading = false;
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use ron::Value;
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields},
        bake::BakeCountdown,
        level::{replace_level, spawn_object, CurrentLevel, Level, LevelObjectData, Shape},
        look::LookPlugin,
        material::{MaterialSetting, MaterialValue, SHAPE_SLOT},
        saves::GameValues,
        testing::{run, solid, stop, test_app, test_app_of},
        widget::element::{ElementOf, WidgetElement},
        EngineMode, PlayingOnItsOwn,
    };

    /// An empty folder of its own for a test's files.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_opening_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// What happened, in order.
    #[derive(Resource, Default)]
    struct Said(Vec<String>);

    fn say(ctx: &mut ActorContext, text: String) {
        ctx.ecs.get_resource_or_init::<Said>().0.push(text);
    }

    /// Says what it reads of "Shape"'s material as it begins, and that it ticks and ends;
    /// with `keep`, it's kept across levels and makes a screen widget.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Reader {
        label: String,
        keep: bool,
    }

    impl Actor for Reader {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let shape = ctx.world().find("Shape");
            let rough = shape.map_or(-1.0, |shape| ctx.rendering().material_number(shape, "", "Rough"));
            say(ctx, format!("begin {} {rough}", self.label));
            ctx.widgets().create_on_screen(0);
            if self.keep {
                let me = ctx.me();
                ctx.world().keep_across_levels(me, true);
            }
        }
        fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
            if ctx.world().is_loading_level() {
                let label = format!("waits {}", self.label);
                if ctx.ecs.get_resource::<Said>().is_none_or(|said| !said.0.contains(&label)) {
                    say(ctx, label);
                }
            }
        }
        fn on_end(&mut self, ctx: &mut ActorContext) {
            say(ctx, format!("end {}", self.label));
        }
    }

    fn reader(label: &str, keep: bool) -> LevelObjectData {
        let mut actor = ActorData::new("Reader");
        actor.fields.insert("label".into(), Value::String(label.into()));
        actor.fields.insert("keep".into(), Value::Bool(keep));
        LevelObjectData::new(label, Transform::IDENTITY, ObjectKind::Empty).with_actor(actor)
    }

    /// A shape named "Shape" showing `material`.
    fn shape(material: &str) -> LevelObjectData {
        let mut shape = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        shape.name = "Shape".into();
        shape.materials.insert(SHAPE_SLOT.into(), material.into());
        shape
    }

    /// Says, as it begins, the surface type of what a ray straight down from 3 m finds.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    struct Feeler;

    impl Actor for Feeler {
        const TICKS: bool = false;
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let hit = ctx.physics().cast_ray(Vec3::Y * 3.0, Vec3::NEG_Y * 3.0, &[]);
            say(ctx, format!("feels {}", hit.map_or("nothing".into(), |hit| hit.surface)));
        }
    }

    fn app_in(folder: &Path) -> App {
        let assets = AssetPlugin { file_path: folder.to_string_lossy().into_owned(), watch_for_changes_override: Some(false), ..default() };
        let mut app = test_app_of(App::new(), assets, 60.0, LookPlugin);
        app.init_resource::<BakeCountdown>().init_resource::<CurrentLevel>().add_actor::<Reader>().add_actor::<Feeler>();
        app
    }

    fn said(app: &App) -> Vec<String> {
        app.world().get_resource::<Said>().map(|s| s.0.clone()).unwrap_or_default()
    }

    /// A level opened while playing begins with its colliders made of the physics materials
    /// of their material files, though those were still to be read as it opened: a ray in
    /// `on_begin` tells the surface.
    #[test]
    fn a_levels_colliders_are_made_of_their_physics_materials_as_its_play_begins() {
        let dir = folder("made_of");
        let oak = MaterialAsset { physics_material: Some("Physics/Wood.physmat.ron".into()), ..default() };
        std::fs::write(dir.join("Oak.material.ron"), oak.to_text()).unwrap();
        std::fs::create_dir_all(dir.join("Physics")).unwrap();
        std::fs::write(dir.join("Physics/Wood.physmat.ron"), "(surface: \"Wood\")").unwrap();
        let mut app = app_in(&dir);
        app.world_mut().resource_mut::<crate::actor::DataAssets>().read_from(&dir);
        run(&mut app, 0.05);
        let feeler = LevelObjectData::new("Feeler", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Feeler"));
        let level = Level { objects: vec![shape("Oak.material.ron"), feeler], ..Level::empty("Here") };
        replace_level(app.world_mut(), &level);
        for _ in 0..120 {
            if !said(&app).is_empty() {
                break;
            }
            app.update();
        }
        assert_eq!(said(&app), ["feels Wood"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A level's play begins once its files are read: `on_begin` reads the value an
    /// instance gives its parent's parameter, though both files were still to be read
    /// as the level opened, and its objects waited meanwhile.
    #[test]
    fn play_begins_once_the_levels_files_are_read() {
        let dir = folder("begins");
        let parent = MaterialAsset { roughness: 0.9, parameters: [(MaterialSetting::Roughness, "Rough".to_owned())].into(), ..default() };
        std::fs::write(dir.join("Parent.material.ron"), parent.to_text()).unwrap();
        let mut child = MaterialAsset::instance_of("Parent.material.ron");
        child.values.insert("Rough".into(), MaterialValue::Number(0.25));
        std::fs::write(dir.join("Child.material.ron"), child.to_text()).unwrap();
        let mut app = app_in(&dir);
        run(&mut app, 0.05);
        let level = Level { objects: vec![shape("Child.material.ron"), reader("Reader", false)], ..Level::empty("Here") };
        replace_level(app.world_mut(), &level);
        app.update();
        assert!(app.world().resource::<LevelLoading>().is_loading(), "its files are being read");
        assert!(said(&app).is_empty(), "nothing began before");
        for _ in 0..120 {
            if !said(&app).is_empty() {
                break;
            }
            app.update();
        }
        assert_eq!(said(&app), ["begin Reader 0.25"], "the instance's value, read in on_begin");
        assert_eq!(app.world().resource::<LevelLoading>().progress(), 1.0);

        // A file that isn't there doesn't hold play up either.
        let level = Level { objects: vec![shape("Gone.material.ron"), reader("Again", false)], ..Level::empty("There") };
        replace_level(app.world_mut(), &level);
        run(&mut app, 0.5);
        assert_eq!(said(&app).last().map(String::as_str), Some("begin Again 0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The screen's widget roots the class of `by` made.
    fn roots(app: &mut App, by: Entity) -> usize {
        let mut roots = app.world_mut().query_filtered::<&MadeBy, (With<WidgetElement>, Without<ElementOf>)>();
        roots.iter(app.world()).filter(|made| made.0 == by).count()
    }

    /// `world.load_level` in the editor's Play: the level's objects end and are hidden but
    /// one kept across levels (which goes on, its widget too), the new level's begin once
    /// read, the game's values stay; Stop puts the editor's level back as it was.
    #[test]
    fn another_level_opened_in_the_editors_play_goes_on_stop() {
        let dir = folder("editor");
        let next = dir.join("Next.level.ron");
        Level { objects: vec![reader("Next", false)], ..Level::empty("Next") }.save(&next).unwrap();
        let mut app = test_app(60.0);
        app.init_resource::<BakeCountdown>().init_resource::<CurrentLevel>().add_actor::<Reader>();
        app.world_mut().resource_mut::<CurrentLevel>().name = "First".into();
        let generation = app.world().resource::<CurrentLevel>().generation;
        let first = spawn_object(app.world_mut(), &reader("First", false));
        let kept = spawn_object(app.world_mut(), &reader("Kept", true));
        run(&mut app, 0.1);
        assert_eq!((roots(&mut app, first), roots(&mut app, kept)), (1, 1));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: first };
        ctx.game().set_number("battery", 0.5);
        ctx.world().set_paused(true);
        assert!(!ctx.world().load_level(&dir.join("Missing.level.ron").to_string_lossy()), "no such level");
        assert!(ctx.world().load_level(&next.to_string_lossy()));
        app.update();
        let now = said(&app);
        assert!(now.contains(&"end First".to_owned()) && !now.contains(&"end Kept".to_owned()), "{now:?}");
        assert!(app.world().get::<Disabled>(first).is_some(), "hidden until Stop");
        assert!(app.world().get::<Disabled>(kept).is_none());
        assert_eq!((roots(&mut app, first), roots(&mut app, kept)), (0, 1), "the kept one's widget stays, the other's goes");
        app.update();
        assert!(!crate::pause::frame_paused(app.world()), "the pause is over");
        run(&mut app, 0.2);
        let now = said(&app);
        assert!(now.contains(&"begin Next -1".to_owned()), "{now:?}");
        let current = app.world().resource::<CurrentLevel>();
        assert_eq!((current.name.as_str(), current.path.as_deref()), ("Next", Some(next.as_path())));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: kept };
        assert_eq!(ctx.world().level(), next.to_string_lossy().replace('\\', "/"));
        assert_eq!(ctx.game().number("battery"), 0.5, "the game's values stay");
        let next_reader = ctx.world().find("Next").expect("the new level's");

        stop(&mut app);
        assert!(app.world().get_entity(next_reader).is_err(), "the new level's objects go");
        assert!(app.world().get::<KeptAcrossLevels>(kept).is_none(), "kept only while playing");
        assert!(app.world().get::<Disabled>(first).is_none(), "the editor's are back");
        let current = app.world().resource::<CurrentLevel>();
        assert_eq!((current.name.as_str(), current.path.as_deref(), current.generation), ("First", None, generation));
        assert!(!app.world().resource::<LevelLoading>().is_loading());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// In a game on its own the old level's objects go for good; `world.quit` ends it
    /// there, and stops the editor's Play.
    #[test]
    fn a_game_on_its_own_removes_the_old_level_and_quits() {
        let dir = folder("own");
        let next = dir.join("Next.level.ron");
        Level { objects: vec![reader("Next", false)], ..Level::empty("Next") }.save(&next).unwrap();
        let mut app = test_app(60.0);
        app.init_resource::<BakeCountdown>().init_resource::<CurrentLevel>().add_actor::<Reader>().insert_resource(PlayingOnItsOwn);
        let first = spawn_object(app.world_mut(), &reader("First", false));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: first };
        assert!(ctx.world().load_level(&next.to_string_lossy()));
        run(&mut app, 0.2);
        assert!(app.world().get_entity(first).is_err(), "gone for good");
        assert!(said(&app).contains(&"begin Next -1".to_owned()));
        let next_reader = {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: first };
            ctx.world().find("Next").unwrap()
        };
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: next_reader };
        ctx.world().quit();
        assert_eq!(app.world().resource::<Events<AppExit>>().len(), 1, "the game ends");

        let mut editor = test_app(60.0);
        let someone = spawn_object(editor.world_mut(), &LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut editor, 0.05);
        let mut ctx = ActorContext { ecs: editor.world_mut(), entity: someone };
        ctx.world().quit();
        editor.update();
        assert_eq!(*editor.world().resource::<State<EngineMode>>().get(), EngineMode::Editing, "Play stops");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn values_and_kept_objects_read_back() {
        let mut app = test_app(60.0);
        let someone = spawn_object(app.world_mut(), &LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut app, 0.05);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: someone };
        assert_eq!(ctx.world().name_of(someone), "Someone");
        assert!(!ctx.world().is_kept_across_levels(someone));
        ctx.world().keep_across_levels(someone, true);
        assert!(ctx.world().is_kept_across_levels(someone));
        ctx.world().keep_across_levels(someone, false);
        assert!(!ctx.world().is_kept_across_levels(someone));
        assert!(!ctx.world().is_loading_level() && ctx.world().level_loading_progress() == 1.0);
        assert_eq!(ctx.world().level(), "", "not a file");
        ctx.game().set_number("battery", f32::NAN);
        ctx.game().set_text("carried", "Tape\nKey");
        assert_eq!((ctx.game().number("battery"), ctx.game().text("carried")), (0.0, "Tape\nKey".to_owned()));
        ctx.game().clear();
        assert_eq!(*app.world().resource::<GameValues>(), GameValues::default());
    }

    /// Plays a looping sound everywhere as it begins; with `keep`, it's kept across levels.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Singer {
        keep: bool,
    }

    impl Actor for Singer {
        const TICKS: bool = false;
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let sound = crate::sound::SoundSource { sound: "song.wav".into(), looping: true, ..default() };
            ctx.sound().play_with(sound, crate::sound::SoundPlace::Everywhere);
            if self.keep {
                let me = ctx.me();
                ctx.world().keep_across_levels(me, true);
            }
        }
    }

    fn singer(name: &str, keep: bool) -> LevelObjectData {
        let mut actor = ActorData::new("Singer");
        actor.fields.insert("keep".into(), Value::Bool(keep));
        LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(actor)
    }

    #[derive(Component)]
    struct KeepLoaded(#[allow(dead_code)] Handle<crate::sound::SoundFile>);

    /// `song.wav`: a silent second, read already.
    fn song(app: &mut App) {
        use kira::{
            sound::static_sound::{StaticSoundData, StaticSoundSettings},
            Frame,
        };
        let data = StaticSoundData { sample_rate: 1000, frames: vec![Frame::ZERO; 1000].into(), settings: StaticSoundSettings::default(), slice: None };
        let handle: Handle<crate::sound::SoundFile> = app.world().resource::<AssetServer>().load("song.wav");
        let file = crate::sound::SoundFile::from(crate::sound::SoundData::Decoded(data));
        app.world_mut().resource_mut::<Assets<crate::sound::SoundFile>>().insert(&handle, file);
        app.world_mut().spawn(KeepLoaded(handle));
    }

    fn voices(app: &mut App) -> usize {
        let mut voices = app.world_mut().query::<&crate::sound::Voice>();
        voices.iter(app.world()).count()
    }

    /// The old level's sounds fade out as another is loaded, but what a kept object
    /// plays goes on; loaded again, there's one song more and the old one goes.
    #[test]
    fn the_old_levels_sounds_stop_but_a_kept_objects_go_on() {
        let dir = folder("sounds");
        let next = dir.join("Next.level.ron");
        Level { objects: vec![singer("Next Singer", false)], ..Level::empty("Next") }.save(&next).unwrap();
        let mut app = test_app(60.0);
        app.init_resource::<BakeCountdown>().init_resource::<CurrentLevel>().add_actor::<Singer>();
        song(&mut app);
        let here = spawn_object(app.world_mut(), &singer("Singer", false));
        spawn_object(app.world_mut(), &singer("Band", true));
        run(&mut app, 0.1);
        assert_eq!(voices(&mut app), 2);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: here };
        assert!(ctx.world().load_level(&next.to_string_lossy()));
        run(&mut app, 1.0);
        assert_eq!(voices(&mut app), 2, "the kept Band's song and the new level's");
        let mut playing = app.world_mut().query::<(&crate::sound::Voice, &MadeBy)>();
        let makers: Vec<String> = playing.iter(app.world()).map(|(_, by)| app.world().get::<Name>(by.0).unwrap().to_string()).collect();
        assert!(makers.contains(&"Band".to_owned()) && makers.contains(&"Next Singer".to_owned()), "{makers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model whose file isn't there, with a material in a slot, doesn't hold play up;
    /// nor does a slot naming what isn't a material, or a model with no file.
    #[test]
    fn a_missing_model_with_a_slot_material_doesnt_hold_play_up() {
        let dir = folder("missing_model");
        std::fs::write(dir.join("Red.material.ron"), MaterialAsset::default().to_text()).unwrap();
        let mut app = app_in(&dir);
        run(&mut app, 0.05);
        let mut model = LevelObjectData::new("Gone", Transform::IDENTITY, ObjectKind::Model { path: "Gone.glb".into(), animated: false, autoplay: None });
        model.materials.insert("Body".into(), "Red.material.ron".into());
        model.materials.insert("Lid".into(), "Textures/lid.png".into());
        let empty = LevelObjectData::new("No File", Transform::IDENTITY, ObjectKind::Model { path: String::new(), animated: false, autoplay: None });
        let level = Level { objects: vec![model, empty, reader("Reader", false)], ..Level::empty("Here") };
        replace_level(app.world_mut(), &level);
        run(&mut app, 1.0);
        assert_eq!(said(&app).first().map(String::as_str), Some("begin Reader -1"), "begun within a second");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On its own, objects game code destroyed earlier (hidden until a Stop that never
    /// comes) go for good with their level too; a kept object attached to one that goes
    /// was let go of, so it stays.
    #[test]
    fn on_its_own_destroyed_objects_go_with_their_level_and_kept_ones_are_let_go_of() {
        let dir = folder("own_destroyed");
        let next = dir.join("Next.level.ron");
        Level { objects: vec![], ..Level::empty("Next") }.save(&next).unwrap();
        let mut app = test_app(60.0);
        app.init_resource::<BakeCountdown>().init_resource::<CurrentLevel>().insert_resource(PlayingOnItsOwn);
        let empty = |name: &str| LevelObjectData::new(name, Transform::from_xyz(1.0, 0.0, 0.0), ObjectKind::Empty);
        let shelf = spawn_object(app.world_mut(), &empty("Shelf"));
        let mut lamp = empty("Lamp");
        lamp.attach = Some(crate::level::LevelAttach::to("Shelf"));
        let lamp = spawn_object(app.world_mut(), &lamp);
        let broken = spawn_object(app.world_mut(), &empty("Broken"));
        run(&mut app, 0.1);
        assert!(app.world().get::<ChildOf>(lamp).is_some(), "attached");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: shelf };
        ctx.world().despawn(broken);
        ctx.world().keep_across_levels(lamp, true);
        assert!(ctx.world().load_level(&next.to_string_lossy()));
        run(&mut app, 0.2);
        assert!(app.world().get_entity(broken).is_err(), "destroyed earlier: gone now");
        assert!(app.world().get_entity(shelf).is_err());
        assert!(app.world().get_entity(lamp).is_ok() && app.world().get::<ChildOf>(lamp).is_none(), "kept, let go of");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A level asked for while editing isn't loaded at the next Play.
    #[test]
    fn a_level_asked_for_while_editing_is_forgotten() {
        let dir = folder("editing");
        let next = dir.join("Next.level.ron");
        Level { objects: vec![], ..Level::empty("Next") }.save(&next).unwrap();
        let mut app = test_app(60.0);
        app.init_resource::<BakeCountdown>().init_resource::<CurrentLevel>();
        stop(&mut app);
        app.world_mut().resource_mut::<LevelToLoad>().0 = Some(next.clone());
        app.update();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.1);
        assert_eq!(app.world().resource::<CurrentLevel>().path, None, "still the level that was open");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
