//! Particle systems opened in the editor: the **Particle System** tab, with the open ones
//! in a strip at its top. (Unreal: the Niagara editor, its preview viewport, the system's
//! emitters and their settings.)
//!
//! - On the left its **Emitters**, in the order they're drawn (the last on top), each with
//!   its On box: **+ Emitter** adds one from a starting point (Smoke, Sparks...); the
//!   chosen one is renamed (F2, or a double click), duplicated (Ctrl+D), deleted (Delete)
//!   or moved up and down with the buttons under the list. Under them its **Parameters**,
//!   the numbers and colours the level and game code set on what plays it (Unreal: the
//!   Niagara editor's Parameters panel, User Exposed): **+ Parameter** adds a Number or a
//!   Colour, each row its name (renamed as typed, its bindings following), its default and
//!   a bin.
//! - In the middle a preview playing it as it's edited (`nos_engine::widget::look` with a
//!   [`ParticlesLook`]) over a floor, turned, moved and zoomed with the mouse as in the
//!   Model tab: Restart, Loop, the seconds it's played and the particles out.
//! - On the right the chosen emitter's settings in sections, as Properties' (Emitter,
//!   Timing, Spawn, Movement, Collision, Look), its size, colour and speed over a
//!   particle's life as lists of keys (**Over Life**), the other emitters or particle
//!   systems it starts where its particles are born, die or hit the level (**Starts**;
//!   renaming an emitter renames it there too), and which parameter, if any, each of its
//!   Rate, Burst, Life, Size, Speed and Colour is multiplied by (**Bindings**, a dropdown
//!   each; Unreal: a module input linked to a User parameter). The preview plays the
//!   parameters' defaults.
//! - A change shows at once, in the preview and wherever the level plays it
//!   (`particles::play_edited`), and is written to its file once it's let go of, as the
//!   Animation States tab's, the preview then starting again; Undo and Redo are its own
//!   while it has the keys. What won't
//!   work as it seems is said at the top. A file changed outside is read again.
//! - Nothing is drawn for one that isn't shown.

use std::{path::Path, time::SystemTime};

use bevy::{ecs::world::CommandQueue, prelude::*};
use bevy_egui::{egui, EguiUserTextures};
use nos_engine::{
    level::write_safely,
    particles::{
        system::{color_at, number_at},
        ColorKey, Emitter, EmitterSetting, EmitterStart, LifeKey, ParameterBinding, ParameterValue, ParticleEvent, ParticleSystem, Particles, ParticlesLook, SimulateOn, UserParameter,
        PARTICLE_SYSTEM_EXTENSION,
    },
    widget::{
        look::{LookedAt, ModelLook},
        ModelView,
    },
};

use crate::{
    asset_picker::Library,
    colour_picker::{self, Owner},
    content::{after_move, copy_name, is_fixed, join, shown_name, ContentKind},
    details::{self, Files, Panel},
    details_view::DetailsViewOptions,
    layout::EditorTab,
    menu::MenuCommand,
    property_menu,
    references::is_in,
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::{assets_root, EditorHidden, EditorState},
};

/// How many undo steps each keeps.
const STEPS: usize = 200;

/// How often the open ones' files are looked at, in seconds.
const LOOK_EVERY: f64 = 1.0;

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "particle system";

/// How wide the emitters' list and the settings are at first.
const LIST: f32 = 250.0;
const SIDE: f32 = 380.0;

/// How tall the Parameters under the emitters are at first.
const PARAMETERS: f32 = 170.0;

/// How wide a parameter's default is in its row, at most, and its bin.
const PARAMETER_VALUE: f32 = 64.0;
const PARAMETER_BIN: f32 = 18.0;

/// How far the mouse may move in a click, in points.
const CLICK: f32 = 5.0;

/// The ids of the chosen emitter's two colour rows' pickers (`--properties-colour`).
const COLOURS: [&str; 2] = ["emitter_first", "emitter_last"];

/// What it was, to go back (or on) to, and what that undoes.
#[derive(Clone)]
struct Step {
    label: String,
    system: ParticleSystem,
}

/// What the mouse drags in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Press(f32),
    Orbit,
    Pan,
}

/// A particle system open in the tab.
struct OpenSystem {
    /// Its path in `assets/`.
    path: String,
    now: ParticleSystem,
    /// As its file was when it was last read or written.
    saved: ParticleSystem,
    /// What the engine was last told it is (`particles::play_edited`).
    played: ParticleSystem,
    /// Its file when it was last read or written, and when it was last looked at.
    stamp: Option<SystemTime>,
    looked: f64,
    /// Why its file can't be read now (what's shown is as it was).
    unreadable: Option<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// As it was before the change being dragged or typed.
    held: Option<ParticleSystem>,
    /// What draws its preview: a [`ModelView`] with a [`ModelLook`].
    look: Entity,
    picture: Option<(Handle<Image>, egui::TextureId)>,
    /// The camera is where it is at first.
    framed: bool,
    drag: Option<Drag>,
    /// The emitter chosen in the list, and the one being renamed there with its name so far.
    emitter: Option<usize>,
    renaming: Option<(usize, String)>,
    /// A name being typed in the chosen emitter's Name row: the name that emitter had as
    /// typing began, and what's typed so far. It becomes the emitter's once typing ends,
    /// another emitter is chosen or the tab is left ([`OpenSystem::commit_naming`]); found
    /// by that name, so it never lands on another emitter if the list changes meanwhile.
    naming: Option<(String, String)>,
    /// A parameter's name being typed in its row, as `naming` (the name it had, what's
    /// typed): it becomes its name once typing ends ([`OpenSystem::commit_parameter_naming`]).
    parameter_naming: Option<(String, String)>,
    looping: bool,
    restarts: u32,
    /// Counted up each time its emitters may have changed places (added, deleted, moved,
    /// renamed, undone, read again), and how many it had then: a colour picker open on
    /// an emitter's row is for that list only (`colour_owner`), so it ends, keeping its
    /// colour, before it could land on another emitter now in that place.
    listing: (u32, usize),
    /// What won't work in the particle systems its starts play
    /// (`ParticleSystem::problems_playing`), for the files they name and when it was last
    /// worked out: again when they change, and now and then as those files may.
    playing_problems: (Vec<String>, f64, Vec<String>),
}

/// The particle systems open in the editor.
#[derive(Default)]
pub struct OpenSystems {
    open: Vec<OpenSystem>,
    /// The one shown, of `open`.
    shown: usize,
    search: String,
    /// The tab was clicked last: Undo, Redo, Delete, Ctrl+D and F2 are its own.
    focused: bool,
}

impl OpenSystems {
    fn shown(&self) -> Option<&OpenSystem> {
        self.open.get(self.shown)
    }

    /// The particle system the keys are for, while the tab has them.
    pub fn with_keys(&self) -> Option<&str> {
        self.shown().filter(|_| self.focused).map(|one| one.path.as_str())
    }

    /// The emitter chosen, while the tab has the keys: Delete, Duplicate and Rename are for it.
    pub fn emitter_with_keys(&self) -> Option<usize> {
        self.shown().filter(|_| self.focused).and_then(|one| one.emitter.filter(|nth| *nth < one.now.emitters.len()))
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// What Undo and Redo would take back or do again, while the tab has the keys.
    pub fn steps(&self) -> (Option<String>, Option<String>) {
        let Some(one) = self.shown().filter(|_| self.focused) else { return default() };
        (one.undo.last().map(|step| step.label.clone()), one.redo.last().map(|step| step.label.clone()))
    }
}

/// Makes a particle system in `folder` with one emitter of smoke, so its preview shows
/// something from the start (Unreal's new Niagara System from an emitter). Gives its path.
pub(crate) fn new_asset(root: &Path, folder: &str) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    let first = join(folder, &format!("New Particle System.{PARTICLE_SYSTEM_EXTENSION}"));
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { copy_name(&first, taken) } else { first };
    let system = ParticleSystem { emitters: vec![Emitter { name: "Smoke".into(), ..default() }], ..default() };
    write_safely(&root.join(&path), &system.to_text()).map_err(|why| format!("Can't create {why}"))?;
    Ok(path)
}

/// The tab isn't drawn: nothing is drawn for it. What was typed counts.
pub fn not_drawn(world: &mut World) {
    let_go(world, &assets_root());
    let open = &mut world.resource_mut::<EditorState>().into_inner().particle_systems;
    open.focused = false;
    open.open.iter_mut().for_each(|one| one.drag = None);
    let looks: Vec<Entity> = open.open.iter().map(|one| one.look).collect();
    rest(world, &looks);
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
}

/// Writes what was changed and isn't written yet.
fn let_go(world: &mut World, root: &Path) {
    let state = &mut *world.resource_mut::<EditorState>();
    for one in &mut state.particle_systems.open {
        one.commit_naming();
        one.commit_parameter_naming();
        if let Err(why) = one.finish(root) {
            state.toasts.fail(why);
        }
    }
}

/// These aren't seen: nothing is drawn or played for them.
fn rest(world: &mut World, looks: &[Entity]) {
    for look in looks {
        if let Some(mut look) = world.get_mut::<ModelLook>(*look).filter(|look| look.size != UVec2::ZERO) {
            look.size = UVec2::ZERO;
        }
    }
}

/// Opens the particle system at `path` in `assets/` in the tab, or shows it if it's open.
/// One that can't be read isn't, and says why.
pub fn open(world: &mut World, path: &str) {
    open_in(world, &assets_root(), path);
}

/// Where the preview's camera is at first: a little above, a few metres off.
fn first_view(look: &mut ModelLook) {
    (look.around, look.above, look.target, look.distance) = (30.0, 12.0, Vec3::new(0.0, 0.5, 0.0), 4.5);
}

pub(crate) fn open_in(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    if !world.resource::<EditorState>().particle_systems.open.iter().any(|one| one.path == path) {
        let read = std::fs::read_to_string(root.join(path)).map_err(|e| e.to_string()).and_then(|text| ParticleSystem::from_text(&text));
        let system = match read {
            Ok(system) => system,
            Err(why) => {
                world.resource_mut::<EditorState>().toasts.fail(format!("{path} can't be read: {why}"));
                return;
            }
        };
        let mut look = ModelLook {
            background: theme::bevy_colour(theme::BG_THUMB),
            accent: theme::bevy_colour(theme::ACCENT),
            particles: Some(ParticlesLook { system: path.to_owned(), looping: true, ..default() }),
            ..default()
        };
        first_view(&mut look);
        let look = world.spawn((Name::new("Particle System Tab"), EditorHidden, ModelView::default(), look)).id();
        let one = OpenSystem {
            path: path.to_owned(),
            saved: system.clone(),
            played: system.clone(),
            emitter: (!system.emitters.is_empty()).then_some(0),
            now: system,
            stamp: stamp_of(root, path),
            looked: f64::NEG_INFINITY,
            unreadable: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held: None,
            look,
            picture: None,
            framed: true,
            drag: None,
            renaming: None,
            naming: None,
            parameter_naming: None,
            playing_problems: (Vec::new(), f64::NEG_INFINITY, Vec::new()),
            looping: true,
            restarts: 0,
            listing: (0, 0),
        };
        world.resource_mut::<EditorState>().particle_systems.open.push(one);
    }
    let state = &mut *world.resource_mut::<EditorState>();
    state.particle_systems.shown = state.particle_systems.open.iter().position(|one| one.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.particle_systems.focused = true;
    state.open_tab = Some(EditorTab::ParticleSystem);
}

fn close(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    let open = &mut world.resource_mut::<EditorState>().into_inner().particle_systems;
    let Some(at) = open.open.iter().position(|one| one.path == path) else { return };
    let one = open.open.remove(at);
    if open.shown > at || open.shown == open.open.len() {
        open.shown = open.shown.saturating_sub(1);
    }
    if let (Some((image, _)), Some(mut textures)) = (one.picture, world.get_resource_mut::<EguiUserTextures>()) {
        textures.remove_image(&image);
    }
    world.despawn(one.look);
}

/// After a file or folder was moved or renamed in Assets: their own paths, and the
/// pictures their emitters show and the particle systems their starts play (their files
/// were corrected on the disk).
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let root = assets_root();
    for one in &mut world.resource_mut::<EditorState>().particle_systems.open {
        if let Some(path) = after_move(&one.path, from, to) {
            one.path = path;
            one.stamp = stamp_of(&root, &one.path);
        }
        for system in [&mut one.now, &mut one.saved, &mut one.played] {
            let files = system.emitters.iter_mut().flat_map(|emitter| emitter.particles.texture.as_mut().into_iter().chain(emitter.starts.iter_mut().filter_map(|start| start.system.as_mut())));
            for file in files {
                if let Some(moved) = after_move(file, from, to) {
                    *file = moved;
                }
            }
        }
        // Worked out again.
        one.playing_problems.1 = f64::NEG_INFINITY;
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let open = &world.resource::<EditorState>().particle_systems;
    let gone: Vec<String> = open.open.iter().map(|one| one.path.clone()).filter(|one| is_in(one, path)).collect();
    let root = assets_root();
    for one in gone {
        // Nothing is written for it any more.
        if let Some(open) = world.resource_mut::<EditorState>().particle_systems.open.iter_mut().find(|open| open.path == one) {
            (open.held, open.naming, open.parameter_naming) = (None, None, None);
        }
        close(world, &root, &one);
    }
}

/// Undo or Redo of the one shown, while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    undo_or_redo_in(world, &assets_root(), redo);
}

pub(crate) fn undo_or_redo_in(world: &mut World, root: &Path, redo: bool) {
    let state = &mut *world.resource_mut::<EditorState>();
    let open = &mut state.particle_systems;
    if !open.focused {
        return;
    }
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown).filter(|one| one.held.is_none()) else { return };
    let (from, to) = if redo { (&mut one.redo, &mut one.undo) } else { (&mut one.undo, &mut one.redo) };
    let Some(step) = from.pop() else { return };
    // A name being typed is given up: it was typed for what's undone.
    (one.naming, one.parameter_naming) = (None, None);
    to.push(Step { label: step.label, system: std::mem::replace(&mut one.now, step.system) });
    one.keep_chosen();
    one.relisted();
    if let Err(why) = one.write(root) {
        state.toasts.fail(why);
    }
}

/// Delete, Duplicate and Rename (Delete, Ctrl+D, F2) of the chosen emitter, while the tab
/// has the keys, as the Scene's do to objects.
pub fn act_on_emitter(world: &mut World, command: MenuCommand) {
    let open = &mut world.resource_mut::<EditorState>().into_inner().particle_systems;
    if !open.focused {
        return;
    }
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown) else { return };
    let Some(nth) = one.emitter.filter(|nth| *nth < one.now.emitters.len()) else { return };
    let before = one.now.clone();
    match command {
        MenuCommand::Delete => one.delete(nth),
        MenuCommand::Duplicate => one.duplicate(nth),
        MenuCommand::Rename => one.renaming = Some((nth, one.now.emitters[nth].name.clone())),
        _ => {}
    }
    if one.now != before {
        one.held.get_or_insert(before);
    }
}

/// For screenshots: the emitter chosen in its list, by name (`--particles-choose "Smoke"`),
/// and what's typed in its settings' search box (`--particles-search "life"`).
pub fn set_up(world: &mut World, choose: Option<&str>, search: Option<&str>) {
    let open = &mut world.resource_mut::<EditorState>().into_inner().particle_systems;
    if let Some(search) = search {
        open.search = search.to_owned();
    }
    let Some(one) = open.open.get_mut(open.shown) else { return };
    if let Some(name) = choose {
        one.emitter = one.now.emitters.iter().position(|emitter| emitter.name == name);
    }
}

/// When its file was last changed.
fn stamp_of(root: &Path, path: &str) -> Option<SystemTime> {
    std::fs::metadata(root.join(path)).and_then(|meta| meta.modified()).ok()
}

/// A name no other emitter of `system` has: `wanted`, else with a number after it.
fn free_name(system: &ParticleSystem, wanted: &str) -> String {
    let taken = |name: &str| system.emitters.iter().any(|emitter| emitter.name == name);
    (1..).map(|nth| if nth == 1 { wanted.to_owned() } else { format!("{wanted} {nth}") }).find(|name| !taken(name)).unwrap_or_default()
}

/// A name no other parameter of `system` has, as [`free_name`].
fn free_parameter_name(system: &ParticleSystem, wanted: &str) -> String {
    let taken = |name: &str| system.parameters.iter().any(|parameter| parameter.name == name);
    (1..).map(|nth| if nth == 1 { wanted.to_owned() } else { format!("{wanted} {nth}") }).find(|name| !taken(name)).unwrap_or_default()
}

impl OpenSystem {
    /// Writes it to its file, and keeps that as what was written. The preview starts
    /// again, to show the change from its start (as Niagara's resets).
    fn write(&mut self, root: &Path) -> Result<(), String> {
        write_safely(&root.join(&self.path), &self.now.to_text()).map_err(|why| format!("Can't write {why}"))?;
        (self.saved, self.stamp, self.unreadable) = (self.now.clone(), stamp_of(root, &self.path), None);
        self.restarts += 1;
        Ok(())
    }

    /// A change being dragged or typed is over: it's an undo step, written.
    fn finish(&mut self, root: &Path) -> Result<(), String> {
        let Some(before) = self.held.take() else { return Ok(()) };
        if before == self.now {
            return Ok(());
        }
        let label = what_changed(&before, &self.now).to_owned();
        self.undo.push(Step { label, system: before });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.write(root)
    }

    /// Its file is looked at now and then: one changed outside is read again, an undo
    /// step. One that can't be read is said, and not written over until it's changed here.
    fn follow(&mut self, root: &Path, time: f64) {
        if time - self.looked < LOOK_EVERY || self.held.is_some() {
            return;
        }
        self.looked = time;
        let stamp = stamp_of(root, &self.path);
        if stamp == self.stamp || stamp.is_none() {
            return;
        }
        self.stamp = stamp;
        let read = std::fs::read_to_string(root.join(&self.path)).map_err(|e| e.to_string()).and_then(|text| ParticleSystem::from_text(&text));
        match read {
            Ok(system) if system != self.now => {
                self.undo.push(Step { label: "Read Again".into(), system: std::mem::replace(&mut self.now, system.clone()) });
                self.relisted();
                self.redo.clear();
                (self.saved, self.unreadable) = (system, None);
                self.keep_chosen();
                self.restarts += 1;
            }
            Ok(_) => self.unreadable = None,
            Err(why) => self.unreadable = Some(why),
        }
    }

    /// The emitter chosen is one it has (the last, if it has fewer now).
    fn keep_chosen(&mut self) {
        let count = self.now.emitters.len();
        self.emitter = match self.emitter {
            _ if count == 0 => None,
            Some(nth) => Some(nth.min(count - 1)),
            None => None,
        };
        if self.renaming.as_ref().is_some_and(|(nth, _)| *nth >= count) {
            self.renaming = None;
        }
    }

    fn delete(&mut self, nth: usize) {
        self.now.emitters.remove(nth);
        self.renaming = None;
        self.keep_chosen();
        self.relisted();
    }

    /// Its emitters may have changed places: see `listing`.
    fn relisted(&mut self) {
        self.listing = (self.listing.0 + 1, self.now.emitters.len());
    }

    /// As [`relisted`](Self::relisted), if it has another number of emitters than when
    /// last listed (whatever changed them).
    fn keep_listed(&mut self) {
        if self.listing.1 != self.now.emitters.len() {
            self.relisted();
        }
    }

    /// Renames the `nth` emitter `wanted` (trimmed), or with a number after it if another
    /// has that name: names stay unique, as starts find their emitter by name. What
    /// started it by its old name starts it by the new one (unless another still has the
    /// old, in a file written by hand). Nothing for an empty name or its own.
    fn rename(&mut self, nth: usize, wanted: &str) {
        let wanted = wanted.trim();
        let Some(old) = self.now.emitters.get(nth).map(|emitter| emitter.name.clone()) else { return };
        if wanted.is_empty() || wanted == old {
            return;
        }
        let name = free_name(&self.now, wanted);
        if name == old {
            return;
        }
        self.now.emitters[nth].name.clone_from(&name);
        if !self.now.emitters.iter().any(|emitter| emitter.name == old) {
            self.now.rename_starts(&old, &name);
        }
        self.relisted();
    }

    /// The name being typed in the Name row ([`naming`](Self::naming)) becomes its
    /// emitter's ([`rename`](Self::rename)), a change to be written as others are; nothing
    /// if that emitter has gone or been renamed meanwhile.
    fn commit_naming(&mut self) {
        let Some((was, typed)) = self.naming.take() else { return };
        let Some(nth) = self.now.emitters.iter().position(|emitter| emitter.name == was) else { return };
        let before = self.now.clone();
        self.rename(nth, &typed);
        if self.now != before {
            self.held.get_or_insert(before);
        }
    }

    /// Renames the `nth` parameter `wanted` (trimmed), or with a number after it if another
    /// has that name, as [`rename`](Self::rename) does an emitter: what's bound to it by
    /// its old name is bound to it by the new one (unless another still has the old).
    fn rename_parameter(&mut self, nth: usize, wanted: &str) {
        let wanted = wanted.trim();
        let Some(old) = self.now.parameters.get(nth).map(|parameter| parameter.name.clone()) else { return };
        if wanted.is_empty() || wanted == old {
            return;
        }
        let name = free_parameter_name(&self.now, wanted);
        if name == old {
            return;
        }
        self.now.parameters[nth].name.clone_from(&name);
        if !self.now.parameters.iter().any(|parameter| parameter.name == old) {
            self.now.rename_parameter(&old, &name);
        }
        self.relisted();
    }

    /// The name being typed in a parameter's row ([`parameter_naming`](Self::parameter_naming))
    /// becomes its name, as [`commit_naming`](Self::commit_naming) does an emitter's.
    fn commit_parameter_naming(&mut self) {
        let Some((was, typed)) = self.parameter_naming.take() else { return };
        let Some(nth) = self.now.parameters.iter().position(|parameter| parameter.name == was) else { return };
        let before = self.now.clone();
        self.rename_parameter(nth, &typed);
        if self.now != before {
            self.held.get_or_insert(before);
        }
    }

    /// Deletes the `nth` parameter, and what's bound to it (unless another still has its
    /// name): one undo step brings both back.
    fn delete_parameter(&mut self, nth: usize) {
        let gone = self.now.parameters.remove(nth);
        if !self.now.parameters.iter().any(|parameter| parameter.name == gone.name) {
            self.now.emitters.iter_mut().for_each(|emitter| emitter.bindings.retain(|binding| binding.parameter != gone.name));
        }
        self.relisted();
    }

    /// A copy of it after it, chosen, called as it is with a number.
    fn duplicate(&mut self, nth: usize) {
        let mut copy = self.now.emitters[nth].clone();
        copy.name = free_name(&self.now, &copy.name);
        self.now.emitters.insert(nth + 1, copy);
        self.emitter = Some(nth + 1);
        self.relisted();
    }

    /// Takes over its picture.
    fn follow_look(&mut self, world: &mut World) {
        let Some(at) = world.get::<LookedAt>(self.look).cloned() else { return };
        if self.picture.as_ref().map(|(image, _)| image) != at.picture.as_ref() {
            let Some(mut textures) = world.get_resource_mut::<EguiUserTextures>() else { return };
            if let Some((old, _)) = self.picture.take() {
                textures.remove_image(&old);
            }
            self.picture = at.picture.map(|image| (image.clone(), textures.add_image(image)));
        }
    }
}

/// What Undo of a change from `before` to `after` says it takes back.
fn what_changed(before: &ParticleSystem, after: &ParticleSystem) -> &'static str {
    let (had, has) = (&before.parameters, &after.parameters);
    if had != has {
        let names = |list: &[UserParameter]| list.iter().map(|parameter| parameter.name.clone()).collect::<Vec<_>>();
        return match () {
            _ if has.len() > had.len() => "Add Parameter",
            _ if has.len() < had.len() => "Delete Parameter",
            _ if names(had) != names(has) => "Rename Parameter",
            _ => "Change Parameter Default",
        };
    }
    let (was, is) = (&before.emitters, &after.emitters);
    let names = |list: &[Emitter]| list.iter().map(|emitter| emitter.name.clone()).collect::<Vec<_>>();
    let sorted = |list: &[Emitter]| {
        let mut names = names(list);
        names.sort();
        names
    };
    match () {
        _ if is.len() > was.len() => "Add Emitter",
        _ if is.len() < was.len() => "Delete Emitter",
        _ if names(was) != names(is) && sorted(was) == sorted(is) => "Move Emitter",
        _ if names(was) != names(is) => "Rename Emitter",
        _ if was.iter().zip(is).any(|(a, b)| a.on != b.on) => "Turn Emitter On or Off",
        _ if was.iter().zip(is).any(|(a, b)| a.bindings != b.bindings) => "Change Binding",
        _ => "Change Emitter Settings",
    }
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// What the tab's own buttons do, after it's drawn.
enum Act {
    Show(usize),
    Close(String),
    Reveal,
}

/// The Particle System tab.
pub fn particle_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

pub(crate) fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut open = std::mem::take(&mut world.resource_mut::<EditorState>().particle_systems);
    crate::data_assets::take_focus(ui, &mut open.focused);
    let (mut act, mut queue, mut failed) = (None, CommandQueue::default(), None);
    if open.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No particle system is open.\nDouble-click one in Assets, or make one with + New there."));
    } else {
        act = strip(ui, &open);
        let shown = open.shown;
        let others: Vec<Entity> = open.open.iter().enumerate().filter(|(nth, _)| *nth != shown).map(|(_, one)| one.look).collect();
        rest(world, &others);
        let focused = open.focused;
        let one = &mut open.open[shown];
        one.follow(root, ui.input(|i| i.time));
        one.follow_look(world);
        let before = one.now.clone();
        act = bar(ui, one, world).or(act);
        notices(ui, one, root);
        let list = egui::SidePanel::left("particle_emitters").default_width(LIST).width_range(160.0..=400.0);
        let naming_parameter = list
            .frame(egui::Frame::NONE.inner_margin(egui::Margin { right: 8, ..egui::Margin::ZERO }))
            .show_inside(ui, |ui| {
                // Its parameters under its emitters, the line between them dragged.
                let under = egui::TopBottomPanel::bottom("particle_parameters").resizable(true).default_height(PARAMETERS).height_range(70.0..=600.0);
                let typing = under.frame(egui::Frame::NONE.inner_margin(egui::Margin { top: 6, ..egui::Margin::ZERO })).show_inside(ui, |ui| parameters(ui, one)).inner;
                emitters(ui, one);
                typing
            })
            .inner;
        let side = egui::SidePanel::right("particle_side").default_width(SIDE).width_range(260.0..=640.0);
        one.keep_listed();
        let typing = side.frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO })).show_inside(ui, |ui| rows(ui, one, &mut open.search, world, &mut queue)).inner;
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| one.draw(ui, world, focused));
        // Typing in the Name row has ended (Enter, a click elsewhere, another emitter chosen).
        if !typing {
            one.commit_naming();
        }
        if !naming_parameter {
            one.commit_parameter_naming();
        }
        if one.now != before {
            one.held.get_or_insert(before);
        }
        one.keep_chosen();
        // Seen at once wherever it plays, before it's written.
        if one.played != one.now {
            nos_engine::particles::play_edited(world, &one.path, &one.now);
            one.played.clone_from(&one.now);
        }
        // Once it's let go of.
        let busy = crate::import_settings::is_dragging_in(ui) || crate::import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        if !busy {
            failed = one.finish(root).err();
        }
        one.show(world);
    }
    let path = open.shown().map(|one| one.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().particle_systems = open;
    queue.apply(world);
    if let Some(why) = failed {
        world.resource_mut::<EditorState>().toasts.fail(why);
    }
    match act {
        Some(Act::Show(at)) => {
            let_go(world, root);
            world.resource_mut::<EditorState>().particle_systems.shown = at;
        }
        Some(Act::Close(path)) => close(world, root, &path),
        Some(Act::Reveal) => world.resource_mut::<EditorState>().content.reveal(&path),
        None => {}
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// The open ones, the shown one lit.
fn strip(ui: &mut egui::Ui, open: &OpenSystems) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in open.open.iter().enumerate() {
            let kind = ContentKind::ParticleSystem;
            let name = format!("{}  {}", kind.icon(), shown_name(&one.path, Some(kind)));
            let chip = theme::toggle(ui, at == open.shown, name, &one.path);
            if chip.clicked() {
                act = Some(Act::Show(at));
            }
            if chip.middle_clicked() {
                act = Some(Act::Close(one.path.clone()));
            }
        }
    });
    act
}

/// What can be done with it: close, find it, start it again, loop it, see it from the
/// first place.
fn bar(ui: &mut egui::Ui, one: &mut OpenSystem, world: &World) -> Option<Act> {
    let mut act = None;
    let said = world.get::<ModelLook>(one.look).and_then(|look| look.particles.clone()).unwrap_or_default();
    theme::panel_bar(ui, |ui| {
        if theme::icon_button(ui, icons::X, "Close").clicked() {
            act = Some(Act::Close(one.path.clone()));
        }
        if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
            act = Some(Act::Reveal);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if theme::toggle(ui, false, egui::RichText::new(icons::SKIP_BACK).size(15.0), "Restart: from its start again, what's out cleared away").clicked() {
                one.restarts += 1;
            }
            let hint = "Loop: from its start again once it's done";
            if theme::toggle(ui, one.looping, egui::RichText::new(icons::REPEAT).size(15.0), hint).clicked() {
                one.looping ^= true;
            }
            let whole = shortcuts::with_keys(ui.ctx(), "Back to where the camera was at first", Key::FocusSelected);
            if theme::toggle(ui, false, egui::RichText::new(icons::CORNERS_OUT).size(15.0), &whole).clicked() {
                one.framed = false;
            }
            ui.separator();
            let plural = if said.out == 1 { "" } else { "s" };
            ui.label(egui::RichText::new(format!("{:.2} s  ·  {} particle{plural}", said.time, said.out)).size(11.5).color(theme::TEXT))
                .on_hover_text("Seconds since it started, and the particles out now, all its emitters'");
            ui.separator();
            ui.add(egui::Label::new(egui::RichText::new(&one.path).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// What's to be known of it first: its file can't be read now, and what won't work, in
/// it and in the particle systems it plays (their files read from `root`).
fn notices(ui: &mut egui::Ui, one: &mut OpenSystem, root: &Path) {
    let warn = |ui: &mut egui::Ui, text: String| drop(ui.add(egui::Label::new(egui::RichText::new(format!("{}  {text}", icons::WARNING)).color(theme::WARNING)).wrap()));
    if let Some(why) = &one.unreadable {
        warn(ui, format!("Its file can't be read now: {why}. Shown as it was; a change here writes over it"));
    }
    let (played, time): (Vec<String>, f64) = (one.now.systems_played().into_iter().map(str::to_owned).collect(), ui.input(|i| i.time));
    let (was, when, _) = &one.playing_problems;
    if played != *was || time - when >= LOOK_EVERY {
        let mut read = |file: &str| std::fs::read_to_string(root.join(file)).ok().and_then(|text| ParticleSystem::from_text(&text).ok());
        let problems = one.now.problems_playing(&one.path, &mut read);
        one.playing_problems = (played, time, problems);
    }
    for mut problem in one.now.problems().into_iter().chain(one.playing_problems.2.iter().cloned()) {
        if let Some(first) = problem.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        warn(ui, problem);
    }
}

/// An emitter of `system` said short: what it gives off, or what starts it.
fn emitter_note(emitter: &Emitter, system: &ParticleSystem) -> String {
    let p = &emitter.particles;
    let rate = (p.rate > 0.0).then(|| format!("{} /s", crate::number_field::shown(f64::from(p.rate), 0..=1)));
    let burst = (p.burst > 0).then(|| format!("burst {}", p.burst));
    let gives: Vec<String> = rate.into_iter().chain(burst).collect();
    let starting = |other: &&Emitter| other.starts.iter().any(|start| start.system.is_none() && start.emitter == emitter.name);
    let started_by: Vec<&str> = system.emitters.iter().filter(starting).map(|other| other.name.as_str()).collect();
    match (emitter.on, gives.is_empty()) {
        (false, _) => "off".into(),
        (true, true) if !started_by.is_empty() => format!("started by {}", started_by.join(", ")),
        (true, true) => "nothing".into(),
        (true, false) => gives.join(" + "),
    }
}

/// `note`, if there's room for it beside the whole `name` in a row of the list (the name
/// comes first); else nothing, the note then said on hover.
fn note_beside<'a>(ui: &egui::Ui, name: &str, note: &'a str) -> &'a str {
    let width = |text: &str, size: f32| ui.fonts(|f| f.layout_no_wrap(text.to_owned(), egui::FontId::proportional(size), egui::Color32::WHITE).size().x);
    // As `theme::Row` lays it out: icon and margins on the left, the On box on the right.
    let room = ui.available_width() - 42.0 - 6.0 - theme::SWITCH_WIDTH - 6.0;
    if width(name, 13.0) + width(note, 11.0) <= room {
        note
    } else {
        ""
    }
}

/// A small icon button under the list.
fn small(ui: &mut egui::Ui, icon: &str, hint: &str, enabled: bool) -> bool {
    let button = egui::Button::new(egui::RichText::new(icon).size(14.0)).frame(false);
    ui.add_enabled(enabled, button).on_hover_text(hint).on_disabled_hover_text(hint).clicked()
}

/// Its emitters, in the order they're drawn: chosen with a click, renamed with a double
/// click (or F2), turned on and off with the box at their right; + Emitter and the chosen
/// one's buttons under them.
fn emitters(ui: &mut egui::Ui, one: &mut OpenSystem) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("EMITTERS").font(theme::bold(11.0)).color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let added = ui.menu_button(format!("{}  Emitter", icons::PLUS), |ui| {
                theme::menu_style(ui.style_mut());
                ui.set_min_width(150.0);
                for (name, preset) in details::PARTICLE_PRESETS {
                    if theme::menu_row(ui, icons::SPARKLE, name, "", true).clicked() {
                        let emitter = Emitter { name: free_name(&one.now, name), particles: preset(), ..default() };
                        one.now.emitters.push(emitter);
                        one.emitter = Some(one.now.emitters.len() - 1);
                        one.relisted();
                        ui.close_menu();
                    }
                }
            });
            added.response.on_hover_text("Another emitter, drawn over the others, from a starting point");
        });
    });
    ui.add_space(2.0);
    let mut toggled = None;
    egui::ScrollArea::vertical().id_salt("emitters").max_height((ui.available_height() - 34.0).max(60.0)).auto_shrink([false, true]).show(ui, |ui| {
        for nth in 0..one.now.emitters.len() {
            if let Some((at, name)) = one.renaming.as_mut().filter(|(at, _)| *at == nth) {
                let edit = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                if !edit.has_focus() && !edit.lost_focus() {
                    edit.request_focus();
                }
                let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                if escape {
                    one.renaming = None;
                } else if enter || edit.lost_focus() {
                    let (at, name) = (*at, name.clone());
                    one.rename(at, &name);
                    one.renaming = None;
                }
                continue;
            }
            let emitter = &one.now.emitters[nth];
            let (chosen, note) = (one.emitter == Some(nth), emitter_note(emitter, &one.now));
            let shown = note_beside(ui, &emitter.name, &note);
            let row = theme::Row { depth: 0, open: None, icon: icons::SPARKLE, color: theme::kind::EFFECT, text: &emitter.name, note: shown, selected: chosen, faded: !emitter.on, room: theme::SWITCH_WIDTH };
            let (response, _) = row.show(ui, ui.id().with(("emitter", nth)));
            let response = if shown.is_empty() { response.on_hover_text(&note) } else { response };
            let (icon, hint) = if emitter.on { (icons::CHECK_SQUARE, "On: click to turn it off (it's kept, giving off nothing)") } else { (icons::SQUARE, "Off: click to turn it on") };
            if theme::row_switch(ui, response.rect, 0, icon, true, hint) {
                toggled = Some(nth);
            } else if response.double_clicked() {
                one.renaming = Some((nth, emitter.name.clone()));
            } else if response.clicked() {
                one.emitter = Some(nth);
            }
        }
        if one.now.emitters.is_empty() {
            ui.weak("None yet: + Emitter adds one.");
        }
    });
    if let Some(nth) = toggled {
        one.now.emitters[nth].on ^= true;
    }
    let chosen = one.emitter.filter(|nth| *nth < one.now.emitters.len());
    let count = one.now.emitters.len();
    ui.separator();
    ui.horizontal(|ui| {
        let keys = |command: Key, hint: &str| shortcuts::with_keys(ui.ctx(), hint, command);
        let rename = keys(Key::Menu(MenuCommand::Rename), "Rename the chosen emitter");
        let (duplicate, delete) = (keys(Key::Menu(MenuCommand::Duplicate), "Duplicate the chosen emitter"), keys(Key::Menu(MenuCommand::Delete), "Delete the chosen emitter"));
        if small(ui, icons::ARROW_UP, "Move Up: drawn under the one above it", chosen.is_some_and(|nth| nth > 0)) {
            if let Some(nth) = chosen {
                one.now.emitters.swap(nth, nth - 1);
                one.emitter = Some(nth - 1);
                one.relisted();
            }
        }
        if small(ui, icons::ARROW_DOWN, "Move Down: drawn over the one below it", chosen.is_some_and(|nth| nth + 1 < count)) {
            if let Some(nth) = chosen {
                one.now.emitters.swap(nth, nth + 1);
                one.emitter = Some(nth + 1);
                one.relisted();
            }
        }
        if small(ui, icons::PENCIL_SIMPLE, &rename, chosen.is_some()) {
            one.renaming = chosen.map(|nth| (nth, one.now.emitters[nth].name.clone()));
        }
        if small(ui, icons::COPY, &duplicate, chosen.is_some()) {
            if let Some(nth) = chosen {
                one.duplicate(nth);
            }
        }
        if small(ui, icons::TRASH, &delete, chosen.is_some()) {
            if let Some(nth) = chosen {
                one.delete(nth);
            }
        }
    });
}

/// The chosen emitter's settings, in sections. Gives whether a name is being typed in its
/// Name row.
fn rows(ui: &mut egui::Ui, one: &mut OpenSystem, search: &mut String, world: &mut World, queue: &mut CommandQueue) -> bool {
    let Some(nth) = one.emitter.filter(|nth| *nth < one.now.emitters.len()) else {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("Choose an emitter on the left to see its settings."));
        return false;
    };
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    // Thumbnails are drawn while the world is only read.
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);
    let mut commands = Commands::new(queue, world);
    let names: Vec<String> = one.now.emitters.iter().map(|emitter| emitter.name.clone()).collect();
    let declared = one.now.parameters.clone();
    let emitter = &mut one.now.emitters[nth];
    let (naming, mut typing) = (&mut one.naming, false);
    // Each emitter's rows their own, as are their sections' folds and colour pickers.
    let owner = Owner::Asset(colour_owner(&one.path, one.listing.0, nth));
    colour_picker::owned_by(ui, owner, |ui| {
        ui.push_id((one.path.as_str(), nth), |ui| {
            details::settings(ui, PANEL, search, &mut options, &files, &mut |panel: &mut Panel| {
                settings(panel, emitter, (&names, &declared), naming, &mut typing, &mut commands);
                false
            })
        })
    });
    drop(files);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
    typing
}

/// Whose colour picker one opened on `nth` emitter of `path` is, while its list is as
/// it was at `listing` (`OpenSystem::listing`): closed, keeping its colour, once another
/// file or emitter is shown or the emitters may have changed places.
fn colour_owner(path: &str, listing: u32, nth: usize) -> egui::Id {
    egui::Id::new((PANEL, path, listing, nth))
}

/// An emitter's sections: as Properties' Particles rows, in groups, its keys over life,
/// what it starts in the others (`names`: the system's emitters) and the parameters its
/// settings are bound to (`declared`: the system's). A name typed in its Name row is kept
/// in `naming` ([`OpenSystem::naming`]), `typing` saying whether its box still has the
/// keys.
fn settings(panel: &mut Panel, emitter: &mut Emitter, (names, declared): (&[String], &[UserParameter]), naming: &mut Option<(String, String)>, typing: &mut bool, commands: &mut Commands) {
    panel.section("Emitter", "emitter name on enabled simulate on processor graphics card gpu", |ui, _| {
        details::grid(ui, "emitter rows", |ui| {
            ui.label("Name").on_hover_text("What it's called in the system, given a number if another has it; F2 or a double click on the list renames it too");
            *typing = name_row(ui, &emitter.name, naming);
            ui.end_row();
            details::field(ui, "On", "Off, it's kept but gives off nothing", &mut emitter.on, &true, |ui, on| drop(ui.checkbox(on, "")));
            details::particle_simulation_row(ui, &mut emitter.particles);
        });
        if emitter.particles.simulate_on == SimulateOn::GraphicsCard {
            ui.small(details::graphics_card_note(true));
        }
    });
    let p = &mut emitter.particles;
    panel.section("Timing", "timing wait delay duration gives off for repeat loop", |ui, _| details::grid(ui, "emitter timing", |ui| details::particle_timing_rows(ui, p)));
    panel.section("Spawn", "spawn rate new ones burst life live for area box", |ui, _| details::grid(ui, "emitter spawn", |ui| details::particle_spawn_rows(ui, p)));
    panel.section("Movement", "movement speed velocity spread gravity drag wander", |ui, _| details::grid(ui, "emitter movement", |ui| details::particle_movement_rows(ui, p)));
    let words = "collision collides hit hits bounce bounciness restitution friction dampen die kill floor level";
    panel.section("Collision", words, |ui, _| details::grid(ui, "emitter collision", |ui| details::particle_collision_rows(ui, p)));
    panel.section("Look", "look size colour color picture texture streak glow add", |ui, files| {
        details::grid(ui, "emitter look", |ui| details::particle_look_rows(ui, p, files, commands, COLOURS));
    });
    panel.section("Over Life", "over life keys curves size colour color speed age", |ui, _| over_life(ui, p));
    let words = "starts start events birth born death dies hit hits collision other emitter particle system sub chance";
    panel.section("Starts", words, |ui, files| starts(ui, emitter, names, files, commands));
    let words = "bindings bound parameters parameter user times multiply scale rate burst life size speed colour color";
    panel.section("Bindings", words, |ui, _| bindings(ui, emitter, declared));
}

/// The settings a parameter can be bound to, with their names and what's said on hover.
const BOUND: [(EmitterSetting, &str, &str); 6] = [
    (EmitterSetting::Rate, "Rate", "New ones per second, times the number parameter chosen"),
    (EmitterSetting::Burst, "Burst", "How many its burst gives off, times the number parameter chosen (rounded)"),
    (EmitterSetting::Life, "Life", "How long each lives, times the number parameter chosen"),
    (EmitterSetting::Size, "Size", "How big they are, over their life too, times the number parameter chosen"),
    (EmitterSetting::Speed, "Speed", "How fast they're given off, their spread too, times the number parameter chosen"),
    (EmitterSetting::Colour, "Colour", "Their colour, over their life too, times the colour parameter chosen (R, G, B and A each; white leaves it)"),
];

/// Which of the system's parameters (`declared`) each of its Rate, Burst, Life, Size, Speed
/// and Colour is multiplied by: a dropdown each, None or a parameter of its kind; one
/// bound to a parameter that isn't there, or of the other kind, in the warning colour.
/// (Unreal: a module input's dropdown, Link Inputs > User.)
fn bindings(ui: &mut egui::Ui, emitter: &mut Emitter, declared: &[UserParameter]) {
    if declared.is_empty() {
        ui.weak("The system has no parameters: + Parameter under its emitters adds one, to choose here.");
    }
    details::grid(ui, "emitter bindings", |ui| {
        for (setting, name, hint) in BOUND {
            let bound = emitter.bindings.iter().find(|binding| binding.setting == setting).map(|binding| binding.parameter.clone());
            let mut chosen = bound.clone();
            let fits = |parameter: &UserParameter| matches!(parameter.value, ParameterValue::Colour(_)) == setting.takes_colour();
            details::field(ui, name, hint, &mut chosen, &None, |ui, chosen| {
                let wrong = chosen.as_ref().is_some_and(|wanted| !declared.iter().any(|parameter| parameter.name == *wanted && fits(parameter)));
                let shown = match chosen.as_deref() {
                    None => egui::RichText::new("None"),
                    Some(name) if wrong => egui::RichText::new(name).color(theme::WARNING),
                    Some(name) => egui::RichText::new(name),
                };
                let list = egui::ComboBox::from_id_salt(("binding", name)).width(150.0).truncate().selected_text(shown).show_ui(ui, |ui| {
                    if ui.radio(chosen.is_none(), "None").on_hover_text("Not multiplied: as its settings say").clicked() {
                        *chosen = None;
                    }
                    for parameter in declared.iter().filter(|parameter| fits(parameter)) {
                        if ui.radio(chosen.as_deref() == Some(parameter.name.as_str()), &parameter.name).clicked() {
                            *chosen = Some(parameter.name.clone());
                        }
                    }
                    if !declared.iter().any(fits) {
                        let kind = if setting.takes_colour() { "colour" } else { "number" };
                        ui.weak(format!("No {kind} parameters yet"));
                    }
                });
                if wrong {
                    let kind = if setting.takes_colour() { "colour" } else { "number" };
                    list.response.on_hover_text(format!("The system has no {kind} parameter of this name: choose another, or None"));
                }
            });
            if chosen != bound {
                emitter.bindings.retain(|binding| binding.setting != setting);
                if let Some(parameter) = chosen {
                    emitter.bindings.push(ParameterBinding { setting, parameter });
                }
            }
        }
    });
}

/// Its parameters under the emitters: + Parameter (a Number or a Colour), then a row each:
/// its kind, its name (renamed once typing ends, as an emitter's Name row), its default and
/// a bin. Gives whether a name is being typed. (Unreal: the Niagara editor's Parameters
/// panel, its User Exposed section.)
fn parameters(ui: &mut egui::Ui, one: &mut OpenSystem) -> bool {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("PARAMETERS").font(theme::bold(11.0)).color(theme::TEXT_DIM))
            .on_hover_text("Numbers and colours the level (Properties > Particles) and game code (particles.set_number) set on what plays it, its emitters' settings bound to them");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Its icon alone in a narrow list, so the heading stays readable.
            let label = if ui.available_width() < 112.0 { icons::PLUS.to_owned() } else { format!("{}  Parameter", icons::PLUS) };
            let added = ui.menu_button(label, |ui| {
                theme::menu_style(ui.style_mut());
                ui.set_min_width(150.0);
                let kinds = [(icons::HASH, "Number", ParameterValue::Number(1.0)), (icons::PALETTE, "Colour", ParameterValue::Colour([1.0; 4]))];
                for (icon, kind, value) in kinds {
                    if theme::menu_row(ui, icon, kind, "", true).clicked() {
                        let name = free_parameter_name(&one.now, &format!("New {kind}"));
                        one.now.parameters.push(UserParameter { name, value });
                        one.relisted();
                        ui.close_menu();
                    }
                }
            });
            added.response.on_hover_text("Another parameter: a number (1 leaves what's bound to it as it is) or a colour (white)");
        });
    });
    let (mut typing, mut gone) = (false, None);
    let owner = Owner::Asset(egui::Id::new((PANEL, one.path.as_str(), "parameters", one.listing.0)));
    egui::ScrollArea::vertical().id_salt("parameters").auto_shrink([false, true]).show(ui, |ui| {
        if one.now.parameters.is_empty() {
            ui.weak("None yet: + Parameter adds a number or colour the level and game code set, for its emitters' Bindings.");
            return;
        }
        colour_picker::owned_by(ui, owner, |ui| {
            for nth in 0..one.now.parameters.len() {
                let parameter = &mut one.now.parameters[nth];
                ui.horizontal(|ui| {
                    let (icon, kind) = match parameter.value {
                        ParameterValue::Number(_) => (icons::HASH, "A number"),
                        ParameterValue::Colour(_) => (icons::PALETTE, "A colour"),
                    };
                    ui.add_sized([16.0, ui.spacing().interact_size.y], egui::Label::new(egui::RichText::new(icon).color(theme::TEXT_DIM))).on_hover_text(kind);
                    // The name takes what the default and the bin leave; in a narrow list the
                    // default gives way too, so the bin stays on it.
                    let (spacing, room) = (ui.spacing().item_spacing.x, ui.available_width());
                    // (A swatch is never narrower than 48.)
                    let value_width = PARAMETER_VALUE.min(room * 0.35).max(48.0);
                    let name_width = (room - value_width - PARAMETER_BIN - 3.0 * spacing).max(20.0);
                    typing |= parameter_name_row(ui, nth, &parameter.name, name_width, &mut one.parameter_naming);
                    ui.scope(|ui| {
                        ui.set_width(value_width);
                        match &mut parameter.value {
                            ParameterValue::Number(value) => {
                                let hint = "Its default: what's bound to it is multiplied by this unless the level or game code set another";
                                ui.add(crate::number_field::number(ui, value, 0.01, 0.0..=10000.0, "").max_decimals(3)).on_hover_text(hint);
                            }
                            ParameterValue::Colour(colour) => drop(colour_picker::swatch(ui, &format!("parameter_{nth}"), colour, true).on_hover_text("Its default colour")),
                        }
                    });
                    let bin = egui::Button::new(egui::RichText::new(icons::TRASH).size(13.0).color(theme::TEXT_DIM)).frame(false);
                    if ui.add(bin).on_hover_text("Delete this parameter, and what's bound to it").clicked() {
                        gone = Some(nth);
                    }
                });
            }
        });
    });
    if let Some(nth) = gone {
        one.parameter_naming = None;
        one.delete_parameter(nth);
    }
    typing
}

/// The name box of the `nth` parameter, called `name`: what's typed is kept in `naming`
/// with that name, to become its name once typing ends
/// ([`OpenSystem::commit_parameter_naming`]); Esc gives it up. Gives whether it has the keys.
fn parameter_name_row(ui: &mut egui::Ui, nth: usize, name: &str, width: f32, naming: &mut Option<(String, String)>) -> bool {
    let mut typed = naming.as_ref().filter(|(was, _)| was == name).map_or_else(|| name.to_owned(), |(_, typed)| typed.clone());
    let hint = "Its name, as the level and game code (particles.set_number) set it by; what's bound to it follows a rename";
    let edit = ui.add(egui::TextEdit::singleline(&mut typed).id(ui.id().with(("parameter name", nth))).desired_width(width)).on_hover_text(hint);
    if edit.has_focus() || edit.lost_focus() {
        *naming = Some((name.to_owned(), typed));
    }
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *naming = None;
    }
    edit.has_focus()
}

/// The Name row of the emitter called `name`: what's typed is kept in `naming` with that
/// name (passing through a name another has changes nothing), to become its name once
/// typing ends (`OpenSystem::commit_naming`); Esc gives it up. Gives whether its box has
/// the keys.
fn name_row(ui: &mut egui::Ui, name: &str, naming: &mut Option<(String, String)>) -> bool {
    let mut typed = naming.as_ref().filter(|(was, _)| was == name).map_or_else(|| name.to_owned(), |(_, typed)| typed.clone());
    let edit = ui.add(egui::TextEdit::singleline(&mut typed).id(ui.id().with("emitter name")).desired_width(f32::INFINITY));
    if edit.has_focus() || edit.lost_focus() {
        *naming = Some((name.to_owned(), typed));
    }
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *naming = None;
    }
    edit.has_focus()
}

/// What an event is called in the Starts rows, and said on hover.
fn event_name(event: ParticleEvent) -> (&'static str, &'static str) {
    match event {
        ParticleEvent::Birth => ("Birth", "As each of its particles is given off"),
        ParticleEvent::Death => ("Death", "As each of its particles dies (its life over, or dying as it hits)"),
        ParticleEvent::Hit => ("Hit", "As each of its particles hits the level, while playing (its Collision on)"),
    }
}

/// How wide the Starts rows' On, Emitter, Count and Chance are.
const START_WIDTHS: [f32; 4] = [84.0, 140.0, 46.0, 56.0];

/// Draws `add` in a cell `width` wide of a Starts row.
fn cell<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.set_width(width);
        add(ui)
    })
    .inner
}

/// The other emitters it starts, or particle systems it plays, where its particles are
/// born, die or hit the level, a row each: when, which, how many each time and how
/// often, a particle system's picker under its row; + Start. (Unreal: the receiving
/// emitters' Event Handlers; Unity: the Sub Emitters list.)
fn starts(ui: &mut egui::Ui, emitter: &mut Emitter, names: &[String], files: &Files, commands: &mut Commands) {
    let mut gone = None;
    if !emitter.starts.is_empty() {
        ui.horizontal(|ui| {
            for (head, width) in ["On", "Emitter", "Count", "Chance"].into_iter().zip(START_WIDTHS) {
                cell(ui, width, |ui| ui.label(egui::RichText::new(head).size(11.0).color(theme::TEXT_DIM)));
            }
        });
        for (nth, start) in emitter.starts.iter_mut().enumerate() {
            ui.push_id(("start", nth), |ui| {
                ui.horizontal(|ui| {
                    start_row(ui, start, names);
                    let bin = egui::Button::new(egui::RichText::new(icons::TRASH).size(13.0).color(theme::TEXT_DIM)).frame(false);
                    if ui.add(bin).on_hover_text("Delete this start").clicked() {
                        gone = Some(nth);
                    }
                });
                if start.system.is_some() {
                    ui.horizontal(|ui| {
                        ui.add_space(START_WIDTHS[0] + ui.spacing().item_spacing.x);
                        let was = start.system_file().map(str::to_owned);
                        let mut chosen = was.clone();
                        files.picker(ui, "start system", &mut chosen, ContentKind::ParticleSystem, "None", commands);
                        if chosen != was {
                            start.system = Some(chosen.unwrap_or_default());
                        }
                    });
                }
            });
        }
    }
    if let Some(nth) = gone {
        emitter.starts.remove(nth);
    }
    if emitter.starts.is_empty() {
        ui.weak("None: nothing else gives off particles where this one's are born, die or hit.");
    }
    if ui.button(format!("{}  Start", icons::PLUS)).on_hover_text("Another emitter gives off a particle where each of this one's dies").clicked() {
        // Another emitter than this one, if there's one.
        let other = names.iter().find(|name| **name != emitter.name).or(names.first()).cloned().unwrap_or_default();
        emitter.starts.push(EmitterStart { emitter: other, ..default() });
    }
}

/// A start's On, Emitter (one of the system's, or Particle System: another file, chosen
/// under the row), Count and Chance; an emitter it names that isn't there is shown in the
/// warning colour.
fn start_row(ui: &mut egui::Ui, start: &mut EmitterStart, names: &[String]) {
    let on = cell(ui, START_WIDTHS[0], |ui| {
        egui::ComboBox::from_id_salt("start on").width(START_WIDTHS[0]).truncate().selected_text(event_name(start.on).0).show_ui(ui, |ui| {
            for event in [ParticleEvent::Birth, ParticleEvent::Death, ParticleEvent::Hit] {
                let (name, hint) = event_name(event);
                if ui.radio(start.on == event, name).on_hover_text(hint).clicked() {
                    start.on = event;
                }
            }
        })
    });
    on.response.on_hover_text(event_name(start.on).1);
    let plays_system = start.system.is_some();
    let missing = !plays_system && !names.contains(&start.emitter);
    let shown = match (plays_system, missing) {
        (true, _) => egui::RichText::new("Particle System"),
        (false, true) => egui::RichText::new(&start.emitter).color(theme::WARNING),
        (false, false) => egui::RichText::new(&start.emitter),
    };
    let list = cell(ui, START_WIDTHS[1], |ui| {
        egui::ComboBox::from_id_salt("start emitter").width(START_WIDTHS[1]).truncate().selected_text(shown).show_ui(ui, |ui| {
            for name in names {
                if ui.radio(!plays_system && start.emitter == *name, name).clicked() {
                    (start.emitter, start.system) = (name.clone(), None);
                }
            }
            ui.separator();
            let hint = "Plays another particle system there, chosen under this row, its up along what was hit";
            if ui.radio(plays_system, "Particle System").on_hover_text(hint).clicked() && !plays_system {
                start.system = Some(String::new());
            }
        })
    });
    let hint = match (plays_system, missing) {
        (true, _) => "Plays the particle system chosen under this row there, once each time",
        (false, true) => "There's no emitter of this name in the system: choose one",
        (false, false) => "The emitter that gives off particles there, with its own settings",
    };
    list.response.on_hover_text(hint);
    cell(ui, START_WIDTHS[2], |ui| {
        let count = ui.add_enabled(!plays_system, crate::number_field::number(ui, &mut start.count, 0.5, 0..=3000, "").max_decimals(0));
        count.on_hover_text("How many it gives off there each time").on_disabled_hover_text("A particle system is played once each time");
    });
    let mut percent = start.chance * 100.0;
    let was = percent;
    cell(ui, START_WIDTHS[3], |ui| ui.add(crate::number_field::number(ui, &mut percent, 0.5, 0.0..=100.0, " %").max_decimals(0)).on_hover_text("How many of the times it does, at random"));
    if percent != was {
        start.chance = percent / 100.0;
    }
}

/// Its size, colour and speed at points of a particle's life, each a list of keys (Unreal:
/// the curves of Scale Sprite Size, Color and Scale Velocity over Normalized Age).
fn over_life(ui: &mut egui::Ui, p: &mut Particles) {
    let size = p.size;
    let size_hint = "Its size in metres at points of its life, in place of Size: 0 as it's given off, 1 as it dies, a straight line between two";
    number_keys(ui, "Size", size_hint, " m", 0.01, &mut p.size_over_life, |keys, at| number_at(keys, at).unwrap_or(size[0] + (size[1] - size[0]) * at));
    ui.add_space(6.0);
    colour_keys(ui, p);
    ui.add_space(6.0);
    let speed_hint = "How fast it goes at points of its life, times its speed as it's given off (1)";
    number_keys(ui, "Speed", speed_hint, "×", 0.01, &mut p.speed_over_life, |keys, at| number_at(keys, at).unwrap_or(1.0));
}

/// Its colour at `at` of a life: its keys', else between its first and last colour.
fn colour_at(p: &Particles, at: f32) -> [f32; 4] {
    color_at(&p.color_over_life, at).unwrap_or_else(|| std::array::from_fn(|i| p.color[i] + (p.end_color[i] - p.color[i]) * at))
}

/// Where a new key goes: the start for the first, then halfway from the last to the end
/// (or the end).
fn next_at(ats: impl Iterator<Item = f32>) -> f32 {
    match ats.fold(None, |last: Option<f32>, at| Some(last.map_or(at, |last| last.max(at)))) {
        None => 0.0,
        Some(last) if last < 0.99 => ((last + 1.0) / 2.0 * 100.0).round() / 100.0,
        Some(_) => 1.0,
    }
}

/// A key's point of life, from 0 to 1.
fn life_box(ui: &mut egui::Ui, at: &mut f32) {
    ui.add(crate::number_field::number(ui, at, 0.005, 0.0..=1.0, "").max_decimals(2)).on_hover_text("Its point of life: 0 as it's given off, 1 as it dies");
}

/// A key's delete button.
fn delete_key(ui: &mut egui::Ui) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(icons::TRASH).size(13.0).color(theme::TEXT_DIM)).frame(false)).on_hover_text("Delete this key").clicked()
}

/// A list of number keys under its name, with + Key; a new key has the value there was
/// there (`value_at`).
fn number_keys(ui: &mut egui::Ui, name: &str, hint: &str, unit: &'static str, speed: f64, keys: &mut Vec<LifeKey>, value_at: impl Fn(&[LifeKey], f32) -> f32) {
    ui.label(egui::RichText::new(format!("{name} over life")).color(theme::TEXT_DIM)).on_hover_text(hint);
    let mut gone = None;
    egui::Grid::new(("life keys", name)).num_columns(4).spacing([6.0, 5.0]).show(ui, |ui| {
        for (nth, key) in keys.iter_mut().enumerate() {
            ui.label(egui::RichText::new("at").color(theme::TEXT_DIM));
            life_box(ui, &mut key.at);
            ui.add(crate::number_field::number(ui, &mut key.value, speed, -1000.0..=1000.0, unit).max_decimals(3));
            if delete_key(ui) {
                gone = Some(nth);
            }
            ui.end_row();
        }
    });
    if let Some(nth) = gone {
        keys.remove(nth);
    }
    if keys.is_empty() {
        ui.weak("None: as its settings say.");
    }
    if ui.button(format!("{}  Key", icons::PLUS)).on_hover_text(format!("A key of its {} at a point of its life", name.to_lowercase())).clicked() {
        let at = next_at(keys.iter().map(|key| key.at));
        let value = value_at(keys, at);
        keys.push(LifeKey { at, value });
    }
}

/// The colour keys, as [`number_keys`], each a swatch.
fn colour_keys(ui: &mut egui::Ui, p: &mut Particles) {
    let hint = "Its colour at points of its life, in place of First and Last colour (and its soft start)";
    ui.label(egui::RichText::new("Colour over life").color(theme::TEXT_DIM)).on_hover_text(hint);
    let mut gone = None;
    egui::Grid::new("colour keys").num_columns(4).spacing([6.0, 5.0]).show(ui, |ui| {
        for (nth, key) in p.color_over_life.iter_mut().enumerate() {
            ui.label(egui::RichText::new("at").color(theme::TEXT_DIM));
            life_box(ui, &mut key.at);
            colour_picker::swatch(ui, &format!("emitter_key_{nth}"), &mut key.color, true);
            if delete_key(ui) {
                gone = Some(nth);
            }
            ui.end_row();
        }
    });
    if let Some(nth) = gone {
        p.color_over_life.remove(nth);
    }
    if p.color_over_life.is_empty() {
        ui.weak("None: from First to Last colour.");
    }
    if ui.button(format!("{}  Key", icons::PLUS)).on_hover_text("A key of its colour at a point of its life").clicked() {
        let at = next_at(p.color_over_life.iter().map(|key| key.at));
        let color = colour_at(p, at);
        p.color_over_life.push(ColorKey { at, color });
    }
}

// ---------------------------------------------------------------------------
// The preview
// ---------------------------------------------------------------------------

impl OpenSystem {
    /// Draws its preview where `ui` has room, and takes the mouse there.
    fn draw(&mut self, ui: &mut egui::Ui, world: &mut World, focused: bool) {
        let (rect, picture) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let Some(mut look) = world.get::<ModelLook>(self.look).cloned() else { return };
        ui.painter().rect_filled(rect, 0.0, theme::BG_THUMB);
        let pixels = (rect.size() * ui.ctx().pixels_per_point()).round();
        look.size = UVec2::new(pixels.x.max(1.0) as u32, pixels.y.max(1.0) as u32).min(UVec2::splat(8192));
        match &self.picture {
            Some((_, texture)) => drop(ui.painter().image(*texture, rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE)),
            None => drop(ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Starting…", egui::FontId::proportional(13.0), theme::TEXT_DIM)),
        }
        if self.now.emitters.is_empty() {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "No emitters: + Emitter adds one", egui::FontId::proportional(13.0), theme::TEXT_DIM);
        }
        if !self.framed {
            first_view(&mut look);
            self.framed = true;
        }
        self.mouse(ui, &picture, &mut look);
        if focused && !ui.ctx().wants_keyboard_input() && shortcuts::keymap(ui.ctx()).consume(Key::FocusSelected, ui.ctx()) {
            self.framed = false;
        }
        if let Some(mut at) = world.get_mut::<ModelLook>(self.look) {
            at.set_if_neq(look);
        }
    }

    /// Left or right drags turn the camera around it, the middle button moves it, the
    /// wheel zooms (as the Model tab's).
    fn mouse(&mut self, ui: &egui::Ui, picture: &egui::Response, look: &mut ModelLook) {
        use egui::PointerButton::{Middle, Primary, Secondary};
        let rect = picture.rect;
        let pointer = ui.input(|i| i.pointer.clone());
        let over = pointer.hover_pos().filter(|at| rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        if over.is_some() {
            look.zoom(ui.input(|i| i.smooth_scroll_delta.y) / 50.0);
        }
        if ui.ctx().dragged_id().is_some_and(|id| id != picture.id) {
            self.drag = None;
            return;
        }
        if over.is_some() && pointer.any_pressed() {
            self.drag = Some(if pointer.button_pressed(Middle) { Drag::Pan } else { Drag::Press(0.0) });
        }
        let Some(drag) = &mut self.drag else { return };
        let by = pointer.delta();
        if let Drag::Press(moved) = drag {
            *moved += by.length();
            if *moved > CLICK {
                *drag = Drag::Orbit;
            }
        }
        let share = Vec2::new(by.x, by.y) / rect.height().max(1.0);
        match drag {
            Drag::Orbit => look.orbit(share),
            Drag::Pan => look.pan(share),
            Drag::Press(_) => {}
        }
        if ![Primary, Secondary, Middle].into_iter().any(|button| pointer.button_down(button)) {
            self.drag = None;
        }
    }

    /// Has the preview play it from its file's path (the engine plays what's edited:
    /// `play_edited`), looping or not, started again as Restart says.
    fn show(&self, world: &mut World) {
        let Some(mut look) = world.get_mut::<ModelLook>(self.look) else { return };
        let said = look.particles.clone().unwrap_or_default();
        let wanted = ParticlesLook { system: self.path.clone(), looping: self.looping, restarts: self.restarts, ..said.clone() };
        if said != wanted {
            look.particles = Some(wanted);
        }
    }
}

#[cfg(test)]
#[path = "particle_tab_tests.rs"]
mod tests;
