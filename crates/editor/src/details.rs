//! Details: the settings of what's selected, or of the world if nothing is.
//!
//! The panel edits a copy of the main object's [`LevelObjectData`], the same
//! data that's saved and undone. If it changed, the copy is applied to the object
//! and the differences to the others that are selected. So a new setting needs a
//! line in [`LevelObjectData`], a widget here and a line in [`copy_changes_to`].

use std::collections::BTreeMap;

pub(crate) mod components;
mod perception;

use bevy::{ecs::world::CommandQueue, prelude::*};
use bevy_egui::egui;
use nos_engine::{
    actor::{
        answered_by, attach_points_of, component_place_kept, display_name, mobility_warning, place_kept_attached, set_part_transform, AnyRow, EventCall,
        EventInfo, FieldKind, FieldList, RowRef, StopSet, TABLE_EXTENSION,
    },
    anim::{sequence::PlacedSequence, states::StatesPlay, SkeletonBakeJob},
    level::{apply_object, clean_tag, components::component_entities, object_data, BlobShadowData, EnvironmentData, LevelAttach, ObjectComponent, TransformData},
    lightmap::{clamp_lightmap_texels, BakeBounds, LIGHTMAP_TEXELS},
    nav::NavigationBounds,
    look::{SwayProblem, TextureLayersProblem},
    material::{
        graph::{BlockKind, Compiled, MaterialGraph, MaterialKind, Width},
        Blend, MaterialAsset, MaterialFilter, MaterialSetting, MaterialValue, Resolved, VertexColours, SHAPE_SLOT,
    },
    prelude::*,
    project::{ProjectSettings, ProjectSound, COLOR_LEVELS_MAX},
    render::{
        leaves::{Leaves, LitAs},
        lighting::{ActiveLightingMethod, LightingMethod},
        picture::{Picture, PictureSetting},
        screen_effect::{EffectSetting, EffectShaders},
        time_of_day::DayNow,
        wind::{MOST_SWAY, MOST_SWAY_SPEED, MOST_WIND},
        world_light::{NosAmbientLight, NosDirectionalLight, NosHeightFog, MOST_FOG_THINNING},
        FADE_CURVE, LEAST_FADE_CURVE, LEAST_WARMTH, LightGroups, MOST_BOUNCE, MOST_BULB_SIZE, MOST_FADE_CURVE, MOST_FOG_GLOW, MOST_GLOW_BRIGHTNESS,
        MOST_SHADOW_OFFSET, MOST_SHADOW_OFFSET_ON_SLOPES, MOST_SHINE, MOST_TUBE_LENGTH, MOST_WARMTH, SHADOW_OFFSET,
        SHADOW_OFFSET_ON_SLOPES, SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES, WHITE_WARMTH,
    },
    world_rules::{WorldRules, LEAST_TIME_SCALE, MOST_TIME_SCALE, STANDARD_GRAVITY},
};
use nos_engine::actor::game_classes::{GameClass, GameClasses};
use nos_engine::collision::{CollisionFilter, CollisionResponse, ProjectCollision};
use nos_engine::physics::material::PHYSICS_MATERIAL_EXTENSION;
use nos_engine::particles::{ParameterValue, UserParameter};
use ron::{Number, Value};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::{
    array_field::{self, Array},
    asset_picker::{asset_picker, asset_picker_text, dropdown_button, dropdown_menu, open_if_asked, Choice, Library, MISSING},
    colour_picker,
    object_picker::{object_picker, Candidate, ObjectChoice, PickerScene},
    content::{shown_name, Content, ContentKind, TableInfo},
    details_view,
    history::rebuild_object,
    live_move,
    outliner,
    thumbs::Thumbnails,
    sound_ui::{sound_picker, sound_settings},
    theme::{self, icons},
    layout::EditorTab,
    number_field,
    project_collision,
    project_rendering::{lighting_method_list, LIGHTING_METHOD_HINT},
    property_menu,
    ui::EditorState,
};

/// Files to choose from.
#[derive(Default)]
pub(crate) struct Files<'w> {
    sounds: Vec<String>,
    textures: Vec<String>,
    videos: Vec<String>,
    models: Vec<String>,
    /// Screen effects' shaders (`.wgsl`) and screen effect materials, for Post Process
    /// Materials.
    shaders: Vec<String>,
    /// Prefabs (`.prefab.ron`), for class fields that name one.
    prefabs: Vec<String>,
    /// Animation States files (`.states.ron`), for a model's and class fields.
    states: Vec<String>,
    /// Sequences (`.sequence.ron`), for a Sequence Player.
    sequences: Vec<String>,
    /// Materials (`.material.ron`) for surfaces and widgets, for a model's slots.
    materials: Vec<String>,
    /// Block groups (`.blocks.ron`), for a material's Group blocks.
    block_groups: Vec<String>,
    /// Levels (`.level.ron`), for class fields that name one.
    levels: Vec<String>,
    /// Particle systems (`.particles.ron`), for Particles and class fields.
    particle_systems: Vec<String>,
    /// Data tables (`.table.ron`), for class fields that name one.
    data_tables: Vec<String>,
    /// Curves (`.curve.ron`), for class fields that name one.
    curves: Vec<String>,
    /// Physics materials (`.physmat.ron`), for Collision > Physics Material, Made of and a
    /// material's Physics Material.
    physics_materials: Vec<String>,
    /// The same with the kind and names of their rows, for fields choosing a row.
    tables: Vec<TableInfo>,
    /// The user parameters of the particle systems the object shown and its components
    /// play, by file, as the engine plays them (`particles::read_system`): their rows in
    /// Properties > Particles.
    particle_parameters: BTreeMap<String, Vec<UserParameter>>,
    /// Data assets (`.data.ron`) and the kind of data each is, for class fields
    /// that take one.
    data: Vec<(String, String)>,
    /// The shaders' settings, as read when they're loaded (by the engine, for
    /// the cameras that have them).
    effects: Option<&'w EffectShaders>,
    /// The level's security cameras, for TV > Camera.
    cameras: Vec<Candidate>,
    /// Every object of the level, with its class ("" for none), for class
    /// fields that name an object.
    objects: Vec<(Candidate, String)>,
    /// The objects the one shown can be attached to: not itself nor what's attached
    /// to it, for Attach > Attached To.
    attachable: Vec<Candidate>,
    /// The points of the model of what it's attached to (or the component chosen is
    /// on), for Attach > Attach Point.
    attach_points: Vec<String>,
    /// It's attached as its baked light can't follow ([`mobility_warning`]): Static, or a
    /// Baked light, on something Movable.
    attach_warning: bool,
    /// The events each object of the level answers, by its name, for the
    /// dropdowns of event calls (only while the object shown has one).
    events: BTreeMap<String, Vec<EventInfo>>,
    /// The Content Browser's selection and thumbnails, for asset pickers.
    pub library: Library<'w>,
    /// The level's selection and the eyedropper, for object pickers.
    scene: PickerScene,
    /// The project's collision kinds and filters (Project Settings > Collision),
    /// for Properties > Collision and a volume's Collision Filter.
    collision: ProjectCollision,
    /// The sound groups a sound's Group can choose (Project Settings > Sound).
    sound_groups: ProjectSound,
    /// How the viewport is lit: a light's settings the other method doesn't use
    /// are greyed out.
    lighting: LightingMethod,
    /// The project draws real-time shadows (Shadow Quality isn't Off).
    real_time_shadows: bool,
    /// There is volumetric fog somewhere in the level.
    volumetric_fog: bool,
    /// The game plays: some settings are only read as it starts.
    playing: bool,
}

/// The files a class's field of `kind` chooses from in Assets; none for a sound (its
/// own picker, with what's placed in the level).
fn content_kind_of(kind: AssetKind) -> Option<ContentKind> {
    Some(match kind {
        AssetKind::Sound => return None,
        AssetKind::Texture => ContentKind::Image,
        AssetKind::Video => ContentKind::Video,
        AssetKind::Model => ContentKind::Model,
        AssetKind::Shader => ContentKind::Shader,
        AssetKind::Prefab => ContentKind::Prefab,
        AssetKind::AnimationStates => ContentKind::AnimationStates,
        AssetKind::Sequence => ContentKind::Sequence,
        AssetKind::Material => ContentKind::Material,
        AssetKind::Level => ContentKind::Level,
        AssetKind::ParticleSystem => ContentKind::ParticleSystem,
        AssetKind::DataTable => ContentKind::DataTable,
        AssetKind::Curve => ContentKind::Curve,
    })
}

impl Files<'_> {
    /// The assets there are, for a class's or a data asset's pickers.
    pub fn assets(content: &mut Content) -> Self {
        Self {
            sounds: content.sounds(),
            textures: content.files_of(ContentKind::Image),
            videos: content.files_of(ContentKind::Video),
            models: content.files_of(ContentKind::Model),
            shaders: content.files_of(ContentKind::Shader).into_iter().chain(content.materials_of(&[MaterialKind::ScreenEffect])).collect(),
            prefabs: content.files_of(ContentKind::Prefab),
            states: content.files_of(ContentKind::AnimationStates),
            sequences: content.files_of(ContentKind::Sequence),
            materials: content.materials_of(&[MaterialKind::Surface, MaterialKind::Widget]),
            block_groups: content.files_of(ContentKind::BlockGroup),
            levels: content.files_of(ContentKind::Level),
            particle_systems: content.files_of(ContentKind::ParticleSystem),
            data_tables: content.files_of(ContentKind::DataTable),
            curves: content.files_of(ContentKind::Curve),
            physics_materials: content.files_of(ContentKind::PhysicsMaterial),
            tables: content.data_tables(),
            data: content.data_assets(),
            ..default()
        }
    }

    /// The files of `kind` to choose from.
    fn of_kind(&self, kind: ContentKind) -> &[String] {
        match kind {
            ContentKind::Image => &self.textures,
            ContentKind::Video => &self.videos,
            ContentKind::Model => &self.models,
            ContentKind::Shader => &self.shaders,
            ContentKind::Prefab => &self.prefabs,
            ContentKind::AnimationStates => &self.states,
            ContentKind::Sequence => &self.sequences,
            ContentKind::Material => &self.materials,
            ContentKind::BlockGroup => &self.block_groups,
            ContentKind::Level => &self.levels,
            ContentKind::ParticleSystem => &self.particle_systems,
            ContentKind::DataTable => &self.data_tables,
            ContentKind::Curve => &self.curves,
            ContentKind::PhysicsMaterial => &self.physics_materials,
            _ => &self.sounds,
        }
    }

    /// An asset picker (`asset_picker`) choosing out of `files`.
    pub(crate) fn picker(&self, ui: &mut egui::Ui, id: &str, chosen: &mut Option<String>, kind: ContentKind, none: &str, commands: &mut Commands) {
        let files = self.of_kind(kind);
        // A model always has a file.
        let required = kind == ContentKind::Model;
        asset_picker(ui, id, chosen, Choice { kind, none, files, required, data_kind: "" }, &self.library, commands);
    }

    /// A picker of a material instance's parent: always one.
    pub(crate) fn parent_picker(&self, ui: &mut egui::Ui, chosen: &mut Option<String>, commands: &mut Commands) {
        // Of any kind: a screen effect's instance too.
        let every: Vec<String> = self.materials.iter().chain(self.shaders.iter().filter(|file| nos_engine::material::is_material_file(file))).cloned().collect();
        let choice = Choice { kind: ContentKind::Material, none: "None", files: &every, required: true, data_kind: "" };
        asset_picker(ui, "material parent", chosen, choice, &self.library, commands);
    }

    /// A picker of a model that needn't be there.
    pub(crate) fn try_on_picker(&self, ui: &mut egui::Ui, chosen: &mut Option<String>, commands: &mut Commands) {
        let choice = Choice { kind: ContentKind::Model, none: "Nothing", files: &self.models, required: false, data_kind: "" };
        asset_picker(ui, "try on", chosen, choice, &self.library, commands);
    }

    /// A picker of a model named by a text, "" for none (an Animation States file's Preview
    /// Model). Gives true if it changed.
    pub(crate) fn model_text_picker(&self, ui: &mut egui::Ui, id: &str, path: &mut String, commands: &mut Commands) -> bool {
        let choice = Choice { kind: ContentKind::Model, none: "None", files: &self.models, required: false, data_kind: "" };
        asset_picker_text(ui, id, path, choice, &self.library, commands)
    }

    /// A picker of a physics material named by a text, "" for none. Gives true if it
    /// changed.
    pub(crate) fn physics_material_picker(&self, ui: &mut egui::Ui, id: &str, path: &mut String, commands: &mut Commands) -> bool {
        let choice = Choice { kind: ContentKind::PhysicsMaterial, none: "None", files: &self.physics_materials, required: false, data_kind: "" };
        asset_picker_text(ui, id, path, choice, &self.library, commands)
    }

    fn sound_picker(&self, ui: &mut egui::Ui, id: &str, sound: &mut String, commands: &mut Commands) -> bool {
        sound_picker(ui, id, sound, &self.sounds, &self.library, commands)
    }

    /// A picker for a class's text field naming a file of `assets/` of `kind`
    /// (Unreal's `TSoftObjectPtr<USoundBase>`), "" for none. Gives true if it
    /// changed.
    fn class_asset_picker(&self, ui: &mut egui::Ui, id: &str, path: &mut String, kind: AssetKind, commands: &mut Commands) -> bool {
        let Some(kind) = content_kind_of(kind) else { return self.sound_picker(ui, id, path, commands) };
        let choice = Choice { kind, none: "None", files: self.of_kind(kind), required: false, data_kind: "" };
        asset_picker_text(ui, &format!("{} {id}", kind.label().to_lowercase()), path, choice, &self.library, commands)
    }

    /// A picker for a class's field taking a data asset of `kind` (Unreal's
    /// `TObjectPtr<UItemData>`): only files of that kind to choose, none for a
    /// `kind` of "" (one the game doesn't list). Gives true if it changed.
    fn class_data_picker(&self, ui: &mut egui::Ui, id: &str, path: &mut String, kind: &str, commands: &mut Commands) -> bool {
        let files: Vec<String> = self.data.iter().filter(|(_, of)| !kind.is_empty() && of == kind).map(|(path, _)| path.clone()).collect();
        let choice = Choice { kind: ContentKind::Data, none: "None", files: &files, required: false, data_kind: kind };
        asset_picker_text(ui, &format!("data {id}"), path, choice, &self.library, commands)
    }

    /// A picker for a field choosing a data table whose rows are of `kind` and one of
    /// its rows (Unreal's `FDataTableRowHandle` with its `RowType` meta): only the
    /// tables of that kind to choose, all for a `kind` of "" (`AnyRow`). Gives true if it
    /// changed.
    fn class_table_picker(&self, ui: &mut egui::Ui, id: &str, path: &mut String, kind: &str, commands: &mut Commands) -> bool {
        let files: Vec<String> = self.tables.iter().filter(|t| kind.is_empty() || t.kind == kind).map(|t| t.path.clone()).collect();
        let choice = Choice { kind: ContentKind::DataTable, none: "None", files: &files, required: false, data_kind: kind };
        asset_picker_text(ui, &format!("table {id}"), path, choice, &self.library, commands)
    }

    /// The names of the rows of the table `table` (its path in `assets/`, or its name
    /// as game code finds one); none if there's no such table.
    fn rows_of(&self, table: &str) -> Option<&[String]> {
        let table = table.trim();
        let ending = format!(".{TABLE_EXTENSION}");
        let named = |t: &&TableInfo| t.path.rsplit('/').next().and_then(|file| file.strip_suffix(&ending)) == Some(table);
        let found = self.tables.iter().find(|t| t.path == table).or_else(|| self.tables.iter().find(named));
        found.map(|t| t.rows.as_slice())
    }

    /// An object picker (`object_picker`) choosing out of `objects`, of `kind`.
    fn object_picker(&self, ui: &mut egui::Ui, id: &str, chosen: &mut Option<String>, kind: &str, none: &str, objects: &[Candidate], commands: &mut Commands) -> bool {
        object_picker(ui, id, chosen, ObjectChoice { kind, none, objects }, &self.scene, commands)
    }

    /// A picker for a class field naming an object whose class is `class` (any
    /// if ""), as Unreal's for a `TObjectPtr<ADoor>`: only objects of that
    /// class to choose. Gives true if it changed.
    fn class_object_picker(&self, ui: &mut egui::Ui, id: &str, chosen: &mut Option<String>, class: &str, commands: &mut Commands) -> bool {
        let objects: Vec<Candidate> =
            self.objects.iter().filter(|(_, of)| class.is_empty() || of == class).map(|(c, _)| c.clone()).collect();
        let kind = if class.is_empty() { "Object" } else { class };
        self.object_picker(ui, id, chosen, kind, "None", &objects, commands)
    }
}

pub fn build(app: &mut App) {
    app.init_resource::<LevelSettingsBeforePlay>()
        .add_systems(OnEnter(EngineMode::Playing), keep_level_settings)
        .add_systems(OnExit(EngineMode::Playing), put_level_settings_back.after(StopSet::Restore));
}

/// The level's settings as Play started, and which level: what's changed in them
/// while playing goes on Stop, as what's changed in objects does.
#[derive(Resource, Default)]
pub(crate) struct LevelSettingsBeforePlay(Option<(u32, NosEnvironment)>);

fn keep_level_settings(mut before: ResMut<LevelSettingsBeforePlay>, level: Res<CurrentLevel>, now: Res<NosEnvironment>) {
    before.0 = Some((level.generation, now.clone()));
}

pub(crate) fn put_level_settings_back(mut before: ResMut<LevelSettingsBeforePlay>, level: Res<CurrentLevel>, mut now: ResMut<NosEnvironment>) {
    // Another level opened while playing keeps its own.
    let Some((_, before)) = before.0.take().filter(|(of, _)| *of == level.generation) else { return };
    if EnvironmentData::from(&*now) != EnvironmentData::from(&before) {
        *now = before;
    }
}

/// The user parameters of the particle systems `object` and its components play, by file,
/// as the engine plays them (read once, again as they change or are edited in the
/// Particle System tab); none for a file that can't be read.
fn particle_parameters(world: &mut World, object: &LevelObjectData) -> BTreeMap<String, Vec<UserParameter>> {
    let kinds = std::iter::once(&object.kind).chain(object.components.iter().map(|component| &component.kind));
    let files = kinds.filter_map(|kind| match kind {
        ObjectKind::Particles(p) => p.system.clone().filter(|file| !file.is_empty()),
        _ => None,
    });
    files.filter_map(|file| Some((file.clone(), nos_engine::particles::read_system(world, &file).ok()?.parameters.clone()))).collect()
}

pub(crate) fn is_playing(world: &World) -> bool {
    world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing)
}

/// The World Settings tab: the level-wide settings, as Unreal's.
pub fn world_settings_tab(ui: &mut egui::Ui, world: &mut World) {
    if is_playing(world) {
        ui.label(egui::RichText::new(format!("{}  Playing: changes here go on Stop.", icons::ARROW_U_UP_LEFT)).size(11.5).color(theme::TEXT_DIM));
    }
    let environment = world.resource::<NosEnvironment>().clone();
    let mut edited = environment.clone();
    let rules = world.get_resource::<WorldRules>().copied().unwrap_or_default();
    let mut edited_rules = rules;
    let game = world.get_resource::<GameClasses>().cloned().unwrap_or_default();
    let mut edited_game = game.clone();
    let project = world.get_resource::<ProjectSettings>().cloned().unwrap_or_default();
    let classes: Vec<String> = world.get_resource::<ActorRegistry>().map(|r| r.0.keys().cloned().collect()).unwrap_or_default();
    let choices = GameChoices { project: &project, classes: &classes, playing: is_playing(world) };
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        world_settings(ui, &mut edited, &mut edited_rules, &mut edited_game, &choices);
    });
    if EnvironmentData::from(&environment) != EnvironmentData::from(&edited) {
        *world.resource_mut::<NosEnvironment>() = edited;
    }
    if edited_rules != rules {
        world.insert_resource(edited_rules);
    }
    if edited_game != game {
        world.insert_resource(edited_game);
    }
}

/// The Details tab: the settings of what's selected (what was despawned is
/// left out; `layout::ui_dock` also drops it from the selection).
pub fn details_tab(ui: &mut egui::Ui, world: &mut World) {
    // A paste chosen in the right-click menu last frame reads the clipboard now.
    property_menu::start_frame(ui.ctx(), || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    // Show Only Modified Properties and the favourites, the user's own.
    let mut options = world.get_resource_or_init::<details_view::DetailsViewOptions>().clone();
    // Only what still exists, whatever ran before.
    let selected = world.resource::<EditorState>().selected.all().to_vec();
    let alive: Vec<Entity> = selected.into_iter().filter(|e| world.get_entity(*e).is_ok()).collect();
    let mut state = world.resource_mut::<EditorState>();
    let mut find = std::mem::take(&mut state.details_search);
    let content = &mut state.content;
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    // What the eyedropper picked is given to its picker now (it's ended
    // elsewhere: `object_picker::end_eyedropper`).
    let main = alive.last().copied();
    let picked = state
        .object_pick
        .as_ref()
        .filter(|pick| pick.owner == main)
        .and_then(|pick| Some((pick.picker.clone(), pick.picked?)));
    if picked.is_some() {
        state.object_pick = None;
    }
    let picking = state.object_pick.as_ref().map(|pick| pick.picker.clone());
    files.scene = PickerScene { selected: alive.clone(), editing: main, picking, picked };
    files.cameras = level_objects(world, |kind| matches!(kind, ObjectKind::Camera(_)));
    files.objects = class_objects(world);
    if let Some(main) = main {
        (files.attachable, files.attach_points, files.attach_warning) = attach_choices(world, main);
    }
    if main.is_some_and(|e| has_event_calls(world, e)) {
        files.events = object_events(world);
    }
    files.collision = world.get_resource::<ProjectSettings>().map(|p| p.collision.clone()).unwrap_or_default();
    files.sound_groups = world.get_resource::<ProjectSettings>().map(|p| p.sound.clone()).unwrap_or_default();
    files.lighting = world.get_resource::<ActiveLightingMethod>().map(|method| method.0).unwrap_or_default();
    files.real_time_shadows = world.get_resource::<ProjectSettings>().is_none_or(|p| p.rendering.shadow_quality.casts());
    files.volumetric_fog = has_volumetric_fog(world);
    files.playing = is_playing(world);
    let before = main.and_then(|e| world.get_entity(e).ok()).and_then(object_data);
    if let Some(object) = &before {
        files.particle_parameters = particle_parameters(world, object);
    }
    // Thumbnails are drawn while the world is only read.
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);
    files.effects = world.get_resource::<EffectShaders>();

    let mut after = before.clone();
    let mut queue = CommandQueue::default();
    let mut commands = Commands::new(&mut queue, world);
    let mut in_proportion = false;
    let playing = files.playing;
    // The component chosen in the Components list, if it's of the object shown.
    let mut chosen = world.resource::<EditorState>().component.clone().filter(|(of, _)| Some(*of) == main).map(|(_, name)| name);
    if let (Some(main), Some(name)) = (main, chosen.as_deref()) {
        files.attach_points = component_points(world, main, name);
    }

    // As one closure, so `return` leaves only the drawing.
    let mut draw = |ui: &mut egui::Ui| {
        let Some(entity) = main else {
            // As Unreal's Details with nothing selected.
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.weak("Select an object to see its properties."));
            return;
        };
        theme::panel_bar(ui, |ui| {
            if theme::icon_button(ui, icons::X, "Deselect").clicked() {
                commands.queue(|world: &mut World| world.resource_mut::<EditorState>().selected.clear());
            }
            // What's playing isn't deleted: it wouldn't come back on Stop.
            let hint = if playing { "Delete (Del)\nNot while playing" } else { "Delete (Del)" };
            let delete = ui.add_enabled_ui(!playing, |ui| theme::icon_button(ui, icons::TRASH, hint).on_disabled_hover_text(hint));
            if delete.inner.clicked() {
                let all = alive.clone();
                commands.queue(move |world: &mut World| outliner::delete(world, &all));
            }
        });
        let Some(object) = &mut after else {
            part_of_model(ui, world, entity, &mut commands);
            return;
        };
        header(ui, object, entity, alive.len(), playing);
        if playing {
            crate::keep::note(ui, world, entity);
        }
        // Unreal's Components list, for one object; not changed while playing (Stop
        // would put back the object as it was).
        if alive.len() == 1 {
            let classes = components::component_classes(world.resource::<ActorRegistry>());
            components::list(ui, object, &mut chosen, !playing, &classes);
        }
        let shown = chosen.as_ref().and_then(|name| object.components.iter().position(|c| &c.name == name)).filter(|_| alive.len() == 1);
        if let Some(i) = shown {
            let mut component = object.components[i].as_object();
            let taken: Vec<String> = object.components.iter().map(|c| c.name.clone()).collect();
            let of_static = object.static_geometry;
            let classes = world.resource::<ActorRegistry>();
            let mut all = |panel: &mut Panel| {
                components::sections(panel, &mut component, entity, (&taken, of_static), classes, &mut commands);
                false
            };
            settings(ui, "component", &mut find, &mut options, &files, &mut all);
            if component.name != object.components[i].name {
                chosen = Some(component.name.clone());
                let old = object.components[i].name.clone();
                components::follow_rename(&mut object.components, &old, &component.name);
            }
            object.components[i].take_settings(&component);
            return;
        }
        let classes = world.resource::<ActorRegistry>();
        let mut all = |panel: &mut Panel| all_sections(panel, object, entity, world, classes, &mut commands);
        in_proportion = settings(ui, "", &mut find, &mut options, &files, &mut all);
    };
    draw(ui);
    drop(files);
    world.resource_mut::<EditorState>().component = main.zip(chosen);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }

    // A colour picker opened here puts the selected objects back on Cancel.
    if let Some(entity) = main {
        colour_picker::claim(ui.ctx(), colour_picker::Owner::Object(entity), || {
            let data = |e: &Entity| Some((*e, world.get_entity(*e).ok().and_then(object_data)?));
            colour_picker::Restore::objects(alive.iter().filter_map(data))
        });
    }
    queue.apply(world);
    let mut state = world.resource_mut::<EditorState>();
    state.details_search = find;
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
    // Kept per user (`details_view::save_options`) when they change.
    world.get_resource_or_init::<details_view::DetailsViewOptions>().set_if_neq(options);
    let (Some(entity), Some(before), Some(after)) = (main, before, after) else { return };
    if before == after {
        return;
    }
    colour_picker::follow(ui.ctx(), entity, &before, &after, in_proportion);
    for other in alive.iter().copied().filter(|e| *e != entity) {
        let Some(old) = world.get_entity(other).ok().and_then(object_data) else { continue };
        let mut new = old.clone();
        copy_changes_to(&mut new, &before, &after, in_proportion);
        if new != old {
            set_object(world, other, &new);
        }
    }
    set_object(world, entity, &after);
    if before.name != after.name {
        crate::references::follow_rename(world, &before.name, &after.name);
    }
}

/// Sets an object to `data`; a model given another file is built again (its
/// undo steps and place in the Outliner kept) and stays selected. Not while
/// playing: Stop puts back the object that was there, not one made anew.
pub(crate) fn set_object(world: &mut World, entity: Entity, data: &LevelObjectData) {
    let kept = kept_in_place(world, entity, data);
    let data = kept.as_ref().unwrap_or(data);
    if is_playing(world) {
        // Moved with what moves it, physics say, after the rest of what changed.
        let to = Transform::from(&data.transform);
        let moved = world.get::<Transform>(entity).copied().filter(|now| TransformData::from(now) != data.transform);
        let rest = moved.map_or_else(|| data.clone(), |now| LevelObjectData { transform: (&now).into(), ..data.clone() });
        if apply_object(world, entity, &rest) {
            if moved.is_some() {
                live_move::put(world, entity, to);
            }
            return;
        }
    } else if apply_object(world, entity, data) {
        return;
    }
    let models = matches!(
        (world.get::<LevelObject>(entity).map(|o| &o.0), &data.kind),
        (Some(ObjectKind::Model { .. }), ObjectKind::Model { .. })
    );
    if !models {
        world.resource_mut::<EditorState>().toasts.fail(format!("{} can't change that way", data.name));
        return;
    }
    if is_playing(world) {
        world.resource_mut::<EditorState>().toasts.fail("A model's file can't change while playing");
        return;
    }
    let new = rebuild_object(world, entity, data);
    world.resource_mut::<EditorState>().selected.add([new]);
}

/// `data` attaching `entity` to another object (or none) than it is: as it, but where
/// the object is now, its transform from the new one (Unreal's `KeepWorldTransform`).
/// Nothing where the attachment stays (Attach Point keeps the transform, as Unreal's
/// Parent Socket), its transform changed too, or it can't be attached there.
/// The same for its components, each put on another (or back on the object) where it is.
fn kept_in_place(world: &World, entity: Entity, data: &LevelObjectData) -> Option<LevelObjectData> {
    let current = world.get_entity(entity).ok().and_then(object_data)?;
    let mut kept = data.clone();
    let to = |object: &LevelObjectData| object.attach.as_ref().map(|attach| attach.to.clone());
    let mut changed = false;
    if to(&current) != to(data) && current.transform == data.transform {
        if let Some(place) = place_kept_attached(world, entity, data.attach.as_ref()) {
            kept.transform = (&place).into();
            changed = true;
        }
    }
    let built = component_entities(world, entity);
    let named = |name: &str| built.iter().copied().find(|e| world.get::<ObjectComponent>(*e).is_some_and(|c| c.name == name));
    for component in &mut kept.components {
        let Some(was) = current.components.iter().find(|c| c.name == component.name) else { continue };
        // A point of the same one keeps its transform (Unreal's Parent Socket).
        if was.on_component() == component.on_component() || was.transform != component.transform {
            continue;
        }
        let to = match component.on_component() {
            Some(name) => named(name),
            None => Some(entity),
        };
        let point = component.attach.as_ref().map_or("", |attach| attach.point.as_str());
        let place = named(&component.name).zip(to).and_then(|(me, to)| component_place_kept(world, me, to, point));
        if let Some(place) = place {
            component.transform = (&place).into();
            changed = true;
        }
    }
    changed.then_some(kept)
}

/// The points of the model of what the component `name` of `object` is on, for its
/// Attach > Attach Point.
fn component_points(world: &World, object: Entity, name: &str) -> Vec<String> {
    let named = component_entities(world, object).into_iter().find(|e| world.get::<ObjectComponent>(*e).is_some_and(|c| c.name == name));
    let on = named.and_then(|e| world.get::<ChildOf>(e)).map(ChildOf::parent);
    on.map(|on| attach_points_of(world, on)).unwrap_or_default()
}

/// The object's name, or how many are selected. As Unreal's: a new name counts
/// on Enter or when the box is left (Esc keeps the old one, as does an empty
/// one), so what names the object in the level follows it once
/// ([`details_tab`] calls `references::follow_rename`). Not while playing, as in
/// Scene: the game finds objects by their names.
fn header(ui: &mut egui::Ui, object: &mut LevelObjectData, entity: Entity, count: usize, playing: bool) {
    if count > 1 {
        ui.label(egui::RichText::new(format!("{count} objects")).font(theme::bold(15.0)));
        let text = format!("Showing {}. What you change here changes in all of them.", object.name);
        ui.label(egui::RichText::new(text).size(11.5).color(theme::TEXT_DIM));
    } else {
        // Its id is the object's: what's typed stays with it.
        let id = egui::Id::new(("object name", entity));
        let typing = id.with("typed");
        let typed = ui.memory(|m| m.has_focus(id)).then(|| ui.data(|d| d.get_temp::<String>(typing))).flatten();
        let mut text = typed.unwrap_or_else(|| object.name.clone());
        let field = egui::TextEdit::singleline(&mut text)
            .id(id)
            .font(theme::bold(13.5))
            .margin(egui::Margin::symmetric(8, 5))
            .desired_width(f32::INFINITY);
        let response = ui.add_enabled(!playing, field).on_disabled_hover_text("Its name can't change while playing");
        if response.has_focus() {
            ui.data_mut(|d| d.insert_temp(typing, text));
        } else {
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if response.lost_focus() && !escape && !playing && !text.trim().is_empty() {
                object.name = text;
            }
            ui.data_mut(|d| d.remove::<String>(typing));
        }
    }
    ui.add_space(4.0);
}

/// Parts of a model can be looked at and posed, but not saved.
fn part_of_model(ui: &mut egui::Ui, world: &World, entity: Entity, commands: &mut Commands) {
    if let Some(name) = world.get::<Name>(entity) {
        ui.label(egui::RichText::new(name.as_str()).font(theme::bold(13.5)));
    }
    ui.weak("Part of a model. Changes here aren't saved; change the model in Blender.");
    let Some(old) = world.get::<Transform>(entity) else { return };
    let mut new = *old;
    theme::section(ui, "Transform", |ui| {
        transform_rows(ui, &mut new, false, None);
    });
    if new != *old {
        commands.queue(move |world: &mut World| set_part_transform(world, entity, new));
    }
}

/// A line of settings: label, widget, and an arrow to go back to the default;
/// a right-click on it opens its menu (Copy, Paste, Reset to Default; `property_menu`).
pub(crate) fn field<T: Clone + PartialEq + Serialize + DeserializeOwned>(
    ui: &mut egui::Ui,
    label: &str,
    hint: &str,
    value: &mut T,
    default: &T,
    widget: impl FnOnce(&mut egui::Ui, &mut T),
) {
    let name = |ui: &mut egui::Ui| {
        let label = ui.label(label);
        if !hint.is_empty() {
            label.on_hover_text(hint);
        }
    };
    field_row(ui, label, hint, name, value, Some(default), widget);
}

/// [`field`] with its own name cell (Scale's lock); `label` is its name in the
/// right-click menu and in its section's Copy All. Gives true if the widget
/// itself changed the value, not the reset arrow or the menu (Scale's padlock
/// only applies to an edit of one axis).
fn field_with<T: Clone + PartialEq + Serialize + DeserializeOwned>(
    ui: &mut egui::Ui,
    label: &str,
    name: impl FnOnce(&mut egui::Ui),
    value: &mut T,
    default: &T,
    widget: impl FnOnce(&mut egui::Ui, &mut T),
) -> bool {
    field_row(ui, label, "", name, value, Some(default), widget)
}

/// [`field_with`], where a value may have no default (a shape's kind): then no
/// reset arrow, and Reset to Default greyed out in the menu. `hint` is the
/// name's tooltip, also where the name drags its number (`number_field`).
pub(crate) fn field_row<T: Clone + PartialEq + Serialize + DeserializeOwned>(
    ui: &mut egui::Ui,
    label: &str,
    hint: &str,
    name: impl FnOnce(&mut egui::Ui),
    value: &mut T,
    default: Option<&T>,
    widget: impl FnOnce(&mut egui::Ui, &mut T),
) -> bool {
    // Show Only Modified Properties (`details_view`): one without a default
    // (a shape's kind, a model's file) is always set.
    if !details_view::shows_row(ui, label, default.is_none_or(|d| value != d)) {
        return false;
    }
    let name = ui.horizontal(name).response;
    let before = value.clone();
    // Its name drags its number, if it has one (`number_field`).
    let shown = number_field::with_name_drag(ui, &name, label, hint, |ui| ui.horizontal(|ui| {
        widget(ui, value);
        // The widget greys itself out where it can't be changed. A grid shown for
        // the first time is drawn greyed and unseen once, to be measured: a Paste All
        // that makes rows appear (Simulate physics, then Made of) still fills them.
        let editable = ui.is_enabled() || ui.is_sizing_pass();
        let mut edited = *value != before;
        if let Some(default) = default.filter(|d| value != *d) {
            let arrow = egui::RichText::new(icons::ARROW_COUNTER_CLOCKWISE).size(12.0).color(theme::TEXT_DIM);
            if ui.add(egui::Button::new(arrow).frame(false)).on_hover_text("Reset to Default").clicked() {
                *value = default.clone();
                edited = false;
            }
        }
        (editable, edited)
    }));
    ui.end_row();
    let (editable, edited) = shown.inner;
    let rect = row_rect(ui, name.rect.union(shown.response.rect));
    property_menu::value_drawn(ui, label, shown.response.rect);
    if let Some(new) = property_menu::row(ui, label, rect, value, default, editable) {
        *value = new;
        return false;
    }
    edited
}

/// Where a right-click opens a row's menu: its cells, out to the panel's right
/// edge, as tall as a widget.
pub(crate) fn row_rect(ui: &egui::Ui, cells: egui::Rect) -> egui::Rect {
    let tall = (ui.spacing().interact_size.y - cells.height()).max(0.0) / 2.0;
    egui::Rect::from_x_y_ranges(cells.left()..=ui.clip_rect().right().max(cells.right()), cells.y_range()).expand2(egui::vec2(0.0, tall))
}

/// A number box as Unreal's: dragged on it or on its row's name, sums and other
/// units typed into it, `unit` after the number (`number_field`).
fn number<'a>(ui: &egui::Ui, value: &'a mut f32, speed: f64, range: std::ops::RangeInclusive<f32>, unit: &'static str) -> egui::DragValue<'a> {
    number_field::number(ui, value, speed, range, unit).max_decimals(3)
}

/// Width of one box of a vector, the same in every row so they line up; boxes
/// give way down to [`AXIS_BOX_LEAST`] in a narrow panel.
pub(crate) const AXIS_BOX_WIDTH: f32 = 70.0;
/// The least: room for "-180.0°" (its letter then left out).
const AXIS_BOX_LEAST: f32 = 56.0;
/// Between two boxes of a vector.
const AXIS_GAP: f32 = 3.0;
/// Room kept at a row's end for its reset arrow.
const RESET_ROOM: f32 = 22.0;
/// The least width of the names' column, and the gap after it.
const NAME_COLUMN: f32 = 84.0;
const COLUMN_GAP: f32 = 8.0;
/// How wide a row with a name and three full-width boxes (Location) is.
#[cfg(test)]
pub(crate) const VECTOR_ROW: f32 = NAME_COLUMN + COLUMN_GAP + 3.0 * AXIS_BOX_WIDTH + 2.0 * AXIS_GAP + RESET_ROOM;

/// The width of each box of a vector of `count` in what's left of the row:
/// rows of up to three boxes share one width, so they line up.
fn axis_box_width(left: f32, count: usize) -> f32 {
    let boxes = count.max(3) as f32;
    ((left - RESET_ROOM - AXIS_GAP * (boxes - 1.0)) / boxes).clamp(AXIS_BOX_LEAST, AXIS_BOX_WIDTH)
}

/// The letters of a vector's boxes, in order.
const AXIS_LETTERS: [&str; 4] = ["X", "Y", "Z", "W"];

/// X, Y and Z (and W) as Unreal's vector fields, in our look: a plain box each
/// with its letter small and grey inside on the left (`theme::axis_box`), the
/// unit after the number (`" m"`, `"°"`, or none). As every number box, what's
/// typed counts once Enter is pressed or the box is left, not at each key
/// (Unreal's; Scale's padlock needs it, so "0.5" doesn't pass through "0").
pub(crate) fn xyz(ui: &mut egui::Ui, v: &mut [f32], speed: f64, range: std::ops::RangeInclusive<f32>, unit: &'static str) {
    ui.spacing_mut().item_spacing.x = AXIS_GAP;
    let size = egui::vec2(axis_box_width(theme::width_left(ui), v.len()), ui.spacing().interact_size.y);
    let shown = |value: &f32| format!("{}{}", number_field::shown(f64::from(*value), 0..=2), number_field::shown_unit(ui, unit));
    let widest = v.iter().map(shown).max_by_key(String::len).unwrap_or_default();
    for (value, letter) in v.iter_mut().zip(AXIS_LETTERS) {
        let field = number(ui, value, speed, range.clone(), unit).max_decimals(2);
        theme::axis_box(ui, size, letter, &widest, field);
    }
}

/// A colour (sRGB, as the level keeps it) as Unreal's: a swatch opening the
/// colour picker (`colour_picker`). `id` tells the rows apart.
fn rgb(ui: &mut egui::Ui, id: &str, color: &mut [f32]) {
    colour_picker::swatch(ui, id, color, false);
}

/// [`rgb`] with an alpha.
fn rgba(ui: &mut egui::Ui, id: &str, color: &mut [f32; 4]) {
    colour_picker::swatch(ui, id, color, true);
}

/// A slider from nothing to everything.
fn part(ui: &mut egui::Ui, value: &mut f32) {
    ui.add(slider(ui, value, 0.0..=1.0).max_decimals(2));
}

/// A slider with no unit (`number_field::slider`).
fn slider<'a>(ui: &egui::Ui, value: &'a mut f32, range: std::ops::RangeInclusive<f32>) -> egui::Slider<'a> {
    number_field::slider(ui, value, range, "")
}

/// An element of Post Process Materials, as Unreal's weighted blendable: its
/// shader's picker (its weight and settings are rows under it,
/// [`effect_settings`]). Another shader starts at its own defaults.
fn effect_row(ui: &mut egui::Ui, id: egui::Id, effect: &mut ScreenEffect, files: &Files, commands: &mut Commands) {
    let choice = Choice { kind: ContentKind::Shader, none: "None", files: &files.shaders, required: false, data_kind: "" };
    let before = effect.shader.clone();
    asset_picker_text(ui, &format!("shader {}", id.short_debug_format()), &mut effect.shader, choice, &files.library, commands);
    // The element's row pastes a whole element, not only a shader.
    property_menu::paste_anything_into_this_row(ui.ctx());
    if effect.shader != before {
        effect.clear_settings();
    }
}

/// How far an element's rows are indented, under its `[0]`.
const SETTING_INDENT: f32 = 30.0;

/// A number row under an element of an array: indented, its name dragging it,
/// a reset arrow and its own right-click menu (`row`), not one of its
/// section's rows (the array is, whole), `suffix` after its number (" s"). Gives the
/// value if it changed.
pub(crate) fn element_number_row(
    ui: &mut egui::Ui,
    row: egui::Id,
    label: &str,
    hint: &str,
    value: f32,
    default: f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &'static str,
) -> Option<f32> {
    let mut value_now = value;
    let name = ui.horizontal(|ui| {
        ui.add_space(SETTING_INDENT);
        let name = ui.label(label);
        if !hint.is_empty() {
            name.on_hover_text(hint);
        }
    });
    let shown = number_field::with_name_drag(ui, &name.response, label, hint, |ui| {
        ui.horizontal(|ui| {
            ui.add(number(ui, &mut value_now, 0.01, range.clone(), suffix));
            if value_now != default {
                let arrow = egui::RichText::new(icons::ARROW_COUNTER_CLOCKWISE).size(12.0).color(theme::TEXT_DIM);
                if ui.add(egui::Button::new(arrow).frame(false)).on_hover_text("Reset to Default").clicked() {
                    value_now = default;
                }
            }
        })
    });
    ui.end_row();
    let rect = row_rect(ui, name.response.rect.union(shown.response.rect));
    if let Some(new) = property_menu::row_with_id(ui, row, label, rect, &value_now, Some(&default), true, false) {
        value_now = new.clamp(*range.start(), *range.end());
    }
    (value_now != value).then_some(value_now)
}

/// A screen effect's vector or colour `setting` as a row under its element,
/// as [`element_number_row`]: X, Y, Z (, W) boxes for its numbers, or for a
/// colour a swatch opening the colour picker (Unreal's vector parameter).
/// Gives the numbers if they changed.
fn effect_vector_row(ui: &mut egui::Ui, row: egui::Id, setting: &EffectSetting, value: [f32; 4]) -> Option<[f32; 4]> {
    let (label, hint) = (display_name(&setting.name, false), setting.tooltip.as_str());
    let (label, count, default) = (label.as_str(), (setting.numbers as usize).clamp(2, 4), setting.default);
    let mut now = value;
    let name = ui.horizontal(|ui| {
        ui.add_space(SETTING_INDENT);
        let name = ui.label(label);
        if !hint.is_empty() {
            name.on_hover_text(hint);
        }
    });
    let shown = ui.horizontal(|ui| {
        if setting.colour {
            let swatch = format!("effect setting {}", row.short_debug_format());
            match count {
                4 => rgba(ui, &swatch, &mut now),
                _ => rgb(ui, &swatch, &mut now[..3]),
            }
        } else {
            xyz(ui, &mut now[..count], 0.01, f32::MIN..=f32::MAX, "");
        }
        if now[..count] != default[..count] {
            let arrow = egui::RichText::new(icons::ARROW_COUNTER_CLOCKWISE).size(12.0).color(theme::TEXT_DIM);
            if ui.add(egui::Button::new(arrow).frame(false)).on_hover_text("Reset to Default").clicked() {
                now = default;
            }
        }
    });
    ui.end_row();
    let rect = row_rect(ui, name.response.rect.union(shown.response.rect));
    let (numbers, defaults) = (now[..count].to_vec(), default[..count].to_vec());
    if let Some(new) = property_menu::row_with_id(ui, row, label, rect, &numbers, Some(&defaults), true, false) {
        // Pasted: only as many numbers as it has.
        if new.len() == count {
            now[..count].copy_from_slice(&new);
        }
    }
    (now[..count] != value[..count]).then_some(now)
}

/// The rows under an element of Post Process Materials: its weight, then its
/// shader's settings, named and described as its `Settings` struct says (its
/// `///` lines), the default its `// =`: a number box, X / Y / Z / W boxes,
/// or a colour swatch for one marked `// colour`. A setting at its default
/// isn't kept. Unreal keeps a material's settings in a material instance;
/// here they're the element's own.
fn effect_settings(ui: &mut egui::Ui, id: egui::Id, effect: &mut ScreenEffect, files: &Files) {
    let hint = "How much of it is mixed over the picture, 0 (off) to 1";
    let default = ScreenEffect::default().weight;
    if let Some(weight) = element_number_row(ui, id.with("weight"), "Weight", hint, effect.weight, default, 0.0..=1.0, "") {
        effect.weight = weight;
    }
    let Some(shaders) = files.effects.filter(|_| !effect.shader.is_empty()) else { return };
    let settings = shaders.settings(&effect.shader);
    // The file as saved can't be drawn: why, over the rows of the last
    // version that worked, which is still drawn (as Unreal keeps the last
    // compiled material).
    if let Some(problem) = shaders.problem(&effect.shader) {
        ui.label("");
        let text = match settings {
            Some(_) => format!("{}  Not compiled, the last version that worked is drawn: {problem}", icons::WARNING),
            None => format!("{}  Not drawn: {problem}", icons::WARNING),
        };
        ui.add(egui::Label::new(egui::RichText::new(text).color(theme::STOP)).wrap());
        ui.end_row();
    }
    let Some(settings) = settings else {
        if shaders.problem(&effect.shader).is_none() {
            ui.label("");
            ui.weak("Reading its settings...");
            ui.end_row();
        }
        return;
    };
    for setting in &settings.settings {
        let label = display_name(&setting.name, false);
        let row = id.with(("setting", &setting.name));
        if setting.numbers == 1 {
            let default = setting.default[0];
            let value = effect.value(&setting.name).unwrap_or(default);
            match element_number_row(ui, row, &label, &setting.tooltip, value, default, f32::MIN..=f32::MAX, "") {
                Some(value) if value == default => effect.reset_value(&setting.name),
                Some(value) => effect.set_value(&setting.name, value),
                None => {}
            }
            continue;
        }
        let (count, default) = (setting.numbers as usize, setting.default);
        let value = effect.vector(&setting.name).unwrap_or(default);
        match effect_vector_row(ui, row, setting, value) {
            Some(value) if value[..count] == default[..count] => effect.reset_vector(&setting.name),
            Some(mut value) => {
                value[count..].fill(0.0);
                effect.set_vector(&setting.name, value);
            }
            None => {}
        }
    }
}

/// A row for each of a particle system's user parameters (`declared`, with their defaults)
/// on a Particles object or component: its value here (`values`, only those that differ
/// from the default kept), the reset arrow going back to the default. The level's, under
/// what game code sets while playing. (Unreal: a Niagara component's User Parameters in its
/// Details.)
fn particle_parameter_rows(ui: &mut egui::Ui, declared: &[UserParameter], values: &mut Vec<UserParameter>) {
    for parameter in declared {
        let set = values.iter().rev().find(|value| value.name == parameter.name && value.value.same_kind(&parameter.value));
        let mut value = set.map_or(parameter.value, |set| set.value);
        let was = value;
        let hint = "A parameter of its particle system: its value here, over the system's default (the arrow goes back to it), under what game code sets while playing";
        field(ui, &parameter.name, hint, &mut value, &parameter.value, |ui, value| match value {
            ParameterValue::Number(n) => drop(ui.add(number(ui, n, 0.01, 0.0..=10000.0, ""))),
            ParameterValue::Colour(colour) => rgba(ui, &format!("particles_parameter_{}", parameter.name), colour),
        });
        // A pasted value of the other kind isn't this one's.
        if value == was || !value.same_kind(&parameter.value) {
            continue;
        }
        values.retain(|kept| kept.name != parameter.name);
        if value != parameter.value {
            values.push(UserParameter { name: parameter.name.clone(), value });
        }
    }
}

/// Starting points for an emitter's settings: Properties' buttons and the Particle System
/// tab's + Emitter.
pub(crate) const PARTICLE_PRESETS: [(&str, fn() -> Particles); 7] = [
    ("Smoke", Particles::smoke),
    ("Dust", Particles::dust),
    ("Mist", Particles::mist),
    ("Fire", Particles::fire),
    ("Sparks", Particles::sparks),
    ("Rain", Particles::rain),
    ("Snow", Particles::snow),
];

/// An emitter's from and to, each a number box.
fn particle_range(ui: &mut egui::Ui, v: &mut [f32; 2], least: f32, unit: &'static str) {
    ui.add(number(ui, &mut v[0], 0.01, least..=600.0, unit));
    ui.label("to");
    ui.add(number(ui, &mut v[1], 0.01, least..=600.0, unit));
}

/// When an emitter gives off: its wait, how long, again (rows of a [`grid`]).
pub(crate) fn particle_timing_rows(ui: &mut egui::Ui, p: &mut Particles) {
    let normal = Particles::default();
    field(ui, "Waits", "Before it starts", &mut p.delay, &normal.delay, |ui, v| {
        ui.add(number(ui, v, 0.01, 0.0..=600.0, " s"));
    });
    field(ui, "Gives off for", "Then it stops, those out living on; 0 for as long as it's on", &mut p.duration, &normal.duration, |ui, v| {
        ui.add(number(ui, v, 0.01, 0.0..=600.0, " s"));
    });
    field(ui, "Repeats", "After that time it starts again, with its burst", &mut p.repeat, &normal.repeat, |ui, v| {
        ui.checkbox(v, "");
    });
}

/// How many it gives off, for how long each lives, and where (rows of a [`grid`]).
pub(crate) fn particle_spawn_rows(ui: &mut egui::Ui, p: &mut Particles) {
    let normal = Particles::default();
    field(ui, "New ones", "Per second", &mut p.rate, &normal.rate, |ui, v| {
        ui.add(number(ui, v, 0.5, 0.0..=3000.0, " /s"));
    });
    field(ui, "Burst", "Given off at once as it starts, and each time it starts again", &mut p.burst, &normal.burst, |ui, v| {
        ui.add(number_field::number(ui, v, 0.5, 0..=3000, ""));
    });
    field(ui, "Live for", "Random between these", &mut p.life, &normal.life, |ui, v| particle_range(ui, v, 0.02, " s"));
    field(ui, "Area", "The box they appear in", &mut p.area, &normal.area, |ui, v| xyz(ui, v, 0.02, 0.0..=500.0, " m"));
}

/// How they move (rows of a [`grid`]).
pub(crate) fn particle_movement_rows(ui: &mut egui::Ui, p: &mut Particles) {
    let normal = Particles::default();
    field(ui, "Speed", "Metres per second", &mut p.speed, &normal.speed, |ui, v| xyz(ui, v, 0.02, -100.0..=100.0, " m/s"));
    field(ui, "Spread", "Random extra speed", &mut p.spread, &normal.spread, |ui, v| {
        ui.add(number(ui, v, 0.01, 0.0..=100.0, " m/s"));
    });
    field(ui, "Gravity", "1 falls like a stone, below 0 rises", &mut p.gravity, &normal.gravity, |ui, v| {
        ui.add(number(ui, v, 0.01, -5.0..=5.0, ""));
    });
    field(ui, "Drag", "Slows down by itself", &mut p.drag, &normal.drag, |ui, v| {
        ui.add(number(ui, v, 0.01, 0.0..=20.0, ""));
    });
    field(ui, "Wander", "Drifts around", &mut p.wander, &normal.wander, |ui, v| {
        ui.add(number(ui, v, 0.01, 0.0..=20.0, ""));
    });
}

/// Whether they hit the level while playing and what they do then (rows of a [`grid`]):
/// Collides, On Hit (Bounce / Die), and a bounce's Bounciness and Friction, greyed out
/// unless they count. Unreal: Niagara's Collision module; Unity's Collision module.
pub(crate) fn particle_collision_rows(ui: &mut egui::Ui, p: &mut Particles) {
    use nos_engine::particles::{HitResponse, ParticleCollision};
    let normal = ParticleCollision::default();
    let c = &mut p.collision;
    let hint = "While playing, each one hits what's solid in the level (what blocks Sight rays, as physics.cast_ray): a ray a frame for each, so only where it's wanted";
    field(ui, "Collides", hint, &mut c.on, &normal.on, |ui, v| drop(ui.checkbox(v, "")));
    let (on, bounces) = (c.on, c.on && c.response == HitResponse::Bounce);
    field(ui, "On Hit", "What one does as it hits", &mut c.response, &normal.response, |ui, v| {
        ui.add_enabled_ui(on, |ui| {
            let name = |response: HitResponse| match response {
                HitResponse::Bounce => ("Bounce", "Comes off it, as its Bounciness and Friction say"),
                HitResponse::Die => ("Die", "Dies there: its Death starts what it starts then, as its Hit does"),
            };
            egui::ComboBox::from_id_salt("particle_on_hit").selected_text(name(*v).0).show_ui(ui, |ui| {
                for response in [HitResponse::Bounce, HitResponse::Die] {
                    let (shown, hint) = name(response);
                    if ui.radio(*v == response, shown).on_hover_text(hint).clicked() {
                        *v = response;
                    }
                }
            });
        });
    });
    let hint = "How fast it comes off, of how fast it hit: 0 stays on the surface, 1 comes off as fast";
    field(ui, "Bounciness", hint, &mut c.bounciness, &normal.bounciness, |ui, v| {
        ui.add_enabled_ui(bounces, |ui| ui.add(number(ui, v, 0.01, 0.0..=1.0, ""))).response.on_disabled_hover_text("For On Hit Bounce");
    });
    let hint = "How much of its speed along the surface it loses each time it hits: 0 slides on, 1 stops";
    field(ui, "Friction", hint, &mut c.friction, &normal.friction, |ui, v| {
        ui.add_enabled_ui(bounces, |ui| ui.add(number(ui, v, 0.01, 0.0..=1.0, ""))).response.on_disabled_hover_text("For On Hit Bounce");
    });
}

/// Where they're worked out (a row of a [`grid`]): Simulate On, a dropdown of Processor
/// and Graphics Card. Unreal: an emitter's Sim Target (CPU Sim / GPU Compute Sim).
pub(crate) fn particle_simulation_row(ui: &mut egui::Ui, p: &mut Particles) {
    use nos_engine::particles::SimulateOn;
    let name = |on: SimulateOn| match on {
        SimulateOn::Processor => ("Processor", "Each one worked out on the processor: everything an emitter can do, for up to a few thousand out at once"),
        SimulateOn::GraphicsCard => ("Graphics Card", "Worked out and drawn by the graphics card, for tens of thousands (rain, snow, dust): no Collision or Starts there"),
    };
    let hint = "Where its particles are worked out: the processor does everything, the graphics card many more";
    field(ui, "Simulate On", hint, &mut p.simulate_on, &SimulateOn::Processor, |ui, v| {
        egui::ComboBox::from_id_salt("particle_simulate_on").selected_text(name(*v).0).show_ui(ui, |ui| {
            for on in [SimulateOn::Processor, SimulateOn::GraphicsCard] {
                let (shown, hint) = name(on);
                if ui.radio(*v == on, shown).on_hover_text(hint).clicked() {
                    *v = on;
                }
            }
        });
    });
}

/// What's left out where particles are worked out on the graphics card, in plain words
/// for a note under Simulate On; `starts` for an emitter of a system, which can have them.
pub(crate) fn graphics_card_note(starts: bool) -> String {
    let most = nos_engine::particles::gpu::MOST_ON_GRAPHICS_CARD;
    let left_out = if starts { "Collision and Starts (its own, and others' of it) are left out there" } else { "Collision is left out there" };
    format!("On the graphics card: up to {most} out at once, not sorted from far to near, casting no shadow. {left_out}.")
}

/// How they look (rows of a [`grid`]); `colours` tells its two colour rows' pickers apart
/// from others'. Size and the colours are greyed out where keys over their life set them.
pub(crate) fn particle_look_rows(ui: &mut egui::Ui, p: &mut Particles, files: &Files, commands: &mut Commands, colours: [&str; 2]) {
    let normal = Particles::default();
    let (sized, coloured) = (p.size_over_life.is_empty(), p.color_over_life.is_empty());
    field(ui, "Size", "From the start to the end of its life", &mut p.size, &normal.size, |ui, v| {
        ui.add_enabled_ui(sized, |ui| particle_range(ui, v, 0.0, " m")).response.on_disabled_hover_text("Its keys over life set it");
    });
    field(ui, "First colour", "", &mut p.color, &normal.color, |ui, c| {
        ui.add_enabled_ui(coloured, |ui| rgba(ui, colours[0], c)).response.on_disabled_hover_text("Its keys over life set it");
    });
    field(ui, "Last colour", "", &mut p.end_color, &normal.end_color, |ui, c| {
        ui.add_enabled_ui(coloured, |ui| rgba(ui, colours[1], c)).response.on_disabled_hover_text("Its keys over life set it");
    });
    field(ui, "Picture", "", &mut p.texture, &None, |ui, t| {
        files.picker(ui, "particle_picture", t, ContentKind::Image, "Soft dot", commands);
    });
    field(ui, "Streaks", "Stretched along their way, for rain", &mut p.streak, &normal.streak, |ui, v| {
        ui.add(number(ui, v, 0.002, 0.0..=1.0, " s"));
    });
    field(ui, "Glows", "Off: the level's light falls on them", &mut p.glow, &normal.glow, |ui, v| {
        ui.checkbox(v, "");
    });
    field(ui, "Adds light", "Brightens what's behind it: fire, sparks", &mut p.add, &normal.add, |ui, v| {
        ui.checkbox(v, "");
    });
}

/// Buttons that fill in everything at once.
fn presets<T>(ui: &mut egui::Ui, value: &mut T, presets: &[(&str, fn() -> T)]) {
    // Not among the favourites (`details_view`): they're not a row.
    if !details_view::shows_extras(ui) {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (name, preset) in presets {
            if ui.button(*name).on_hover_text("Fills in all settings below").clicked() {
                *value = preset();
            }
        }
    });
}

/// A section's note under its rows (not among the favourites: `details_view`).
fn note(ui: &mut egui::Ui, text: &str) {
    if details_view::shows_extras(ui) {
        ui.small(text);
    }
}

pub(crate) fn grid(ui: &mut egui::Ui, name: &str, rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(name).num_columns(2).min_col_width(NAME_COLUMN).spacing([COLUMN_GAP, 5.0]).show(ui, rows);
}

/// Unreal's Transform rows: Location in metres, Rotation in degrees, Scale with
/// its lock (Keep Proportions, Unreal's Preserve Scale Ratio, kept while the editor runs). `locked` (the
/// Outliner's lock) greys out the values; `mobility` adds the Mobility row.
///
/// Gives true if the padlock changed the scale's other axes in proportion, so
/// other selected objects are scaled by as much ([`copy_changes_to`]).
fn transform_rows(ui: &mut egui::Ui, tf: &mut Transform, locked: bool, mobility: Option<&mut LevelObjectData>) -> bool {
    let mut in_proportion = false;
    grid(ui, "transform", |ui| {
        let any = f32::NEG_INFINITY..=f32::INFINITY;
        let values = |ui: &mut egui::Ui, v: &mut [f32; 3], speed: f64, unit: &'static str| {
            if locked {
                ui.disable();
            }
            xyz(ui, v, speed, any.clone(), unit);
        };
        let mut place = tf.translation.to_array();
        field(ui, "Location", "", &mut place, &[0.0; 3], |ui, v| values(ui, v, 0.05, " m"));
        tf.translation = place.into();

        let (y, x, z) = tf.rotation.to_euler(EulerRot::YXZ);
        // Without -0.0 and 89.99999.
        let mut turn = [x, y, z].map(|a| (a.to_degrees() * 1000.0).round() / 1000.0 + 0.0);
        let old = turn;
        field(ui, "Rotation", "", &mut turn, &[0.0; 3], |ui, v| values(ui, v, 0.5, "°"));
        if turn != old {
            let [x, y, z] = turn.map(f32::to_radians);
            tf.rotation = Quat::from_euler(EulerRot::YXZ, y, x, z);
        }

        let id = egui::Id::new(PRESERVE_SCALE_RATIO);
        let mut ratio: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
        let name = |ui: &mut egui::Ui| {
            ui.label("Scale");
            let (icon, hint) = if ratio {
                (icons::LOCK_SIMPLE, "Keep Proportions is on: changing one axis changes the others in proportion. Click to unlock")
            } else {
                (icons::LOCK_SIMPLE_OPEN, "Keep Proportions: lock to keep the scale's proportions when one axis changes")
            };
            let colour = if ratio { theme::TEXT } else { theme::TEXT_DIM };
            let lock = egui::Button::new(egui::RichText::new(icon).size(13.0).color(colour)).frame(false);
            if ui.add_enabled(!locked, lock).on_hover_text(hint).clicked() {
                ratio = !ratio;
            }
        };
        let old = tf.scale.to_array();
        let mut scale = old;
        let typed = field_with(ui, "Scale", name, &mut scale, &[1.0; 3], |ui, v| values(ui, v, 0.01, ""));
        ui.data_mut(|d| d.insert_temp(id, ratio));
        // Only an edit in a box; the reset arrow and the menu set the value as it is.
        if let Some(scaled) = (ratio && typed).then(|| keep_scale_ratio(old, scale)).flatten() {
            (scale, in_proportion) = (scaled, true);
        }
        tf.scale = scale.into();

        if let Some(object) = mobility {
            mobility_row(ui, object);
        }
    });
    in_proportion
}

/// The egui memory id of Scale's padlock (a `bool`), kept while the editor runs.
pub(crate) const PRESERVE_SCALE_RATIO: &str = "properties keep proportions";

/// Unreal's Preserve Scale Ratio: when one axis went from `old` to `new`, the
/// others change by as much. `None` (taken as typed, the others left alone) when
/// nothing or several axes changed (the reset arrow), or the axis was or became 0
/// (no proportion to keep; a drag through 0 doesn't squash the others).
fn keep_scale_ratio(old: [f32; 3], new: [f32; 3]) -> Option<[f32; 3]> {
    let changed: Vec<usize> = (0..3).filter(|&i| old[i] != new[i]).collect();
    let [axis] = changed[..] else { return None };
    if old[axis] == 0.0 || new[axis] == 0.0 {
        return None;
    }
    let ratio = new[axis] / old[axis];
    let mut scaled = old.map(|v| v * ratio);
    scaled[axis] = new[axis];
    Some(scaled)
}

/// Unreal's Mobility (`EComponentMobility`), for things with a surface. Static:
/// never moves while playing, gets baked light and casts baked shadows (our
/// `static_geometry`). Movable: lit live, can move and simulate physics.
/// Unreal's Stationary is only for lights; ours keep their own (Light section).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
enum Mobility {
    Static,
    Movable,
}

fn mobility_of(object: &LevelObjectData) -> Mobility {
    if object.static_geometry { Mobility::Static } else { Mobility::Movable }
}

/// Static turns physics off, as baked light would stay behind when it moves.
fn set_mobility(object: &mut LevelObjectData, mobility: Mobility) {
    object.static_geometry = mobility == Mobility::Static;
    if object.static_geometry {
        object.physics = None;
    }
}

/// The Mobility row, as Unreal's: a button for each, the chosen one lit. Not
/// greyed out by the Outliner's lock, which only keeps it from moving.
fn mobility_row(ui: &mut egui::Ui, object: &mut LevelObjectData) {
    if !has_surface(&object.kind) || !details_view::shows_row(ui, "Mobility", mobility_of(object) != Mobility::Movable) {
        return;
    }
    let name = ui.label("Mobility").on_hover_text("Whether it can move while playing, and so how it's lit");
    let mut chosen = mobility_of(object);
    theme::segmented(ui, &mut chosen, &[
        (Mobility::Static, "Static", "Never moves while playing: baked light and shadows (Build > Bake Lighting). Turns off Simulate physics"),
        (Mobility::Movable, "Movable", "Can move while playing and simulate physics: lit live, per vertex, no baked shadows"),
    ]);
    ui.end_row();
    let rect = row_rect(ui, name.rect);
    // A new object is Movable (`static_geometry` off).
    if let Some(pasted) = property_menu::row(ui, "Mobility", rect, &chosen, Some(&Mobility::Movable), true) {
        chosen = pasted;
    }
    if chosen != mobility_of(object) {
        set_mobility(object, chosen);
    }
}

/// The level's objects whose kind `fits`, as object pickers choose them: by
/// name, with their Outliner icon.
fn level_objects(world: &mut World, fits: impl Fn(&ObjectKind) -> bool) -> Vec<Candidate> {
    let mut objects = world.query::<(Entity, &Name, &LevelObject, Has<ActorData>)>();
    let mut found: Vec<Candidate> = objects
        .iter(world)
        .filter(|(_, _, object, _)| fits(&object.0))
        .map(|(entity, name, object, actor)| {
            let (icon, colour) = outliner::look_of(&object.0, actor);
            Candidate { entity, name: name.as_str().to_owned(), icon, colour, kind: String::new() }
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name).then(a.entity.cmp(&b.entity)));
    found
}

/// What `object` can be attached to (the level's objects but itself and what's attached
/// to it), the points of what it's attached to now, and whether its baked light can't
/// follow that ([`mobility_warning`]).
fn attach_choices(world: &mut World, object: Entity) -> (Vec<Candidate>, Vec<String>, bool) {
    let mut on_it = vec![object];
    let mut next = 0;
    while let Some(&at) = on_it.get(next) {
        let children = world.get::<Children>(at).map(|c| c.to_vec()).unwrap_or_default();
        on_it.extend(children.into_iter().filter(|c| world.get::<LevelObject>(*c).is_some()));
        next += 1;
    }
    let mut all = level_objects(world, |_| true);
    all.retain(|candidate| !on_it.contains(&candidate.entity));
    let to = world.get::<LevelAttach>(object).map(|attach| attach.to.clone());
    let parent = world.get::<ChildOf>(object).map(ChildOf::parent).filter(|p| world.get::<Name>(*p).map(Name::as_str) == to.as_deref());
    let points = parent.map(|parent| attach_points_of(world, parent)).unwrap_or_default();
    let warning = parent.is_some_and(|parent| mobility_warning(world, object, parent).is_some());
    (all, points, warning)
}

/// Whether volumetric fog can be seen anywhere in the level: an Effect Volume
/// sets some, and the project's quality for it isn't Off.
fn has_volumetric_fog(world: &mut World) -> bool {
    let set = |thickness: Option<f32>| thickness.is_some_and(|thickness| thickness > 0.0);
    let off = world.get_resource::<ProjectSettings>().is_some_and(|p| !p.rendering.volumetric_fog_quality.is_on());
    let volume = |kind: &ObjectKind| matches!(kind, ObjectKind::PostProcessVolume(volume) if volume.enabled && set(volume.picture.volumetric_fog));
    !off && world.query::<&LevelObject>().iter(world).any(|object| volume(&object.0))
}

/// Whether the class of `object` has a field that's an event call (or an array of
/// them), so Properties needs the events of the level's objects.
fn has_event_calls(world: &World, object: Entity) -> bool {
    if matches!(world.get::<LevelObject>(object), Some(LevelObject(ObjectKind::SequencePlayer(_)))) {
        return true; // its When Finished
    }
    let Some(actor) = world.get::<ActorData>(object) else { return false };
    world.get_resource::<ActorRegistry>().and_then(|classes| classes.0.get(&actor.class)).is_some_and(|class| !class.calls.is_empty())
}

/// The events each object of the level answers (`answered_by`), by its name: the
/// first of a name, as an event call's object is found by it.
fn object_events(world: &mut World) -> BTreeMap<String, Vec<EventInfo>> {
    let mut objects = world.query_filtered::<(Entity, &Name), With<LevelObject>>();
    let named: Vec<(Entity, String)> = objects.iter(world).map(|(e, name)| (e, name.as_str().to_owned())).collect();
    let mut events = BTreeMap::new();
    for (entity, name) in named {
        events.entry(name).or_insert_with(|| answered_by(world, entity));
    }
    events
}

/// Every object of the level as object pickers choose them, with its class
/// ("" for none), for class fields that name an object of a class.
fn class_objects(world: &mut World) -> Vec<(Candidate, String)> {
    let mut objects = world.query::<(Entity, &Name, &LevelObject, Option<&ActorData>)>();
    let mut found: Vec<(Candidate, String)> = objects
        .iter(world)
        .map(|(entity, name, object, actor)| {
            let (icon, colour) = outliner::look_of(&object.0, actor.is_some());
            let class = actor.map_or(String::new(), |a| a.class.clone());
            (Candidate { entity, name: name.as_str().to_owned(), icon, colour, kind: class.clone() }, class)
        })
        .collect();
    found.sort_by(|a, b| a.0.name.cmp(&b.0.name).then(a.0.entity.cmp(&b.0.entity)));
    found
}

/// The search box and the view options over the sections `all` draws, scrolled, with
/// the pinned rows at their top: Properties', and those of another `panel` with such
/// sections (Data Asset). Gives whether `all` did.
pub(crate) fn settings(
    ui: &mut egui::Ui,
    panel: &'static str,
    find: &mut String,
    options: &mut details_view::DetailsViewOptions,
    files: &Files,
    all: &mut impl FnMut(&mut Panel) -> bool,
) -> bool {
    let mut any = false;
    // As Unreal's: the search box, and at its right the settings button.
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            details_view::settings_button(ui, &mut options.only_modified);
            theme::search_field(ui, find, "Search settings", f32::INFINITY);
        });
    });
    ui.add_space(2.0);
    details_view::begin_in(ui.ctx(), panel, options);
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let find = find.trim().to_lowercase();
        // Unreal's Favorites, at the top: the favourite rows, still in their
        // own sections too.
        if details_view::has_favourites(ui.ctx()) {
            any |= favourites(ui, &find, files, all);
        }
        let mut panel = Panel { ui, find: find.clone(), files, shown: 0, pass: Pass::Sections };
        any |= all(&mut panel);
        match (panel.shown, find.is_empty(), options.only_modified) {
            (0, false, false) => drop(ui.weak("No setting with that name")),
            (0, false, true) => drop(ui.weak("No changed setting with that name (Only Changed Settings is on)")),
            (0, true, _) => drop(ui.weak("No setting differs from its default")),
            _ => {}
        }
    });
    details_view::end(ui.ctx(), options);
    any
}

/// Ready-made settings for [`PhysicsProp`]: friction, bounciness, kilograms per
/// cubic metre.
const STUFF: [(&str, f32, f32, f32); 6] = [
    ("Wood", 0.5, 0.15, 250.0),
    ("Metal", 0.35, 0.1, 900.0),
    ("Rubber", 1.0, 0.75, 300.0),
    ("Cardboard", 0.5, 0.05, 40.0),
    ("Glass", 0.3, 0.05, 500.0),
    ("Ice", 0.03, 0.05, 900.0),
];

pub(crate) struct Panel<'a, 'w> {
    ui: &'a mut egui::Ui,
    /// Only sections with this in their name or words, lowercase.
    find: String,
    files: &'a Files<'w>,
    /// The sections shown (in the Favorites section: with a favourite row).
    shown: usize,
    pass: Pass,
}

/// What [`Panel`]'s sections are drawn for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pass {
    /// Each with its title and rows.
    Sections,
    /// In Details' Favorites section: only their favourite rows, without
    /// their titles (`details_view::favourites_pass`).
    Favourites,
    /// Only counted: whether any favourite row shows, for the Favorites title.
    CountFavourites,
}

/// Every section of Details for `object`, in Unreal's order. Gives true if
/// Scale's padlock scaled it in proportion.
fn all_sections(panel: &mut Panel, object: &mut LevelObjectData, entity: Entity, world: &World, classes: &ActorRegistry, commands: &mut Commands) -> bool {
    let in_proportion = panel.transform(object);
    panel.shape(object);
    panel.model(object, commands);
    panel.material_slots(object, &nos_engine::material::own_slots(world, entity), commands);
    panel.material(object, commands);
    panel.texture_layers(object, world.get::<TextureLayersProblem>(entity), commands);
    panel.leaves(object);
    panel.sway(object, world.get::<SwayProblem>(entity));
    panel.copies(object, world.get::<ModelCopies>(entity), world.get::<SwayProblem>(entity));
    panel.light(object);
    panel.world_light(object, world.get_resource::<DayNow>().is_some_and(|day| day.0.is_some()));
    panel.sound(object, entity, commands);
    panel.sound_zone(object);
    panel.tv(object, commands);
    panel.camera(object);
    panel.sequence_player(object, entity, commands);
    panel.post_process(object, entity, commands);
    panel.post_process_volume(object);
    panel.bake_bounds(object);
    panel.navigation_bounds(object);
    panel.placed_widget(object);
    panel.sky(object, commands);
    panel.clouds(object);
    panel.particles(object, commands);
    panel.physics(object, commands);
    panel.collision(object, commands);
    panel.collision_volume(object);
    panel.rendering(object);
    // Low, as Unreal's Sockets (Parent Socket): the object's own settings first.
    panel.attach(object, commands);
    panel.tags(object, entity);
    panel.class(object, entity, classes, commands);
    panel.perception(object, classes);
    panel.animation(object, world, entity, commands);
    in_proportion
}

/// Unreal's Favorites section at the top of Details: the favourite rows of
/// every section `all` draws (`all_sections`), shown only if one is there
/// (the search and Show Only Modified Properties apply to it too). Its title's
/// Copy All and Paste All take its rows. Gives what `all` gives.
fn favourites(ui: &mut egui::Ui, find: &str, files: &Files, all: &mut impl FnMut(&mut Panel) -> bool) -> bool {
    details_view::favourites_pass(ui.ctx(), true);
    let mut count = Panel { ui: &mut *ui, find: find.to_owned(), files, shown: 0, pass: Pass::CountFavourites };
    all(&mut count);
    let mut in_proportion = false;
    if count.shown > 0 {
        const TITLE: &str = details_view::PINNED;
        let id = property_menu::begin_section(ui, TITLE);
        let header = theme::section(ui, TITLE, |ui| {
            in_proportion = all(&mut Panel { ui, find: find.to_owned(), files, shown: 0, pass: Pass::Favourites });
        });
        property_menu::end_section(ui, id, TITLE, &header);
    }
    details_view::favourites_pass(ui.ctx(), false);
    in_proportion
}

impl Panel<'_, '_> {
    /// `words`: what else the section can be found by. With Show Only Modified
    /// Properties on, or for the Favorites section, `add` is first run unseen
    /// to find whether a row of it shows (`details_view::section_shows`), so it
    /// may run several times in a frame.
    pub(crate) fn section(&mut self, title: &str, words: &str, mut add: impl FnMut(&mut egui::Ui, &Files<'_>)) {
        if !self.find.is_empty() && !title.to_lowercase().contains(&self.find) && !words.contains(&self.find) {
            return;
        }
        let files = self.files;
        if !details_view::section_shows(self.ui, title, |ui| add(ui, files)) {
            return;
        }
        self.shown += 1;
        match self.pass {
            Pass::CountFavourites => return,
            // Its favourite rows, under the Favorites title; its grids and
            // dropdowns told apart from another section's there.
            Pass::Favourites => return drop(self.ui.push_id(title, |ui| add(ui, files))),
            Pass::Sections => {}
        }
        let id = property_menu::begin_section(self.ui, title);
        let header = theme::section(self.ui, title, |ui| add(ui, self.files));
        property_menu::end_section(self.ui, id, title, &header);
    }

    /// True if Scale's padlock scaled it in proportion.
    fn transform(&mut self, object: &mut LevelObjectData) -> bool {
        let mut in_proportion = false;
        self.section("Transform", "location position rotation scale size ratio mobility static movable baked", |ui, _| {
            let locked = object.locked;
            if locked && details_view::shows_extras(ui) {
                ui.weak(format!("{}  Locked. Unlock it in the Scene panel.", icons::LOCK_SIMPLE));
            }
            let old = Transform::from(&object.transform);
            let mut new = old;
            in_proportion = transform_rows(ui, &mut new, locked, Some(object));
            if new != old {
                object.transform = (&new).into();
            }
        });
        in_proportion
    }

    /// What it's attached to in the level, so it moves with that (Unreal: attaching in
    /// the Outliner, and Sockets > Parent Socket): chosen, it stays where it is and its
    /// Transform is from there; its Attach Point keeps its Transform, from the point.
    fn attach(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        // A character's movement moves it.
        if matches!(object.kind, ObjectKind::Player) {
            return;
        }
        self.section("Attach", "attached to parent socket point bone empty follow", |ui, files| {
            grid(ui, "attach", |ui| {
                let mut to = object.attach.as_ref().map(|attach| attach.to.clone());
                let hint = "What it moves with: chosen, it stays where it is, its Transform from that one. Or drag it onto \
                    that one in Scene";
                field(ui, "Attached To", hint, &mut to, &None, |ui, v| {
                    files.object_picker(ui, "attach_to", v, "Object", "None", &files.attachable, commands);
                });
                match (to, &mut object.attach) {
                    (None, _) => object.attach = None,
                    (Some(to), Some(attach)) if attach.to == to => {}
                    (Some(to), _) => object.attach = Some(LevelAttach::to(to)),
                }
                let Some(attach) = &mut object.attach else { return };
                if files.attach_points.is_empty() && attach.point.is_empty() {
                    return;
                }
                let hint = "A bone, an empty or a point added in the Model tab of what it's attached to: it moves with that \
                    one, its Transform from there";
                field(ui, "Attach Point", hint, &mut attach.point, &String::new(), |ui, point| {
                    let shown = if point.is_empty() { "None" } else { point.as_str() };
                    egui::ComboBox::from_id_salt("attach_point").selected_text(shown).show_ui(ui, |ui| {
                        ui.selectable_value(point, String::new(), "None");
                        for name in &files.attach_points {
                            ui.selectable_value(point, name.clone(), name);
                        }
                    });
                });
            });
            if object.attach.is_some() && object.physics.is_some() && details_view::shows_extras(ui) {
                note(ui, "It simulates physics: it's let go of where it is as play starts.");
            }
            if object.attach.is_some() && files.attach_warning {
                let light = matches!(object.kind, ObjectKind::PointLight { .. } | ObjectKind::SpotLight { .. });
                note(ui, if light {
                    "A Baked light on a Movable object: its light stays where it was baked when that moves. Make that one \
                     Static, or this light Dynamic."
                } else {
                    "Static on a Movable object: its baked light and shadow stay where they were baked when that moves. \
                     Make that one Static, or this one Movable."
                });
            }
        });
    }

    fn shape(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::Primitive { shape, .. } = &mut object.kind else { return };
        self.section("Shape", "size radius height steps door window hole", |ui, _| {
            // Borrowed again: the section may be run twice (`section`).
            let shape = &mut *shape;
            let size = 0.01..=500.0;
            grid(ui, "shape", |ui| {
                // Its kind by name ("Sphere"), so a pasted name changes it.
                let mut kind = shape_name(shape).to_owned();
                field_row(ui, "Shape", "", |ui| drop(ui.label("Shape")), &mut kind, None, |ui, kind| {
                    egui::ComboBox::from_id_salt("shape_kind").selected_text(kind.as_str()).show_ui(ui, |ui| {
                        for new in shapes() {
                            ui.selectable_value(kind, shape_name(&new).to_owned(), shape_name(&new));
                        }
                    });
                });
                if kind != shape_name(shape) {
                    match shapes().into_iter().find(|new| shape_name(new) == kind) {
                        Some(new) => *shape = new,
                        None => property_menu::cannot_paste(ui.ctx(), "Shape", &kind),
                    }
                }
                // The sizes, each with the default of a new shape of its kind.
                let same = |new: &Shape| std::mem::discriminant(new) == std::mem::discriminant(shape);
                let normal = shapes().into_iter().find(same).unwrap_or_else(|| shape.clone());
                let length = |ui: &mut egui::Ui, label: &str, value: &mut f32, default: f32| {
                    field(ui, label, "", value, &default, |ui, v| {
                        ui.add(number(ui, v, 0.02, 0.01..=500.0, " m"));
                    });
                };
                let sized = |ui: &mut egui::Ui, value: &mut [f32; 3], default: [f32; 3]| {
                    field(ui, "Size", "", value, &default, |ui, v| xyz(ui, v, 0.02, size.clone(), " m"));
                };
                match (shape, normal) {
                    (Shape::Cuboid { size: s }, Shape::Cuboid { size: d }) | (Shape::Ramp { size: s }, Shape::Ramp { size: d }) => {
                        sized(ui, s, d);
                    }
                    (Shape::Plane { size: s, subdivisions }, Shape::Plane { size: d, subdivisions: normal }) => {
                        field(ui, "Size", "", s, &d, |ui, v| xyz(ui, v, 0.05, size.clone(), " m"));
                        field(ui, "Detail", "More points: smoother light and shadows", subdivisions, &normal, |ui, v| {
                            ui.add(number_field::number(ui, v, 1.0, 0..=200, ""));
                        });
                    }
                    (Shape::Sphere { radius }, Shape::Sphere { radius: d }) => length(ui, "Radius", radius, d),
                    (Shape::Capsule { radius, length: long }, Shape::Capsule { radius: r, length: l }) => {
                        length(ui, "Radius", radius, r);
                        length(ui, "Length", long, l);
                    }
                    (Shape::Cylinder { radius, height }, Shape::Cylinder { radius: r, height: h })
                    | (Shape::Cone { radius, height }, Shape::Cone { radius: r, height: h }) => {
                        length(ui, "Radius", radius, r);
                        length(ui, "Height", height, h);
                    }
                    (Shape::Stairs { size: s, steps }, Shape::Stairs { size: d, steps: normal }) => {
                        sized(ui, s, d);
                        field(ui, "Steps", "", steps, &normal, |ui, v| {
                            ui.add(number_field::number(ui, v, 0.1, 1..=64, ""));
                        });
                    }
                    (Shape::Torus { radius, thickness }, Shape::Torus { radius: r, thickness: t }) => {
                        length(ui, "Radius", radius, r);
                        length(ui, "Thickness", thickness, t);
                    }
                    (Shape::Pipe { radius, thickness, height }, Shape::Pipe { radius: r, thickness: t, height: h }) => {
                        length(ui, "Radius", radius, r);
                        length(ui, "Thickness", thickness, t);
                        length(ui, "Height", height, h);
                    }
                    (Shape::WallWithHole { size: s, hole, sill }, Shape::WallWithHole { size: d, hole: o, sill: f }) => {
                        sized(ui, s, d);
                        field(ui, "Opening", "", hole, &o, |ui, v| xyz(ui, v, 0.02, 0.0..=500.0, " m"));
                        field(ui, "Starts at", "0 is a door, 0.9 a window", sill, &f, |ui, v| {
                            ui.add(number(ui, v, 0.02, 0.0..=500.0, " m"));
                        });
                    }
                    _ => {}
                }
            });
        });
    }

    /// A placed model's file, as Unreal's Static Mesh section of a Static Mesh
    /// Actor; another file rebuilds the object ([`set_object`]).
    fn model(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        let ObjectKind::Model { path, autoplay, .. } = &mut object.kind else { return };
        self.section("Model", "mesh static mesh file glb gltf", |ui, files| {
            grid(ui, "model", |ui| {
                let mut chosen = Some(path.clone());
                // No default: a model always has a file.
                let hint = "The .glb file it shows. Something missing that Geometry Nodes put there in Blender? Export it with \
                    Data > Scene Graph > Geometry Nodes Instances on";
                field_row(ui, "Model", hint, |ui| drop(ui.label("Model").on_hover_text(hint)), &mut chosen, None, |ui, v| {
                    files.picker(ui, "model", v, ContentKind::Model, "None", commands);
                });
                // A model is never of none (its picker has no Clear).
                if let Some(new) = chosen.filter(|new| new != path) {
                    *path = new;
                    // The clips are the old file's.
                    *autoplay = None;
                }
            });
        });
    }

    /// The material files a shape's or model's slots show in place of their own, one row
    /// for each material its model has from Blender (`own`, with what each has of its own;
    /// Unreal: the Materials section of a Static Mesh Actor, its Override Materials). What
    /// a slot showing its own has can be made into a file shown there (Make a Material from
    /// This): it looks as it did.
    fn material_slots(&mut self, object: &mut LevelObjectData, own: &[(String, MaterialAsset)], commands: &mut Commands) {
        let shape = matches!(object.kind, ObjectKind::Primitive { .. });
        if !shape && !matches!(object.kind, ObjectKind::Model { .. }) {
            return;
        }
        // A model's are known once it's there; those set stay listed meanwhile.
        let mut slots: Vec<String> = own.iter().map(|(slot, _)| slot.clone()).collect();
        if shape && slots.is_empty() {
            slots.push(SHAPE_SLOT.to_owned());
        }
        for set in object.materials.keys() {
            if !slots.contains(set) {
                slots.push(set.clone());
            }
        }
        let name = object.name.clone();
        // Those showing their own: a shape's settings with its look's, a model's part's own
        // (its look stays on top).
        let made: Vec<(String, MaterialAsset)> = match shape {
            true => MaterialAsset::of_shape(&object.kind, &object.look).map(|made| (SHAPE_SLOT.to_owned(), made)).into_iter().collect(),
            false => own.to_vec(),
        };
        let made: Vec<_> = made.into_iter().filter(|(slot, _)| !object.materials.contains_key(slot)).collect();
        let mut make = None;
        self.section("Materials", "material slots override materials element file", |ui, files| {
            if slots.is_empty() {
                note(ui, "Its slots are listed once its model is there.");
            }
            grid(ui, "material slots", |ui| {
                for slot in &slots {
                    let mut chosen = object.materials.get(slot).cloned();
                    let before = chosen.clone();
                    let hint = if shape {
                        "The material file it shows, in place of its own settings (Material below)".to_owned()
                    } else {
                        format!("The material file its parts with Blender's material \"{slot}\" show in place of that one")
                    };
                    let own = if shape { "Its own settings" } else { "Its own (from Blender)" };
                    field(ui, slot, &hint, &mut chosen, &None, |ui, v| files.picker(ui, &format!("slot {slot}"), v, ContentKind::Material, own, commands));
                    if chosen != before {
                        match chosen {
                            Some(path) => drop(object.materials.insert(slot.clone(), path)),
                            None => drop(object.materials.remove(slot)),
                        }
                    }
                }
            });
            let hint = "Writes its colour, texture, tiling, movement and glow into a new material file in Materials/, shown in its \
                slot: other objects can use it too, and a change to the file changes them all";
            // One slot: this; a model's several, a button for each that shows its own.
            for (nth, (slot, _)) in made.iter().enumerate() {
                let label = if shape || own.len() < 2 { "Make a Material from This".to_owned() } else { format!("Make a Material from {slot}") };
                if ui.button(format!("{}  {label}", icons::SPARKLE)).on_hover_text(hint).clicked() {
                    make = Some(nth);
                }
            }
        });
        let Some((slot, material)) = make.map(|nth| made[nth].clone()) else { return };
        let file_name = if shape || own.len() < 2 { name } else { format!("{name} {slot}") };
        match crate::material_tab::write_new(&crate::ui::assets_root(), "Materials", &file_name, &material) {
            Ok(path) => {
                object.materials.insert(slot, path.clone());
                if shape {
                    object.look = MaterialAsset::left_of(&object.look);
                }
                commands.queue(move |world: &mut World| {
                    let state = &mut world.resource_mut::<EditorState>().into_inner();
                    state.content.look_again();
                    state.toasts.info(format!("Made {path}"));
                });
            }
            Err(why) => commands.queue(move |world: &mut World| {
                world.resource_mut::<EditorState>().toasts.fail(why);
            }),
        }
    }

    fn material(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        let look = &mut object.look;
        let normal = Look::default();
        let model = matches!(object.kind, ObjectKind::Model { .. });
        // A shape has its own colour and texture; a model gets another one.
        let (color, texture, (glow, glow_brightness), none) = match &mut object.kind {
            ObjectKind::Primitive { color, texture, glow, glow_brightness, .. } => (color, texture, (glow, glow_brightness), "None"),
            ObjectKind::Model { .. } => (&mut look.tint, &mut look.texture, (&mut look.glow, &mut look.glow_brightness), "Its own"),
            _ => return,
        };
        // A shape showing a material file: its colour, texture and glow are the file's.
        let file = object.materials.get(SHAPE_SLOT).filter(|_| !model).cloned();
        self.section("Material", "colour color texture tint tiling glow brightness transparent see-through scroll", |ui, files| {
            if let Some(file) = &file {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("Its colour, texture and glow are those of {}.", shown_name(file, Some(ContentKind::Material)))).color(theme::TEXT_DIM));
                    if ui.button(format!("{}  Open", ContentKind::Material.icon())).on_hover_text(format!("{file}, in the Material tab")).clicked() {
                        let file = file.clone();
                        commands.queue(move |world: &mut World| crate::content::open_asset(world, &file));
                    }
                });
                grid(ui, "material", |ui| {
                    field(ui, "Tiling", "How often its material's texture repeats, times what the file says", &mut look.tiling, &normal.tiling, |ui, t| {
                        xyz(ui, t, 0.02, 0.01..=200.0, "");
                    });
                    field(ui, "Moves", "Textures per second, added to how its material moves", &mut look.scroll, &normal.scroll, |ui, s| {
                        xyz(ui, s, 0.01, -20.0..=20.0, " /s");
                    });
                });
                return;
            }
            grid(ui, "material", |ui| {
                field(ui, "Colour", "Multiplied with the texture", color, &normal.tint, |ui, c| rgb(ui, "material_colour", c));
                // As shown, in per cent (copied and pasted so too).
                let mut see_through = (1.0 - color[3]) * 100.0;
                let old = see_through;
                field(ui, "See-through", "Needs no baked light: set Mobility (Transform) to Movable for glass", &mut see_through, &0.0, |ui, v| {
                    ui.add(number_field::slider(ui, v, 0.0..=100.0, "%").fixed_decimals(0));
                });
                if see_through != old {
                    color[3] = 1.0 - see_through.clamp(0.0, 100.0) / 100.0;
                }
                field(ui, "Texture", "Images in assets/. You can also drag one from Assets onto the object", texture, &None, |ui, t| {
                    files.picker(ui, "texture", t, ContentKind::Image, none, commands);
                });
                field(ui, "Tiling", "How often the texture repeats", &mut look.tiling, &normal.tiling, |ui, t| {
                    xyz(ui, t, 0.02, 0.01..=200.0, "");
                });
                field(ui, "Moves", "Textures per second: water, a conveyor belt", &mut look.scroll, &normal.scroll, |ui, s| {
                    xyz(ui, s, 0.01, -20.0..=20.0, " /s");
                });
                field(ui, "Glows", "Full brightness in the dark. Place a light next to it to light the room", glow, &false, |ui, g| {
                    ui.checkbox(g, "");
                });
                // A model can have glowing parts of its own.
                if !*glow && !model {
                    return;
                }
                let hint = "How bright what glows is when lit per pixel, a model's own glowing parts too: above 1 it's brighter \
                    than the screen shows, with a glow around it (Bloom). Lit per vertex it's as bright as its colour";
                field(ui, "Glow brightness", hint, glow_brightness, &1.0, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=MOST_GLOW_BRIGHTNESS, ""));
                });
            });
        });
    }

    /// Textures blended over a shape's or model's own where they're painted in
    /// Blender (Unreal: the layers of a landscape material).
    fn texture_layers(&mut self, object: &mut LevelObjectData, problem: Option<&TextureLayersProblem>, commands: &mut Commands) {
        if !matches!(object.kind, ObjectKind::Primitive { .. } | ObjectKind::Model { .. }) {
            return;
        }
        let layers = &mut object.look.layers;
        self.section("Texture Layers", "material texture layers blend paint painted red green blue mask weights ground terrain landscape grass dirt tiling", |ui, files| {
            grid(ui, "texture_layers", |ui| {
                let rows = [
                    ("Painted red", "Red tiling", &mut layers.red),
                    ("Painted green", "Green tiling", &mut layers.green),
                    ("Painted blue", "Blue tiling", &mut layers.blue),
                ];
                for (name, tiling_name, layer) in rows {
                    let hint = "The texture shown where this colour is painted in Blender, in the mesh's Color Attribute or in the Mask \
                        below; black shows the object's own (Material > Texture)";
                    field(ui, name, hint, &mut layer.texture, &None, |ui, t| {
                        files.picker(ui, name, t, ContentKind::Image, "None", commands);
                    });
                    if layer.texture.is_some() {
                        field(ui, tiling_name, "How often it repeats, times the mesh's UV map", &mut layer.tiling, &[1.0; 2], |ui, t| {
                            xyz(ui, t, 0.02, 0.01..=200.0, "");
                        });
                    }
                }
                let hint = "An image painted in red, green and blue, stretched once over the mesh's UV map. None reads the mesh's own \
                    painted colours";
                field(ui, "Mask", hint, &mut layers.mask, &None, |ui, m| {
                    files.picker(ui, "mask", m, ContentKind::Image, "Vertex colours", commands);
                });
            });
            if let Some(TextureLayersProblem(problem)) = problem.filter(|_| details_view::shows_extras(ui)) {
                let text = format!("{}  Can't be shown: {problem}", icons::WARNING);
                ui.add(egui::Label::new(egui::RichText::new(text).color(theme::STOP)).wrap());
            }
        });
    }

    /// How the leaves, grass and other thin parts of a shape or model are lit and
    /// drawn (Unreal: Two Sided and the normals of a foliage material, a texture's
    /// Scale Mips for Alpha Coverage).
    fn leaves(&mut self, object: &mut LevelObjectData) {
        if !matches!(object.kind, ObjectKind::Primitive { .. } | ObjectKind::Model { .. }) {
            return;
        }
        let leaves = &mut object.look.leaves;
        self.section("Leaves", LEAF_WORDS, |ui, _| grid(ui, "leaves", |ui| leaf_rows(ui, "leaves", leaves)));
    }

    /// How a shape or model moves in the level's wind (Unreal: Simple Grass Wind in
    /// its material).
    fn sway(&mut self, object: &mut LevelObjectData, problem: Option<&SwayProblem>) {
        if !matches!(object.kind, ObjectKind::Primitive { .. } | ObjectKind::Model { .. }) {
            return;
        }
        let sway = &mut object.look.sway;
        self.section("Wind", "wind sway sways swing swings grass plants trees foliage leaves painted move", |ui, _| {
            grid(ui, "sway", |ui| sway_rows(ui, sway));
            sway_problem(ui, problem.and_then(|problem| problem.of(None)));
        });
    }

    /// Meshes a model has many copies of, scattered in Blender: a section for each
    /// (Unreal: the settings of a foliage type, or of an instanced static mesh).
    /// Only an edit writes to the object: what's set stays as it is when looked at.
    fn copies(&mut self, object: &mut LevelObjectData, found: Option<&ModelCopies>, problem: Option<&SwayProblem>) {
        for kind in found.into_iter().flat_map(|found| &found.0) {
            let mut choices = CopyChoices(object.copies.clone());
            let mut set = choices.of(&kind.mesh);
            let before = set.clone();
            let normal = CopySettings { mesh: kind.mesh.clone(), ..default() };
            let title = format!("Copies of {}", kind.mesh);
            self.section(&title, "copies scatter grass plants trees foliage instances cull distance hide far solid collision shadow wind sway sways swings painted leaves lit both sides two-sided normals full", |ui, _| {
                note(ui, &format!("{} in the model.", kind.count));
                grid(ui, &title, |ui| {
                    let hint = "Fast, for grass, plants and trees: each gets one colour of baked light. Off: each is a part of its \
                        own, with baked light at every corner, and solid: for a row of pillars. Shown after Build > Bake Lighting";
                    field(ui, "Draw together", hint, &mut set.together, &normal.together, |ui, v| drop(ui.checkbox(v, "")));
                    if !set.together {
                        return;
                    }
                    let mut hides = set.hide.is_some();
                    let hint = "They thin out further from the camera, until none are left. Faster, and calmer to look at";
                    field(ui, "Thin out far away", hint, &mut hides, &false, |ui, v| drop(ui.checkbox(v, "")));
                    if hides != set.hide.is_some() {
                        set.hide = hides.then(HideDistance::default);
                    }
                    if let Some(hide) = &mut set.hide {
                        let was = *hide;
                        let normal = HideDistance::default();
                        field(ui, "All shown to", "All of them are there up to this far from the camera", &mut hide.from, &normal.from, |ui, v| {
                            ui.add(number(ui, v, 0.2, 0.0..=10_000.0, " m"));
                        });
                        field(ui, "None beyond", "None are there further than this", &mut hide.gone, &normal.gone, |ui, v| {
                            ui.add(number(ui, v, 0.2, 0.0..=10_000.0, " m"));
                        });
                        keep_in_order(hide, was);
                    }
                    let hint = "They cast shadows if the object does (Rendering > Blocks light). Baked, those smaller than a \
                        metre cast none: the ground isn't lit finely enough to show it";
                    field(ui, "Cast shadows", hint, &mut set.casts_shadow, &normal.casts_shadow, |ui, v| drop(ui.checkbox(v, "")));
                    let normal = kind.is_solid_unless_set();
                    let mut on = set.solid.unwrap_or(normal);
                    let was = on;
                    let hint = "Things bump into them. Unless set, on, but off where the whole mesh has a cut-out or see-through \
                        material, as grass has. Off for thousands of small things such as pebbles: each 1,000 solid ones \
                        cost about half a millisecond a frame while playing. A physics object has the shape of all its \
                        parts, whatever this says. View Mode > Collision shows it";
                    field(ui, "Solid", hint, &mut on, &normal, |ui, v| drop(ui.checkbox(v, "")));
                    if on != was {
                        set.solid = (on != normal).then_some(on);
                    }
                    let mut own = set.leaves.is_some();
                    let hint = "How they're lit and drawn is set here. Off: as the object, Leaves above";
                    field(ui, "Leaves of their own", hint, &mut own, &false, |ui, v| drop(ui.checkbox(v, "")));
                    if own != set.leaves.is_some() {
                        set.leaves = own.then_some(object.look.leaves);
                    }
                    if let Some(leaves) = &mut set.leaves {
                        leaf_rows(ui, &title, leaves);
                    }
                    let mut own = set.sway.is_some();
                    let hint = "How they move in the wind is set here, each held at its own foot: for what stands on the ground by \
                        itself, as grass and trees do. Off: they move as parts of the whole object, Wind above, as leaves on \
                        their tree; the ground they stand on would then sway with them";
                    field(ui, "Sway of their own", hint, &mut own, &false, |ui, v| drop(ui.checkbox(v, "")));
                    if own != set.sway.is_some() {
                        set.sway = own.then_some(object.look.sway).map(|sway| if sway.is_on() { sway } else { Sway { distance: 0.1, ..sway } });
                    }
                    if let Some(sway) = &mut set.sway {
                        sway_rows(ui, sway);
                    }
                });
                if set.together && set.sway.is_some() {
                    sway_problem(ui, problem.and_then(|problem| problem.of(Some(&kind.mesh))));
                }
            });
            if set != before {
                choices.set(set);
                object.copies = choices.0;
            }
        }
    }

    fn light(&mut self, object: &mut LevelObjectData) {
        self.light_noted(object, None);
    }

    /// [`Self::light`], with `said` under its rows (a component's: how it lights on its object).
    pub(crate) fn light_noted(&mut self, object: &mut LevelObjectData, said: Option<&str>) {
        let flicker = &mut object.flicker;
        let title = match &object.kind {
            ObjectKind::SpotLight { .. } => "Spot light",
            ObjectKind::PointLight { .. } => "Point / tube light",
            _ => return,
        };
        let kind = &mut object.kind;
        let finds_advanced = !self.find.is_empty() && "advanced shadow offset on slopes bias".contains(&self.find);
        self.section(title, "colour color intensity brightness range cone tube length shadows fog glow volumetric fades evenly inverse squared falloff mobility baked dynamic flicker warmth temperature kelvin fade curve exponent shine specular scale bounce indirect bulb size source radius soft shadow offset on slopes bias cast groups lighting channels advanced", |ui, files| {
            let is_point = matches!(kind, ObjectKind::PointLight { .. });
            grid(ui, "light", |ui| {
                let (ObjectKind::PointLight { color, intensity, range, mode, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadows_in_fog, warmth, colour_from_warmth, groups, .. }
                | ObjectKind::SpotLight { color, intensity, range, mode, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadows_in_fog, warmth, colour_from_warmth, groups, .. }) = kind
                else {
                    return;
                };
                field(ui, "Colour", "", color, &[1.0, 0.85, 0.6], |ui, c| rgb(ui, "light_colour", c));
                let hint = "It shines its Colour times the colour of its Warmth, in both lighting methods";
                field(ui, "Colour from warmth", hint, colour_from_warmth, &false, |ui, v| {
                    ui.checkbox(v, "");
                });
                let on = *colour_from_warmth;
                let hint = "Its colour in kelvin, with Colour from warmth: a candle about 1900 K, an old bulb 2700 K, \
                    a tube 4000 K, 6500 K white, moonlight about 8000 K";
                field_where(ui, on, "Warmth", hint, warmth, &WHITE_WARMTH, |ui, v| {
                    ui.add(number(ui, v, 10.0, LEAST_WARMTH..=MOST_WARMTH, " K").max_decimals(0));
                });
                field(ui, "Brightness", "", intensity, &1.5, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=50.0, ""));
                });
                field(ui, "Reach", "", range, &6.0, |ui, v| {
                    ui.add(number(ui, v, 0.05, 0.1..=500.0, " m"));
                });
                let hint = "When lit per pixel: the light fades evenly to its Reach, as when lit per vertex. Off: as a real \
                    lamp's, very bright close to it. For a light that shines on things right in front of it";
                field(ui, "Fades evenly", hint, fades_evenly, &false, |ui, v| {
                    ui.checkbox(v, "");
                });
                let [fades, shines, bounces] = light_settings_used(files.lighting, is_point, *mode, *fades_evenly);
                let hint = "How fast the light dies off toward its Reach: 2 as usual, 1 slowly, 8 close to the light only. When lit \
                    per pixel, only with Fades evenly";
                field_where(ui, fades, "Fade curve", hint, fade_curve, &FADE_CURVE, |ui, v| {
                    ui.add(number(ui, v, 0.02, LEAST_FADE_CURVE..=MOST_FADE_CURVE, ""));
                });
                let hint = "How strong its shiny spots are, when lit per pixel (per vertex there are none): 0 for none, a flat \
                    matte look, 1 as a real light's";
                field_where(ui, shines, "Shine", hint, shine, &1.0, |ui, v| {
                    ui.add(number(ui, v, 0.01, 0.0..=MOST_SHINE, ""));
                });
                let hint = "How much of its light comes back from the walls and floor: 0 none, 1 as a real light's. Baked when lit \
                    per vertex (a Dynamic light has none). When lit per pixel only a point light's shows, a spot light's doesn't yet";
                field_where(ui, bounces, "Bounce", hint, bounce, &1.0, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=MOST_BOUNCE, ""));
                });
                let used = ShadowSettingsUsed::new(files, *shadows, *fog_glow);
                let hint = "How big what shines is, metres across, when lit per pixel: 0 is a point, a bulb about 0.1, a lampshade \
                    0.4. Bigger has softer shadow edges, the more so the further from what casts them, and wider shiny spots. Soft \
                    edges take the graphics card longer; with Shadow Quality Low they stay hard, and in volumetric fog always";
                field_where(ui, used.bulb_size, "Bulb size", hint, bulb_size, &0.0, |ui, v| {
                    ui.add(number(ui, v, 0.005, 0.0..=MOST_BULB_SIZE, " m"));
                });
                field(ui, "Flickers", "Only dynamic light can: choose Dynamic or Both", flicker, &false, |ui, v| {
                    ui.checkbox(v, "");
                });
                let hint = "Things cast shadows in its light: baked when lit per vertex (dynamic light never casts any), \
                    in real time when lit per pixel (a tube's from its middle; Project Settings > Rendering > Shadow Quality). \
                    Off: a fill light that goes through everything";
                field(ui, "Shadows", hint, shadows, &true, |ui, v| {
                    ui.checkbox(v, "");
                });
                let hint = "How much its light shows in volumetric fog, when lit per pixel: 1 as bright as it is, 0 not at all. \
                    The fog itself: Volumetric fog in Effect Volumes";
                field(ui, "Fog glow", hint, fog_glow, &1.0, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=MOST_FOG_GLOW, ""));
                });
                let hint = "Its shadows cut its light in volumetric fog too, when lit per pixel: shafts and dark gaps. Off saves time \
                    where nobody sees them; its light in the fog then goes through things";
                field_where(ui, used.in_fog, "Shadows in fog", hint, shadows_in_fog, &true, |ui, v| {
                    ui.checkbox(v, "");
                });
                let hint = "Baked: soft shadows, can't change while playing. Dynamic: can move, flicker and be switched, no shadows \
                    lit per vertex";
                field(ui, "Mobility", hint, mode, &LightMobility::Baked, |ui, mode| {
                    egui::ComboBox::from_id_salt("mobility").selected_text(format!("{mode:?}")).show_ui(ui, |ui| {
                        for choice in [LightMobility::Baked, LightMobility::Dynamic, LightMobility::Both] {
                            ui.selectable_value(mode, choice, format!("{choice:?}"));
                        }
                    });
                });
                // Under it, what it says of it (not among the favourites).
                if let Some(said) = said.filter(|_| details_view::shows_extras(ui)) {
                    ui.label("");
                    ui.add(egui::Label::new(egui::RichText::new(said).small().color(theme::WARNING)).wrap());
                    ui.end_row();
                }
                let hint = "It lights only objects that share one of these groups with it (their Light groups, under Rendering), in \
                    both lighting methods. Every light and object is in group 1 unless set; in none it lights nothing. Objects in \
                    other groups still stop its light, leaving a shadow, and volumetric fog shows it whatever its groups. What its \
                    light brings back from the walls when baked goes to everything";
                field(ui, "Light groups", hint, groups, &LightGroups::default(), light_groups);
                // A light is a bulb, a tube or a cone.
                match kind {
                    ObjectKind::SpotLight { angle, .. } => field(ui, "Cone", "", angle, &35.0, |ui, v| {
                        ui.add(number(ui, v, 0.5, 1.0..=89.0, "°"));
                    }),
                    ObjectKind::PointLight { length, .. } => {
                        field(ui, "Tube length", "0 is a bulb. Along the X axis", length, &0.0, |ui, v| {
                            ui.add(number(ui, v, 0.02, 0.0..=MOST_TUBE_LENGTH, " m"));
                        });
                    }
                    _ => {}
                }
            });
            advanced(ui, finds_advanced, |ui| grid(ui, "light advanced", |ui| {
                let (ObjectKind::PointLight { shadows, fog_glow, shadow_offset, shadow_offset_on_slopes, .. }
                | ObjectKind::SpotLight { shadows, fog_glow, shadow_offset, shadow_offset_on_slopes, .. }) = kind
                else {
                    return;
                };
                let used = ShadowSettingsUsed::new(files, *shadows, *fog_glow).offsets;
                let (usual, usual_on_slopes) =
                    if is_point { (SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES) } else { (SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES) };
                let hint = "Where its shadows start, towards the light, when lit per pixel: more if lit surfaces are speckled, less if \
                    shadows don't touch what casts them. Moves its shadows in volumetric fog too";
                field_where(ui, used, "Shadow offset", hint, shadow_offset, &usual, |ui, v| {
                    ui.add(number(ui, v, 0.002, 0.0..=MOST_SHADOW_OFFSET, " m").max_decimals(3));
                });
                let hint = "As Shadow offset, off the surface the way it faces, in pixels of the shadow map from corner to corner (1.4 \
                    of their sides): more if surfaces its light only grazes are striped. Does nothing in volumetric fog";
                field_where(ui, used, "Shadow offset on slopes", hint, shadow_offset_on_slopes, &usual_on_slopes, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=MOST_SHADOW_OFFSET_ON_SLOPES, " px"));
                });
            }));
            note(ui, "After changing a baked light: Build > Bake Lighting.");
        });
    }

    fn sound(&mut self, object: &mut LevelObjectData, entity: Entity, commands: &mut Commands) {
        let ObjectKind::Sound(source) = &mut object.kind else { return };
        self.section("Sound", "volume pitch loop attenuation fade group", |ui, files| {
            sound_settings(ui, source, &files.sounds, &files.sound_groups, &files.library, entity, commands);
        });
    }

    fn sound_zone(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::SoundZone(zone) = &mut object.kind else { return };
        self.section("Sound zone", "reverb echo room size ambience outside", |ui, _| {
            let size = zone.size;
            presets(ui, zone, &[
                ("Living room", SoundZone::living_room), ("Bathroom", SoundZone::bathroom),
                ("Corridor", SoundZone::corridor), ("Cellar", SoundZone::cellar), ("Hall", SoundZone::hall),
            ]);
            // That's about the room, not how it sounds.
            zone.size = size;
            let normal = SoundZone::default();
            grid(ui, "sound_zone", |ui| {
                field(ui, "Size", "The box; make it as big as the room", &mut zone.size, &normal.size, |ui, v| xyz(ui, v, 0.02, 0.1..=500.0, " m"));
                field(ui, "Edge", "Fades in over this distance outside the box", &mut zone.edge, &normal.edge, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.01..=50.0, " m"));
                });
                field(ui, "Echo", "How loud it is", &mut zone.reverb, &normal.reverb, part);
                field(ui, "Length", "How long it lasts: a cupboard or a church", &mut zone.room, &normal.room, part);
                field(ui, "Softness", "0 is tiles, 1 is carpet and curtains", &mut zone.soft, &normal.soft, part);
                field(ui, "From outside", "How loud sounds outside the box are when you're in it: rain and wind", &mut zone.outside, &normal.outside, part);
            });
        });
    }

    fn tv(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        let ObjectKind::Tv { video, camera } = &mut object.kind else { return };
        self.section("TV", "video screen monitor security camera feed", |ui, files| {
            grid(ui, "tv", |ui| {
                field(ui, "Camera", "Shows what this Camera object sees, instead of a video", camera, &None, |ui, v| {
                    files.object_picker(ui, "tv_camera", v, "Camera", "None, play the video", &files.cameras, commands);
                });
                if camera.is_none() {
                    field(ui, "Video", "Files in assets/", video, &None, |ui, v| {
                        files.picker(ui, "video", v, ContentKind::Video, "Test pattern", commands);
                    });
                }
            });
            if files.cameras.is_empty() {
                note(ui, "Add > Things > Security Camera, then choose it here.");
            }
        });
    }

    fn camera(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::Camera(camera) = &mut object.kind else { return };
        self.section("Camera", "security cctv lens fov field of view resolution letterbox aspect ratio cinematic", |ui, _| {
            let normal = SecurityCamera::default();
            grid(ui, "camera", |ui| {
                field(ui, "Field of view", "Degrees from top to bottom; more sees more of the room", &mut camera.fov, &normal.fov, |ui, v| {
                    ui.add(number(ui, v, 0.2, 10.0..=150.0, "°"));
                });
                field(ui, "Sharpness", "Pixels across. Old cameras are blurry", &mut camera.width, &normal.width, |ui, v| {
                    ui.add(number_field::number(ui, v, 1.0, 32..=640, " px"));
                });
                field(ui, "Distance", "How far it sees", &mut camera.far, &normal.far, |ui, v| {
                    ui.add(number(ui, v, 0.2, 1.0..=500.0, " m"));
                });
                let hint = "When the player sees through it (a cutscene's camera cut, camera.see_through), \
                            black bars hold the screen to its aspect ratio";
                field(ui, "Letterbox", hint, &mut camera.letterbox, &normal.letterbox, |ui, v| {
                    drop(ui.checkbox(v, ""))
                });
                let held = camera.letterbox;
                let hint = "Width over height with Letterbox: 2.39 for wide film, 1.78 for 16:9";
                field(ui, "Aspect ratio", hint, &mut camera.aspect_ratio, &normal.aspect_ratio, |ui, v| {
                    ui.add_enabled(held, number(ui, v, 0.01, 0.5..=4.0, ""));
                });
            });
            if details_view::shows_extras(ui) {
                ui.small("It looks along the blue arrow. Show it on a TV: TV > Camera.");
                ui.add_space(4.0);
            }
        });
    }

    /// A Sequence Player's sequence and how it plays (Unreal: a Level Sequence Actor's
    /// Level Sequence, Auto Play, Loop), and the events it sends as it finishes
    /// (Unreal: its `OnFinished`, here as an object's event calls).
    fn sequence_player(&mut self, object: &mut LevelObjectData, entity: Entity, commands: &mut Commands) {
        let ObjectKind::SequencePlayer(placed) = &mut object.kind else { return };
        let words = "sequence player cutscene cinematic play on start auto play loop finished events timeline";
        self.section("Sequence Player", words, |ui, files| {
            let normal = PlacedSequence::default();
            grid(ui, "sequence_player", |ui| {
                let hint = "The sequence it plays: its camera cuts, moves, clips, sounds, subtitle lines and events";
                field(ui, "Sequence", hint, &mut placed.sequence, &normal.sequence, |ui, v| {
                    let choice = Choice { kind: ContentKind::Sequence, none: "None", files: files.of_kind(ContentKind::Sequence), required: false, data_kind: "" };
                    asset_picker_text(ui, "sequence player", v, choice, &files.library, commands);
                });
                let hint = "Plays it as play starts. Else it waits to be sent play (by a zone, a switch, events.send)";
                field(ui, "Play on Start", hint, &mut placed.play_on_start, &normal.play_on_start, |ui, v| drop(ui.checkbox(v, "")));
                let hint = "At its end it goes round from its start again, and never finishes";
                field(ui, "Loop", hint, &mut placed.looping, &normal.looping, |ui, v| drop(ui.checkbox(v, "")));
                if details_view::shows_row(ui, "When Finished", !placed.when_finished.is_empty()) {
                    let mut items: Vec<CallValue> = placed.when_finished.iter().map(CallValue::of_call).collect();
                    let hint = "Events it sends as its sequence finishes (or is skipped), each to an object of the level, \
                                as an event call does: not when it's stopped, nor while it loops";
                    let calls = Array { id: "when_finished", of: egui::Id::new(entity), label: "When Finished", hint, enabled: true, default: &[], new: CallValue::default(), within: None };
                    let mut index = 0;
                    let changed = array_field::array_with_children(
                        ui,
                        calls,
                        &mut items,
                        |ui, id, call| {
                            ui.push_id(id, |ui| beside_resets(ui, |ui| call_object_picker(ui, &format!("when_finished {id:?}"), call, files, commands)));
                        },
                        |ui, id, call| {
                            event_row(ui, id, &format!("event when_finished,{index}"), call, files, true);
                            index += 1;
                        },
                    );
                    if changed {
                        placed.when_finished = items.into_iter().map(CallValue::call).collect();
                    }
                }
            });
            // Unreal: a Level Sequence Actor's Open Level Sequence.
            if !placed.sequence.is_empty() {
                let file = placed.sequence.clone();
                let open = ui.button(format!("{}  Open in Timeline", icons::FILM_STRIP)).on_hover_text("Opens its sequence in the Timeline tab");
                if open.clicked() {
                    commands.queue(move |world: &mut World| crate::timeline::open(world, &file));
                }
            }
            if details_view::shows_extras(ui) {
                ui.small("Send it play, pause, stop or skip from an event call.");
                ui.add_space(4.0);
            }
        });
    }

    /// Unreal's Post Process > Rendering Features > Post Process Materials on
    /// a camera or a Post Process Volume: its screen effects, an array of a
    /// shader and its weight, each with its shader's settings under it.
    fn post_process(&mut self, object: &mut LevelObjectData, entity: Entity, commands: &mut Commands) {
        let (effects, hint) = match &mut object.kind {
            ObjectKind::Camera(camera) => (
                &mut camera.effects,
                "Shaders run over its picture in this order, each mixed in by its weight, with its settings. \
                 Game code changes them while playing (screen.add_effect)",
            ),
            ObjectKind::PostProcessVolume(volume) => (
                &mut volume.effects,
                "Shaders run over the picture of a view inside the box, in this order, each mixed in by its \
                 weight, with its settings",
            ),
            _ => return,
        };
        let words = "screen effects post process materials rendering shader effect weight";
        self.section("Screen Effects", words, |ui, files| {
            grid(ui, "post_process", |ui| {
                const LABEL: &str = "Effects";
                if !details_view::shows_row(ui, LABEL, !effects.is_empty()) {
                    return;
                }
                let new = ScreenEffect::default();
                let materials = Array { id: "post_process_materials", of: egui::Id::new(entity), label: LABEL, hint, enabled: true, default: &[], new, within: None };
                array_field::array_with_children(
                    ui,
                    materials,
                    effects,
                    |ui, id, effect| effect_row(ui, id, effect, files, commands),
                    |ui, id, effect| effect_settings(ui, id, effect, files),
                );
            });
            note(ui, "Shaders are .wgsl files in assets/.");
        });
    }

    /// A Bake Bounds' box (Unreal: a Lightmass Importance Volume's brush).
    fn bake_bounds(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::BakeBounds(bounds) = &mut object.kind else { return };
        let normal = BakeBounds::default();
        self.section("Bake Bounds", "bake bounds lightmap light probes bounce size box", |ui, _| {
            grid(ui, "bake_bounds", |ui| {
                let hint = "The box, turned and moved with it: put it round where play is. Lit per pixel, the next Bake Lighting \
                    fills it with light probes and gathers bounced light only in it (outside, lightmaps get their direct light \
                    alone), which makes the bake quicker. A level without one bakes everywhere";
                field(ui, "Size", hint, &mut bounds.size, &normal.size, |ui, v| xyz(ui, v, 0.05, 0.1..=10_000.0, " m"));
            });
        });
    }

    /// A Navigation Bounds' box (Unreal: a Nav Mesh Bounds Volume's brush).
    fn navigation_bounds(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::NavigationBounds(bounds) = &mut object.kind else { return };
        let normal = NavigationBounds::default();
        self.section("Navigation Bounds", "navigation bounds navmesh nav mesh paths walk size box", |ui, _| {
            grid(ui, "navigation_bounds", |ui| {
                let hint = "The box, turned and moved with it: put it round where characters walk. As play starts, the \
                    navigation mesh is built from what's solid in it, for a walker of the project's size (a character's by default), \
                    and moves go round what's in the way. Several make one mesh where they meet. A level without one has no \
                    mesh: moves go straight";
                field(ui, "Size", hint, &mut bounds.size, &normal.size, |ui, v| xyz(ui, v, 0.05, 0.1..=10_000.0, " m"));
            });
        });
    }

    /// Unreal's Post Process Volume Settings, its Exposure, Film, Bloom and
    /// Ambient Occlusion (here Picture), then its Brush Settings (here the box's size).
    fn post_process_volume(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::PostProcessVolume(volume) = &mut object.kind else { return };
        let normal = PostProcessVolume::default();
        let words = "effect volume priority blend radius distance weight enabled everywhere unbound";
        self.section("Effect Volume", words, |ui, _| {
            grid(ui, "post_process_volume", |ui| {
                field(ui, "Priority", "Where volumes overlap, a higher one is applied later, over the others", &mut volume.priority, &normal.priority, |ui, v| {
                    ui.add(number(ui, v, 0.1, f32::MIN..=f32::MAX, ""));
                });
                field(ui, "Blend Radius", "Its effects fade in over this distance outside the box", &mut volume.blend_radius, &normal.blend_radius, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=500.0, " m"));
                });
                field(ui, "Blend Weight", "How much of its effects it gives, 0 (none) to 1", &mut volume.blend_weight, &normal.blend_weight, part);
                field(ui, "Enabled", "Off: it does nothing", &mut volume.enabled, &normal.enabled, |ui, v| drop(ui.checkbox(v, "")));
                let hint = "Works wherever the view is, not only in the box";
                field(ui, "Everywhere", hint, &mut volume.unbound, &normal.unbound, |ui, v| drop(ui.checkbox(v, "")));
            });
        });
        let words = "picture colour color levels dither PS2 16-bit exposure brightness tone mapping curve toe shoulder film bloom glow \
            threshold ambient occlusion radius corners volumetric fog brightness scattering distance shafts mist baked light probes";
        self.section("Picture", words, |ui, _| {
            grid(ui, "post_process_volume_picture", |ui| {
                let everywhere = volume.unbound;
                let picture = &mut volume.picture;
                field(ui, "Colour levels", COLOUR_LEVELS_HINT, &mut picture.color_levels, &None, |ui, value| colour_levels_value(ui, value, everywhere));
                field(ui, "Dither", DITHER_HINT, &mut picture.dither, &None, |ui, value| dither_value(ui, value, everywhere));
                for row in PICTURE_ROWS.iter().chain(&FOG_ROWS) {
                    let mut value = picture.get(row.setting);
                    field(ui, row.name, row.hint, &mut value, &None, |ui, value| picture_value(ui, row, value));
                    picture.set(row.setting, value);
                }
            });
            note(ui, "Ticked: set here, blended in with the volume. Colour levels and Dither count in both lighting methods, set to Everywhere; the rest when lit per pixel.");
        });
        self.section("Box", "box size brush shape", |ui, _| {
            grid(ui, "post_process_volume_brush", |ui| {
                field(ui, "Size", "The box, turned and scaled with the object", &mut volume.size, &normal.size, |ui, v| xyz(ui, v, 0.02, 0.01..=10000.0, " m"));
            });
        });
    }

    fn placed_widget(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::Panel(widget) = &mut object.kind else { return };
        self.section("Panel", "sign screen panel widget ui glow lit size sharpness", |ui, _| {
            let normal = PlacedWidget::default();
            grid(ui, "placed_widget", |ui| {
                field(ui, "Size", "Metres across and high. It stands on the object's origin, facing forward", &mut widget.size, &normal.size, |ui, v| {
                    ui.add(number(ui, &mut v[0], 0.01, 0.05..=50.0, " m"));
                    ui.add(number(ui, &mut v[1], 0.01, 0.05..=50.0, " m"));
                });
                field(ui, "Sharpness", "Pixels from top to bottom", &mut widget.lines, &normal.lines, |ui, v| {
                    ui.add(number_field::number(ui, v, 1.0, 16..=1024, " px"));
                });
                field(ui, "Glows", "Full colour in the dark, like a screen. Off: lit by the room, like a poster", &mut widget.glow, &normal.glow, |ui, v| {
                    ui.checkbox(v, "");
                });
            });
            note(ui, "Game code draws on it while playing: widgets.create_on_panel.");
        });
    }

    fn sky(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        let ObjectKind::Sky(sky) = &mut object.kind else { return };
        let words = "time of day hours night dusk dawn colour color horizon stars moon sun lightning haze fog picture texture skybox";
        self.section("Sky", words, |ui, files| {
            presets(ui, sky, &[
                ("Night", Sky::night), ("Dusk", Sky::dusk), ("Day", Sky::day), ("Storm", Sky::storm),
            ]);
            let normal = Sky::default();
            // What the time decides can't be set (the picture's colour can).
            let timed = sky.time.is_some();
            let at_time = |ui: &mut egui::Ui| if timed { ui.disable() };
            grid(ui, "sky", |ui| {
                field(ui, "Time of day", TIME_OF_DAY_HINT, &mut sky.time, &None, time_of_day);
                let picture = sky.texture.is_some();
                field(ui, "Above", "Multiplied with the picture, if there is one", &mut sky.top, &normal.top, |ui, c| {
                    if !picture {
                        at_time(ui);
                    }
                    rgb(ui, "sky_above", c);
                });
                field(ui, "Horizon", "", &mut sky.horizon, &normal.horizon, |ui, c| {
                    at_time(ui);
                    rgb(ui, "sky_horizon", c);
                });
                field(ui, "Below", "", &mut sky.ground, &normal.ground, |ui, c| {
                    at_time(ui);
                    rgb(ui, "sky_below", c);
                });
                field(ui, "Picture", "A panorama, twice as wide as high, instead of the colours", &mut sky.texture, &None, |ui, t| {
                    files.picker(ui, "sky_picture", t, ContentKind::Image, "None", commands);
                });
                field(ui, "Turns", "The picture, in degrees per second", &mut sky.turn_speed, &0.0, |ui, v| {
                    ui.add(number(ui, v, 0.02, -90.0..=90.0, "°/s"));
                });
                field(ui, "Stars", "", &mut sky.stars, &normal.stars, |ui, v| {
                    at_time(ui);
                    part(ui, v);
                });
                field(ui, "Haze", "How much of the level's fog covers the horizon", &mut sky.haze, &normal.haze, part);
                field(ui, "Lightning", "Flashes per minute", &mut sky.lightning, &normal.lightning, |ui, v| {
                    ui.add(number(ui, v, 0.1, 0.0..=60.0, " /min"));
                });
            });
            if details_view::shows_extras(ui) {
                ui.add_space(4.0);
                ui.strong("Moon or sun");
            }
            grid(ui, "disc", |ui| {
                field(ui, "Colour", "", &mut sky.disc_color, &normal.disc_color, |ui, c| {
                    at_time(ui);
                    rgb(ui, "sky_disc", c);
                });
                field(ui, "Size", "The real moon has 0.5°. 0 for none", &mut sky.disc_size, &normal.disc_size, |ui, v| {
                    ui.add(number(ui, v, 0.05, 0.0..=90.0, "°"));
                });
                field(ui, "Glow", "", &mut sky.disc_glow, &normal.disc_glow, |ui, v| {
                    at_time(ui);
                    part(ui, v);
                });
                let (height, direction) = if timed {
                    ("The sun's above the horizon at noon; the moon's at midnight", "Where the sun is at noon, the moon at midnight")
                } else {
                    ("Above the horizon", "")
                };
                field(ui, "Height", height, &mut sky.disc_height, &normal.disc_height, |ui, v| {
                    ui.add(number(ui, v, 0.3, -90.0..=90.0, "°"));
                });
                field(ui, "Direction", direction, &mut sky.disc_direction, &normal.disc_direction, |ui, v| {
                    ui.add(number(ui, v, 0.5, -360.0..=360.0, "°"));
                });
            });
            note(ui, if timed {
                "The light it gives is the Sun in Level Settings, coming from here. Colours set there are noon's."
            } else {
                "This is only the picture of it. The light it gives is the Sun in Level Settings: deselect everything."
            });
        });
    }

    /// A Directional Light's, Ambient Light's or Height Fog's settings; `timed`:
    /// the level's Sky has a time of day, which turns the sun.
    fn world_light(&mut self, object: &mut LevelObjectData, timed: bool) {
        match &mut object.kind {
            ObjectKind::DirectionalLight(sun) => {
                let words = "sun moon directional light colour color intensity brightness shadows cast fog glow volumetric scattering mobility baked static";
                self.section("Directional light", words, |ui, _| {
                    let normal = NosDirectionalLight::default();
                    grid(ui, "directional light", |ui| {
                        field(ui, "Colour", "", &mut sun.color, &normal.color, |ui, c| rgb(ui, "sun_colour", c));
                        field(ui, "Brightness", "", &mut sun.intensity, &normal.intensity, |ui, v| {
                            ui.add(number(ui, v, 0.02, 0.0..=50.0, ""));
                        });
                        field(ui, "Shadows", SUN_SHADOWS_HINT, &mut sun.shadows, &normal.shadows, |ui, v| drop(ui.checkbox(v, "")));
                        field(ui, "Fog glow", SUN_FOG_GLOW_HINT, &mut sun.fog_glow, &normal.fog_glow, |ui, v| {
                            ui.add(number(ui, v, 0.02, 0.0..=MOST_FOG_GLOW, ""));
                        });
                        let hint = if timed { SUN_MOBILITY_TIMED_HINT } else { SUN_MOBILITY_HINT };
                        field_where(ui, !timed, "Mobility", hint, &mut sun.mobility, &normal.mobility, |ui, mode| {
                            egui::ComboBox::from_id_salt("sun_mobility").selected_text(format!("{mode:?}")).show_ui(ui, |ui| {
                                for choice in [LightMobility::Baked, LightMobility::Dynamic, LightMobility::Both] {
                                    ui.selectable_value(mode, choice, format!("{choice:?}"));
                                }
                            });
                        });
                    });
                    let turned = if timed { "The Sky's Time of day turns it, from where its sun or moon is." } else { "It shines the way its arrow points: turn it with the gizmo (E)." };
                    ui.small(format!("{turned} The first one shown lights the whole level; baked into static objects when lit per vertex."));
                });
            }
            ObjectKind::AmbientLight(ambient) => {
                self.section("Ambient light", "sky ambient light all around colour color intensity brightness", |ui, _| {
                    let normal = NosAmbientLight::default();
                    grid(ui, "ambient light", |ui| {
                        field(ui, "Colour", "", &mut ambient.color, &normal.color, |ui, c| rgb(ui, "ambient_colour", c));
                        field(ui, "Brightness", "", &mut ambient.intensity, &normal.intensity, |ui, v| {
                            ui.add(number(ui, v, 0.01, 0.0..=2.0, ""));
                        });
                    });
                    ui.small("The light from all around, on every side alike. The first one shown lights the whole level; baked into static objects when lit per vertex. For full control set it to 0 and place lights.");
                });
            }
            ObjectKind::HeightFog(fog) => {
                let words = "height fog exponential colour color start end distance thinning falloff strength opacity sky";
                self.section("Height fog", words, |ui, _| {
                    let normal = NosHeightFog::default();
                    grid(ui, "height fog", |ui| {
                        let hint = "Its colour is the Sky's horizon, at its time of day too, so far things fade into the sky";
                        field(ui, "Colour from sky", hint, &mut fog.colour_from_sky, &normal.colour_from_sky, |ui, v| drop(ui.checkbox(v, "")));
                        let own = !fog.colour_from_sky;
                        field_where(ui, own, "Colour", "", &mut fog.color, &normal.color, |ui, c| rgb(ui, "fog_colour", c));
                        let any = f32::NEG_INFINITY..=f32::INFINITY;
                        field(ui, "Start", "How far from the eye things start to fade", &mut fog.start, &normal.start, |ui, v| {
                            ui.add(number(ui, v, 0.2, any.clone(), " m"));
                        });
                        field(ui, "End", "How far from the eye they're gone, at its height", &mut fog.end, &normal.end, |ui, v| {
                            ui.add(number(ui, v, 0.2, any.clone(), " m"));
                        });
                        let hint = "How fast it thins out above its height, a metre, and thickens below: 0 the same at every height, \
                            0.2 half as thick 3.5 m higher. Its height is the object's: move it with the gizmo";
                        field(ui, "Thinning", hint, &mut fog.thinning, &normal.thinning, |ui, v| {
                            ui.add(number(ui, v, 0.005, 0.0..=MOST_FOG_THINNING, " /m").max_decimals(3));
                        });
                        let hint = "How much of what's far it hides at most: 1 all of it, 0.5 half, so far things still show through";
                        field(ui, "Strength", hint, &mut fog.strength, &normal.strength, part);
                    });
                    ui.small("Far things fade to its colour; the background is it where there's no sky. The first one shown counts. Volumetric fog, air that light shows up in, is in Effect Volumes.");
                });
            }
            _ => {}
        }
    }

    fn clouds(&mut self, object: &mut LevelObjectData) {
        let ObjectKind::Clouds(clouds) = &mut object.kind else { return };
        self.section("Clouds", "volumetric cover density wind height thickness colour color", |ui, _| {
            presets(ui, clouds, &[
                ("Night", Clouds::default), ("Day", Clouds::day), ("Storm", Clouds::storm),
            ]);
            let normal = Clouds::default();
            grid(ui, "clouds", |ui| {
                field(ui, "Cover", "How much of the sky", &mut clouds.cover, &normal.cover, part);
                field(ui, "Density", "Low is mist", &mut clouds.density, &normal.density, |ui, v| {
                    ui.add(slider(ui, v, 0.0..=3.0).max_decimals(2));
                });
                field(ui, "Height", "Where they start", &mut clouds.height, &normal.height, |ui, v| {
                    ui.add(number(ui, v, 1.0, 1.0..=5000.0, " m"));
                });
                field(ui, "Thickness", "", &mut clouds.thickness, &normal.thickness, |ui, v| {
                    ui.add(number(ui, v, 1.0, 1.0..=2000.0, " m"));
                });
                field(ui, "Size", "Of one cloud, about", &mut clouds.size, &normal.size, |ui, v| {
                    ui.add(number(ui, v, 1.0, 1.0..=5000.0, " m"));
                });
                field(ui, "Wind", "Metres per second along X and Z", &mut clouds.wind, &normal.wind, |ui, v| {
                    ui.add(number(ui, &mut v[0], 0.1, -200.0..=200.0, " m/s").prefix("X "));
                    ui.add(number(ui, &mut v[1], 0.1, -200.0..=200.0, " m/s").prefix("Z "));
                });
                field(ui, "Lit side", "Where the moon or sun reaches them", &mut clouds.color, &normal.color, |ui, c| rgb(ui, "clouds_lit", c));
                field(ui, "Dark side", "", &mut clouds.dark_color, &normal.dark_color, |ui, c| rgb(ui, "clouds_dark", c));
                field(ui, "Quality", "More is smoother and slower", &mut clouds.steps, &normal.steps, |ui, v| {
                    ui.add(number_field::slider(ui, v, 4..=48, ""));
                });
            });
        });
    }

    fn particles(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        let ObjectKind::Particles(p) = &mut object.kind else { return };
        let declared = p.system.as_ref().and_then(|file| self.files.particle_parameters.get(file)).cloned().unwrap_or_default();
        let names: Vec<String> = declared.iter().map(|parameter| parameter.name.to_lowercase()).collect();
        let words = format!(
            "particle system emitters rate burst duration repeat delay life area speed spread gravity wind size colour color texture glow smoke fire rain dust sparks snow mist collides collision hit bounce bounciness friction user parameters simulate on processor graphics card gpu\n{}",
            names.join("\n")
        );
        self.section("Particles", &words, |ui, files| {
            grid(ui, "particle_system", |ui| {
                let hint = "Emitters kept in a file, played here instead of the settings below";
                let was = p.system.clone();
                field(ui, "Particle System", hint, &mut p.system, &None, |ui, t| {
                    files.picker(ui, "particle_system", t, ContentKind::ParticleSystem, "None", commands);
                });
                // Another system's parameters aren't this one's (Unreal drops the overrides
                // its new system doesn't have).
                if p.system != was {
                    p.parameter_values.clear();
                } else if p.system.is_some() {
                    particle_parameter_rows(ui, &declared, &mut p.parameter_values);
                }
            });
            if p.system.is_some() {
                note(ui, "Plays the particle system's emitters, each with its own settings. Its own below come back with None.");
                return;
            }
            presets(ui, p, &PARTICLE_PRESETS);
            // Simulate On with its note straight under it, then the rest (the grids'
            // name columns are as wide, so the rows line up).
            grid(ui, "particles_simulate_on", |ui| particle_simulation_row(ui, p));
            if p.simulate_on == nos_engine::particles::SimulateOn::GraphicsCard {
                note(ui, &graphics_card_note(false));
            }
            grid(ui, "particles", |ui| {
                particle_timing_rows(ui, p);
                particle_spawn_rows(ui, p);
                particle_movement_rows(ui, p);
                particle_collision_rows(ui, p);
                particle_look_rows(ui, p, files, commands, ["particles_first", "particles_last"]);
            });
        });
    }

    fn physics(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        if !is_solid(&object.kind) {
            return;
        }
        let size = match &object.kind {
            ObjectKind::Primitive { shape, .. } => Some(volume(shape) * object.transform.scale.iter().product::<f32>().abs()),
            _ => None,
        };
        let words = "simulate mass gravity friction bounce drag lock collision footsteps hit sound falls push made of physics material";
        self.section("Physics", words, |ui, files| {
            if files.playing {
                note(ui, "All but Footsteps count from the next Play. What physics moves can't be moved here.");
            }
            grid(ui, "simulate", |ui| {
                let mut on = object.physics.is_some();
                let hint = "Press Play and it falls, tumbles and can be pushed. Stop puts it back. Sets Mobility to Movable";
                field(ui, "Simulate physics", hint, &mut on, &false, |ui, v| drop(ui.checkbox(v, "")));
                if on != object.physics.is_some() {
                    object.physics = on.then(PhysicsProp::default);
                    // Baked light would stay behind when it moves.
                    object.static_geometry &= !on;
                }
            });
            let Some(prop) = &mut object.physics else {
                footsteps(ui, object, files, commands);
                return;
            };
            let normal = PhysicsProp::default();
            let own_material = &mut object.collision.physics_material;
            grid(ui, "made of", |ui| {
                // What it's made of: one of the game's physics materials (its Collision >
                // Physics Material), or a ready-made one if its friction and bounciness
                // are one's, by name: choosing or pasting one of those fills them in, and
                // the weight.
                let ready_made = |prop: &PhysicsProp| {
                    STUFF.iter().find(|(_, f, b, _)| (*f, *b) == (prop.friction, prop.bounciness)).map_or("", |s| s.0)
                };
                let made_of = |prop: &PhysicsProp, own: &str| if own.trim().is_empty() { ready_made(prop).to_owned() } else { own.to_owned() };
                let now = made_of(prop, own_material);
                let mut stuff = now.clone();
                let hint = "One of the game's physics materials (as Collision > Physics Material), or a ready-made one that fills \
                            in friction, bounciness and weight";
                // Chosen again, it fills in the weight again.
                let mut picked = false;
                let materials = &files.physics_materials;
                field_row(ui, "Made of", hint, |ui| drop(ui.label("Made of").on_hover_text(hint)), &mut stuff, None, |ui, stuff| {
                    let shown = match stuff.as_str() {
                        "" => "Choose…".to_owned(),
                        // The game's with their icon, told apart from a ready-made one of the same name.
                        path if path.ends_with(&format!(".{PHYSICS_MATERIAL_EXTENSION}")) => {
                            format!("{}  {}", ContentKind::PhysicsMaterial.icon(), shown_name(path, Some(ContentKind::PhysicsMaterial)))
                        }
                        name => name.to_owned(),
                    };
                    // Tall enough for the ready-made ones and the game's few.
                    egui::ComboBox::from_id_salt("stuff").selected_text(shown).height(420.0).show_ui(ui, |ui| {
                        for (name, ..) in STUFF {
                            if ui.selectable_label(*stuff == name, name).on_hover_text("Fills in friction, bounciness and weight").clicked() {
                                (*stuff, picked) = (name.to_owned(), true);
                            }
                        }
                        if !materials.is_empty() {
                            ui.separator();
                            ui.label(egui::RichText::new("The game's physics materials").small().color(theme::TEXT_DIM));
                        }
                        for path in materials {
                            let name = format!("{}  {}", ContentKind::PhysicsMaterial.icon(), shown_name(path, Some(ContentKind::PhysicsMaterial)));
                            if ui.selectable_label(*stuff == *path, name).on_hover_text(path.as_str()).clicked() {
                                (*stuff, picked) = (path.clone(), true);
                            }
                        }
                    });
                });
                if picked || stuff != now {
                    match STUFF.iter().find(|(name, ..)| *name == stuff) {
                        Some((_, friction, bounciness, weight)) => {
                            own_material.clear();
                            (prop.friction, prop.bounciness) = (*friction, *bounciness);
                            if let Some(size) = size {
                                prop.mass = (size * weight).clamp(0.1, 10_000.0);
                            }
                        }
                        // One of the game's: it's made of that.
                        None if materials.contains(&stuff) => *own_material = stuff,
                        // Copied from one made of none of them: left as it is.
                        None if stuff.is_empty() => {}
                        None => property_menu::cannot_paste(ui.ctx(), "Made of", &stuff),
                    }
                }
            });
            let from_file = !object.collision.physics_material.trim().is_empty();
            grid(ui, "physics", |ui| {
                field(ui, "Mass", "", &mut prop.mass, &normal.mass, |ui, v| {
                    ui.add(number(ui, v, 0.5, 0.1..=10_000.0, " kg").max_decimals(1));
                });
                field(ui, "Gravity", "1 is normal, 0 floats, below 0 rises", &mut prop.gravity, &normal.gravity, |ui, v| {
                    ui.add(number(ui, v, 0.02, -10.0..=10.0, ""));
                });
                // Its physics material's count over these.
                let (friction, bounciness) = match from_file {
                    false => ("0 slides like ice, 1 grips like rubber", "1 bounces back as high as it fell"),
                    true => ("Its physics material's counts (Made of)", "Its physics material's counts (Made of)"),
                };
                field(ui, "Friction", friction, &mut prop.friction, &normal.friction, |ui, v| {
                    ui.add_enabled(!from_file, slider(ui, v, 0.0..=1.5).max_decimals(2));
                });
                field(ui, "Bounciness", bounciness, &mut prop.bounciness, &normal.bounciness, |ui, v| {
                    ui.add_enabled(!from_file, slider(ui, v, 0.0..=1.0).max_decimals(2));
                });
                field(ui, "Drag", "Slows down by itself, as in water", &mut prop.drag, &normal.drag, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=50.0, ""));
                });
                field(ui, "Spin drag", "Stops turning by itself", &mut prop.spin_drag, &normal.spin_drag, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=50.0, ""));
                });
                let axes = |ui: &mut egui::Ui, v: &mut [bool; 3]| {
                    for (on, axis) in v.iter_mut().zip(["X", "Y", "Z"]) {
                        ui.toggle_value(on, axis);
                    }
                };
                field(ui, "Can't move", "Along these directions of the world", &mut prop.lock_move, &normal.lock_move, axes);
                field(ui, "Can't turn", "Around these directions of the world", &mut prop.lock_turn, &normal.lock_turn, axes);
                field(ui, "Starts with", "Metres per second when play starts", &mut prop.start_speed, &normal.start_speed, |ui, v| {
                    xyz(ui, v, 0.05, -100.0..=100.0, " m/s");
                });
                field(ui, "Waits", "Hangs still until something touches it", &mut prop.waits, &false, |ui, v| {
                    ui.checkbox(v, "until touched");
                });
                field(ui, "Precise", "Never goes through thin walls, however fast it is", &mut prop.precise, &false, |ui, v| {
                    ui.checkbox(v, "for fast things");
                });
                field(ui, "Hit sound", "Louder the harder it hits", &mut prop.hit_sound, &String::new(), |ui, v| {
                    files.sound_picker(ui, "hit", v, commands);
                });
            });
            footsteps(ui, object, files, commands);
        });
    }

    /// How it collides, as Unreal's Collision section: its Collision Presets
    /// (here Collision Filter: Default, one by name, or Custom with its own Kind
    /// and a Block, Overlap or Ignore per kind of object and ray), Generate
    /// Overlap Events and Simulation Generates Hit Events (here Overlap Events and
    /// Hit Events), and Phys Material Override (here Physics Material). A filter's
    /// responses show as one line unless it's Custom.
    fn collision(&mut self, object: &mut LevelObjectData, commands: &mut Commands) {
        if !has_surface(&object.kind) {
            return;
        }
        let words = "collision filter preset profile block overlap ignore kind object type channel response ray sight camera \
                     hit events overlap events no collision solid custom walk through affects navigation nav mesh \
                     navigation link door open on the way physics material phys material override surface type friction";
        let role = object.collision_role();
        self.section("Collision", words, |ui, files| {
            let project = &files.collision;
            let usual = project.filter(role.default_filter()).unwrap_or_default();
            let collision = &mut object.collision;
            grid(ui, "collision", |ui| {
                let hint = "What it is and what it blocks, overlaps or ignores: Default (as what it is), one built in or of \
                            Project Settings > Collision, or Custom, its own";
                let mut chosen = collision.filter.clone();
                field(ui, "Collision Filter", hint, &mut chosen, &String::new(), |ui, chosen| {
                    project_collision::filter_list(ui, "collision filter", chosen, &project.filter_names(), Some(role.default_filter()));
                });
                if chosen != collision.filter {
                    // Custom starts as what it collided as; another choice leaves it.
                    if chosen.trim() == CollisionFilter::CUSTOM {
                        let now = collision.filter_for(role, project).unwrap_or_else(|(_, fallback)| fallback);
                        collision.custom.get_or_insert(CollisionFilter { name: String::new(), ..now });
                    } else {
                        collision.custom = None;
                    }
                    collision.filter = chosen;
                }
                let filter = collision.filter_for(role, project).unwrap_or_else(|(_, fallback)| fallback);
                match collision.custom.as_mut().filter(|_| collision.filter.trim() == CollisionFilter::CUSTOM) {
                    None => {
                        let hint = "What its filter does with each kind of object and ray. Choose Custom to set them here";
                        ui.label("Responses").on_hover_text(hint);
                        ui.label(egui::RichText::new(responses_in_words(&filter, project)).color(theme::TEXT_DIM));
                        ui.end_row();
                    }
                    Some(own) => custom_collision_rows(ui, own, &usual, project),
                }
                let normal = role != nos_engine::collision::ObjectRole::Static;
                let mut on = collision.overlap_events_for(role);
                let hint = "Sets off the volumes whose filter overlaps it (on_overlap_begin). Off by default for Static walls and floors";
                field(ui, "Overlap Events", hint, &mut on, &normal, |ui, v| drop(ui.checkbox(v, "")));
                collision.overlap_events = (on != normal).then_some(on);
                let hint = "Its class hears what it hits and what hits it (on_hit)";
                field(ui, "Hit Events", hint, &mut collision.hit_events, &true, |ui, v| drop(ui.checkbox(v, "")));
                let hint = "What all its parts are made of to physics, over the physics materials of their materials: how they \
                            grip and bounce, and the surface type rays, hits and floors tell game code";
                field(ui, "Physics Material", hint, &mut collision.physics_material, &String::new(), |ui, v| {
                    files.physics_material_picker(ui, "collision physics material", v, commands);
                });
                affects_navigation_row(ui, &mut object.affects_navigation);
                let hint = "Characters moving through it tell their class as they come to it (on_move_reached_link), \
                            which may stop there while it opens it: a door";
                field(ui, "Navigation Link", hint, &mut object.navigation_link, &false, |ui, v| drop(ui.checkbox(v, "")));
            });
        });
    }

    /// A box, sphere or capsule that blocks nothing and tells the class what
    /// comes in and goes out: Unreal's Box, Sphere and Capsule Collision
    /// components (until Details gets + Add, one per object).
    fn collision_volume(&mut self, object: &mut LevelObjectData) {
        let words = "collision filter overlap box sphere capsule zone volume extent radius half height begin end character pawn preset triggered by";
        self.section("Collision Volume", words, |ui, files| {
            let shapes = [
                VolumeShape::default(),
                VolumeShape::Sphere { radius: 1.0 },
                VolumeShape::Capsule { radius: 0.5, half_height: 1.0 },
            ];
            let chosen = object.volume.as_ref().map_or("None", |v| v.shape.name());
            grid(ui, "volume", |ui| {
                // By name ("Sphere", "None"), so a pasted name changes it.
                let mut kind = chosen.to_owned();
                let hint = "Blocks nothing; the class hears what comes in and goes out (on_overlap_begin, on_overlap_end)";
                field(ui, "Shape", hint, &mut kind, &"None".to_owned(), |ui, kind| {
                    egui::ComboBox::from_id_salt("volume shape").selected_text(kind.as_str()).show_ui(ui, |ui| {
                        for name in std::iter::once("None").chain(shapes.iter().map(VolumeShape::name)) {
                            if ui.radio(*kind == name, name).clicked() {
                                *kind = name.to_owned();
                            }
                        }
                    });
                });
                if kind != chosen {
                    match shapes.into_iter().find(|shape| shape.name() == kind) {
                        Some(shape) => object.volume.get_or_insert_with(CollisionVolume::default).shape = shape,
                        None if kind == "None" => object.volume = None,
                        None => property_menu::cannot_paste(ui.ctx(), "Shape", &kind),
                    }
                }
                let Some(volume) = &mut object.volume else { return };
                let metres = |ui: &mut egui::Ui, v: &mut f32| {
                    ui.add(number(ui, v, 0.01, 0.0..=1000.0, " m"));
                };
                match &mut volume.shape {
                    VolumeShape::Box { half_size } => {
                        field(ui, "Half Size", "From the middle to each side", half_size, &[1.0; 3], |ui, v| {
                            xyz(ui, v, 0.01, 0.0..=1000.0, " m");
                        });
                    }
                    VolumeShape::Sphere { radius } => {
                        field(ui, "Radius", "", radius, &1.0, metres);
                    }
                    VolumeShape::Capsule { radius, half_height } => {
                        let hint = "From the middle to the top, the rounded end included";
                        field(ui, "Half Height", hint, half_height, &1.0, metres);
                        field(ui, "Radius", "", radius, &0.5, metres);
                    }
                }
                let any = f32::NEG_INFINITY..=f32::INFINITY;
                field(ui, "Location", "Its middle, from the object in its own directions", &mut volume.offset, &[0.0; 3], |ui, v| {
                    xyz(ui, v, 0.01, any, " m");
                });
                // Unreal's collision presets (OverlapAllDynamic, OverlapOnlyPawn and a game's own).
                let hint = "What sets it off: what this filter doesn't ignore, if that doesn't ignore the filter's kind and has \
                            Overlap Events (Static walls and floors don't, unless set to)";
                let normal = CollisionFilter::OVERLAP_ALL_MOVABLE.to_owned();
                field(ui, "Collision Filter", hint, &mut volume.filter, &normal, |ui, chosen| {
                    project_collision::filter_list(ui, "volume filter", chosen, &files.collision.filter_names(), None);
                });
                let hint = "Only objects with this tag count (Item counts Item.Key too). Empty for any";
                field(ui, "Only Tag", hint, &mut volume.only_tag, &String::new(), |ui, v| {
                    ui.add(egui::TextEdit::singleline(v).hint_text("Any").desired_width(150.0));
                });
            });
        });
    }

    fn rendering(&mut self, object: &mut LevelObjectData) {
        let solid = has_surface(&object.kind);
        self.section("Rendering", "blob shadow hidden in game visible blocks light cast shadow light groups lighting channels hide beyond draw distance cull far lightmap resolution texels density", |ui, _| {
            // Static is Transform's Mobility, as in Unreal.
            grid(ui, "rendering", |ui| {
                if solid {
                    let normal = BlobShadow::default();
                    let (radius, opacity, max_distance) = (normal.radius, normal.opacity, normal.max_distance);
                    let normal = BlobShadowData { radius, opacity, max_distance };
                    let mut on = object.blob_shadow.is_some();
                    let hint = "A round shadow on the floor below it, for things that move";
                    field(ui, "Blob shadow", hint, &mut on, &false, |ui, v| drop(ui.checkbox(v, "")));
                    if on != object.blob_shadow.is_some() {
                        object.blob_shadow = on.then_some(normal);
                    }
                    if let Some(blob) = &mut object.blob_shadow {
                        field(ui, "Radius", "", &mut blob.radius, &normal.radius, |ui, v| {
                            ui.add(number(ui, v, 0.01, 0.05..=20.0, " m"));
                        });
                        field(ui, "Darkness", "", &mut blob.opacity, &normal.opacity, |ui, v| {
                            ui.add(slider(ui, v, 0.0..=1.0).max_decimals(2));
                        });
                    }
                }
                if solid {
                    // Unreal's Cast Shadow; the Player's is off unless set.
                    let normal = object.kind.casts_shadow();
                    let mut on = object.casts_shadow();
                    let hint = "Stops the light of lights whose Shadows are on, leaving a shadow: in real time when lit per \
                                pixel, baked when lit per vertex. Off: light goes through it (a player model with the view \
                                inside it, a thin plant). Off for the Player unless set";
                    field(ui, "Blocks light", hint, &mut on, &normal, |ui, v| drop(ui.checkbox(v, "")));
                    object.casts_shadow = (on != normal).then_some(on);
                }
                if solid {
                    let hint = "Only lights that share one of these groups with it light it and its copies (their Light groups), in both \
                                lighting methods. Every object and light is in group 1 unless set. In none only the sun and the \
                                light from all around reach it, and lit per vertex the light that surfaces near it give back. It still stops the light of the others (Blocks light). What's \
                                attached to it has its own groups. Baked light (Mobility: Static) follows with the next bake";
                    field(ui, "Light groups", hint, &mut object.light_groups, &LightGroups::default(), light_groups);
                }
                if solid {
                    let mut beyond = object.hide_beyond.unwrap_or(0.0);
                    let hint = "Its parts further from the camera than this aren't drawn, for small things in big places. 0: \
                        always drawn. Many copies of a mesh in a model have distances of their own";
                    field(ui, "Hide beyond", hint, &mut beyond, &0.0, |ui, v| drop(ui.add(number(ui, v, 0.2, 0.0..=10_000.0, " m"))));
                    object.hide_beyond = (beyond > 0.0).then_some(beyond);
                }
                if solid {
                    let mut texels = object.lightmap_resolution.unwrap_or(0.0);
                    let hint = "Lit per pixel: how many texels a metre its lightmaps get as lighting is baked, for all its parts \
                        (Static objects only; Build > Bake Lighting). More: sharper baked shadows on it, a longer bake and more \
                        memory. 0: the project's (Project Settings > Rendering > Lightmap Resolution). View Mode > Lightmap \
                        Texels shows them";
                    field(ui, "Lightmap Resolution", hint, &mut texels, &0.0, |ui, v| {
                        drop(ui.add(number(ui, v, 0.25, 0.0..=LIGHTMAP_TEXELS.1, " texels/m")));
                    });
                    object.lightmap_resolution = (texels > 0.0).then(|| clamp_lightmap_texels(texels));
                }
                let hint = "Only shows while editing. Still solid: an invisible wall";
                field(ui, "Hidden in game", hint, &mut object.hidden_in_game, &false, |ui, v| drop(ui.checkbox(v, "")));
            });
        });
    }

    /// Unreal's Tags: an array of words (`array_field`).
    fn tags(&mut self, object: &mut LevelObjectData, entity: Entity) {
        self.section("Tags", "tag group label find pickup door array", |ui, _| {
            grid(ui, "tags", |ui| {
                let hint = "What game code finds it by (tags.has, world.all_with_tag). \
                            Item.Key matches Item.Key.Red too";
                if !details_view::shows_row(ui, "Tags", !object.tags.is_empty()) {
                    return;
                }
                let of = egui::Id::new(entity);
                let tags = Array { id: "tags", of, label: "Tags", hint, enabled: true, default: &[], new: String::new(), within: None };
                array_field::array(ui, tags, &mut object.tags, |ui, id, tag| {
                    array_field::text(ui, id, tag, "None", None, |typed| clean_tag(typed).to_owned());
                });
            });
        });
    }

    fn class(&mut self, object: &mut LevelObjectData, entity: Entity, classes: &ActorRegistry, commands: &mut Commands) {
        let (words, find) = self.class_search("game class code behaviour door zone event array", object.actor.as_ref(), classes);
        self.section("Game Class", &words, |ui, files| {
            if files.playing && find.is_empty() {
                note(ui, "Its settings as placed. Changes count from the next Play.");
            }
            actor_settings(ui, (classes, false), &mut object.actor, egui::Id::new(entity), &find, files, commands);
        });
    }

    /// A component's class, of the game's component classes, and its settings.
    pub(crate) fn component_class(&mut self, component: &mut LevelObjectData, entity: Entity, classes: &ActorRegistry, commands: &mut Commands) {
        let (words, find) = self.class_search("game class code behaviour component array", component.actor.as_ref(), classes);
        self.section("Game Class", &words, |ui, files| {
            if files.playing && find.is_empty() {
                note(ui, "Its settings as placed. Changes count from the next Play.");
            }
            let of = egui::Id::new((entity, "component", component.name.as_str()));
            actor_settings(ui, (classes, true), &mut component.actor, of, &find, files, commands);
        });
    }

    /// What the Game Class section is found by, `words` and its class's fields by their
    /// names (as Unreal's search matches each property's name), and what its rows are then
    /// sought by: all of them ("") when the search finds the section itself, else only the
    /// fields it finds, as a data asset's.
    fn class_search(&self, words: &str, actor: Option<&ActorData>, classes: &ActorRegistry) -> (String, String) {
        let fields = actor.and_then(|actor| classes.0.get(&actor.class)).map(|class| &class.fields);
        let found_itself = "game class".contains(&self.find) || words.contains(&self.find);
        let find = if found_itself { String::new() } else { self.find.clone() };
        let names = fields.map(|fields| fields.defaults.iter().map(|(name, _)| search_words(fields, name)).collect::<Vec<_>>().join("\n"));
        (format!("{words}\n{}", names.unwrap_or_default()), find)
    }

    /// A data asset's values, in a section called as their `kind` of data: the rows a
    /// class's settings have. The search finds a row by its name; by the kind's, all.
    pub(crate) fn data(&mut self, (kind, fields): (&str, &FieldList), values: &mut BTreeMap<String, Value>, of: egui::Id, commands: &mut Commands) {
        let find = if kind.to_lowercase().contains(&self.find) { String::new() } else { self.find.clone() };
        let words: Vec<String> = fields.defaults.iter().map(|(name, _)| search_words(fields, name)).collect();
        self.section(kind, &words.join("\n"), |ui, files| {
            details_view::set_group(ui.ctx(), &details_view::data_group(kind));
            field_rows(ui, fields, values, of, &find, files, commands);
            if fields.defaults.is_empty() && details_view::shows_extras(ui) {
                note(ui, "This kind of data has no settings.");
            }
        });
    }

    fn animation(&mut self, object: &mut LevelObjectData, world: &World, entity: Entity, commands: &mut Commands) {
        let Some(library) = world.get::<AnimationLibrary>(entity) else { return };
        let ObjectKind::Model { autoplay, .. } = &mut object.kind else { return };
        let states = &mut object.animation_states;
        self.section("Animation", "clip play bake skeleton states state machine", |ui, files| {
            animation_states_row(ui, states, files, commands);
            // (Until one-off animations: what it plays is theirs.)
            let by_states = world.get::<StatesPlay>(entity).is_some();
            if by_states {
                note(ui, "It plays its Animation States: they choose its clips.");
            }
            if library.player.is_none() {
                ui.label("Waiting for the skeleton to spawn...");
            }
            if let Some(clip) = autoplay {
                ui.label(format!("Starts with {clip}"));
            }
            let busy = world.contains_resource::<SkeletonBakeJob>();
            for name in library.clip_names() {
                ui.horizontal(|ui| {
                    ui.label(&name);
                    if ui.add_enabled(!by_states, egui::Button::new("Play")).clicked() {
                        commands.entity(entity).insert(PlayAnimation::looping(name.clone()));
                    }
                    let bake = ui.add_enabled(!busy, egui::Button::new(format!("Bake {} Timeline", icons::ARROW_RIGHT)));
                    if !bake.on_hover_text("Sample this clip into editable per-bone keyframes").clicked() {
                        return;
                    }
                    let job = SkeletonBakeJob::start(library, &name, world.resource::<Assets<AnimationClip>>(), 30.0);
                    commands.queue(move |world: &mut World| {
                        let player = job.as_ref().map(|job| job.player);
                        if let Some(job) = job {
                            world.insert_resource(job);
                        }
                        let mut state = world.resource_mut::<EditorState>();
                        if let Some(player) = player {
                            state.open_tab = Some(EditorTab::Timeline);
                            let toast = state.toasts.pending(format!("Baking {name}"));
                            state.clip_bake = Some((toast, name, player));
                        } else {
                            state.toasts.fail("Clip not ready yet");
                        }
                    });
                });
            }
        });
    }
}

/// Animation > Animation States: the file an animated model (or model component) plays
/// from the start of play in place of its clip. Unreal: a skeletal mesh's Anim Class.
pub(crate) fn animation_states_row(ui: &mut egui::Ui, states: &mut String, files: &Files, commands: &mut Commands) {
    grid(ui, "animation states", |ui| {
        let hint = "The Animation States file it plays from the start of play, in place of its clip (game code's animation.set_states changes it)";
        field(ui, "Animation States", hint, states, &String::new(), |ui, file| {
            files.class_asset_picker(ui, "animation states", file, AssetKind::AnimationStates, commands);
        });
    });
    if files.playing {
        note(ui, "Changed while playing: Keep Changes (K) to use it next Play.");
    }
}

fn footsteps(ui: &mut egui::Ui, object: &mut LevelObjectData, files: &Files, commands: &mut Commands) {
    grid(ui, "footsteps", |ui| {
        field(ui, "Footsteps", "The sound of walking on it", &mut object.footsteps, &String::new(), |ui, v| {
            files.sound_picker(ui, "footsteps", v, commands);
        });
    });
}

/// Whether the level's navigation mesh is built round it (Unreal's Can Ever Affect
/// Navigation): an object's, in its Collision section, and a model component's.
fn affects_navigation_row(ui: &mut egui::Ui, on: &mut bool) {
    let hint = "The navigation mesh is built round it, as round all that's solid. Untick it for what opens or moves \
                out of the way, as a door, so characters find their way through where it is";
    field(ui, "Affects Navigation", hint, on, &true, |ui, v| drop(ui.checkbox(v, "")));
}

/// A Custom filter's Kind and a row per kind of object and ray, each with
/// Ignore, Overlap and Block and an arrow back to what `usual` (the filter it has
/// by default) does.
fn custom_collision_rows(ui: &mut egui::Ui, own: &mut CollisionFilter, usual: &CollisionFilter, project: &ProjectCollision) {
    let hint = "What it is to the filters of others";
    field(ui, "Kind", hint, &mut own.kind, &usual.kind, |ui, kind| {
        project_collision::kind_list(ui, "collision kind", kind, &project.object_kind_names());
    });
    for (group, kinds) in [("Objects", project.object_kind_names()), ("Rays", project.ray_kind_names())] {
        ui.label(egui::RichText::new(group).small().color(theme::TEXT_DIM));
        ui.end_row();
        for kind in &kinds {
            let mut response = own.response_to(kind, project);
            let default = usual.response_to(kind, project);
            field(ui, kind, project_collision::kind_hint(kind), &mut response, &default, project_collision::response_radios);
            project_collision::set_response(own, kind, response, project.default_response(kind));
        }
    }
}

/// What a filter does, in a line: what it does with most kinds, and the others
/// by name: "Blocks everything", "Blocks everything but Sight (Ignore)",
/// "Ignores everything but Character (Overlap)".
fn responses_in_words(filter: &CollisionFilter, project: &ProjectCollision) -> String {
    let kinds: Vec<String> = project.object_kind_names().into_iter().chain(project.ray_kind_names()).collect();
    let groups = CollisionResponse::ALL.map(|response| {
        let these: Vec<&str> = kinds.iter().filter(|k| filter.response_to(k, project) == response).map(String::as_str).collect();
        (response, these)
    });
    // The most; Block where as many.
    let Some((most, _)) = groups.iter().max_by_key(|(response, these)| (these.len(), *response)) else { return String::new() };
    let verb = match most {
        CollisionResponse::Block => "Blocks",
        CollisionResponse::Overlap => "Overlaps",
        CollisionResponse::Ignore => "Ignores",
    };
    let others: Vec<String> = groups
        .iter()
        .filter(|(response, these)| response != most && !these.is_empty())
        .map(|(response, these)| format!("{} ({})", these.join(", "), response.name()))
        .collect();
    match others.is_empty() {
        true => format!("{verb} everything"),
        false => format!("{verb} everything but {}", others.join(", ")),
    }
}

/// Things with collision.
fn is_solid(kind: &ObjectKind) -> bool {
    matches!(kind, ObjectKind::Primitive { .. } | ObjectKind::Model { .. } | ObjectKind::Tv { .. })
}

/// Also people and the player.
fn has_surface(kind: &ObjectKind) -> bool {
    is_solid(kind) || matches!(kind, ObjectKind::Player | ObjectKind::Mannequin)
}

/// Every setting of a material's file, in groups (the Material tab; Unreal: a Material's
/// Details and the inputs of its main node). One built from blocks has those its blocks
/// don't make: blend, the PS2 options, and those lit per pixel.
pub(crate) fn material_file_rows(panel: &mut Panel, material: &mut MaterialAsset, commands: &mut Commands) {
    use crate::import_settings::list;
    // A block group has only its blocks.
    if material.kind == MaterialKind::BlockGroup {
        return;
    }
    panel.section("Material", "kind domain surface screen effect post process widget user interface", |ui, _| {
        grid(ui, "material kind", |ui| {
            let hint = "What it's for: on meshes of the level (Surface); over a camera's whole picture (Screen Effect, chosen in a camera's \
                or an Effect Volume's Screen Effects); a widget's picture (Widget, an Image widget showing its file). A screen \
                effect or a widget is made from blocks";
            let before = material.kind;
            list(ui, "Kind", hint, &mut material.kind, &MaterialKind::MATERIALS.map(|kind| (kind, kind.name())));
            // Those are made from blocks: what a new one of its kind starts with.
            if material.kind != before && material.kind != MaterialKind::Surface && material.graph.is_none() {
                material.graph = Some(MaterialGraph::new_of(material.kind));
            }
        });
    });
    // A screen effect's or widget's blocks make all of it.
    if material.kind != MaterialKind::Surface {
        return;
    }
    let blocks = material.graph.is_some();
    if !blocks {
        material_plain_rows(panel, material, commands);
    }
    panel.section("See-Through and Cut-Out", "blend mode opaque solid see-through transparent translucent glass cut-out masked alpha additive opacity", |ui, _| {
        grid(ui, "material blend", |ui| {
            let hint = match blocks {
                false => "Solid; See-through as its opacity and its texture's alpha say (glass, smoke: needs no baked light, so Movable); \
                    Cut-out where its texture's alpha is under a half (leaves, a fence); Added: its colour added to what's behind (light, sparks)",
                true => "Solid; See-through as its blocks' See-through says (glass, smoke: needs no baked light, so Movable); Cut-out \
                    where their Cut-out is under a half (leaves, a fence); Added: its colour added to what's behind (light, sparks)",
            };
            let choices = [(Blend::Solid, "Solid"), (Blend::SeeThrough, "See-through"), (Blend::CutOut, "Cut-out"), (Blend::Added, "Added")];
            list(ui, "Blend", hint, &mut material.blend, &choices);
            if material.blend == Blend::SeeThrough && !blocks {
                // Shown in per cent.
                let mut opacity = material.colour[3] * 100.0;
                let old = opacity;
                field(ui, "Opacity", "How solid it is: times its texture's alpha", &mut opacity, &100.0, |ui, v| {
                    ui.add(number_field::slider(ui, v, 0.0..=100.0, "%").fixed_decimals(0));
                });
                if opacity != old {
                    material.colour[3] = opacity.clamp(0.0, 100.0) / 100.0;
                }
            }
        });
    });
    material_look_rows(panel, material);
}

/// A surface material's Physics section: its Physics Material (Unreal: a Material's Phys
/// Material). None for a screen effect's, a widget's or a block group.
pub(crate) fn material_physics_rows(panel: &mut Panel, material: &mut MaterialAsset, commands: &mut Commands) {
    if material.kind != MaterialKind::Surface {
        return;
    }
    panel.section("Physics", PHYSICS_WORDS, |ui, files| {
        grid(ui, "material physics", |ui| {
            let hint = format!("{PHYSICS_HINT}. An object's own (Collision > Physics Material) counts over it");
            field(ui, "Physics Material", &hint, &mut material.physics_material, &None, |ui, v| {
                files.picker(ui, "material physics material", v, ContentKind::PhysicsMaterial, "None", commands);
            });
        });
    });
}

/// What a material's Physics section is found by.
const PHYSICS_WORDS: &str = "physics material phys material friction bounciness surface type footsteps";

/// What a material's Physics Material is.
const PHYSICS_HINT: &str = "What the parts showing it are made of to physics: how they grip and bounce, and the surface \
                            type rays, hits and floors tell game code";

/// A plain material's colour, texture, tiling, movement and glow, which blocks make for one
/// built from them.
fn material_plain_rows(panel: &mut Panel, material: &mut MaterialAsset, commands: &mut Commands) {
    let normal = MaterialAsset::default();
    panel.section("Colour and Texture", "colour color texture tint base albedo image", |ui, files| {
        grid(ui, "material colour", |ui| {
            field(ui, "Colour", "Times its texture: white shows the texture as it is", &mut material.colour, &normal.colour, |ui, c| rgb(ui, "material file colour", &mut c[..3]));
            field(ui, "Texture", "An image in assets/; None for its colour alone", &mut material.texture, &None, |ui, t| {
                files.picker(ui, "material file texture", t, ContentKind::Image, "None", commands);
            });
        });
    });
    panel.section("Tiling and Movement", "tiling repeat scale uv moves scroll panner water conveyor", |ui, _| {
        grid(ui, "material tiling", |ui| {
            field(ui, "Tiling", "How often the texture repeats on the mesh", &mut material.tiling, &normal.tiling, |ui, t| xyz(ui, t, 0.02, 0.01..=200.0, ""));
            field(ui, "Moves", "Textures per second: water, a conveyor belt, static on a screen", &mut material.scroll, &normal.scroll, |ui, v| {
                xyz(ui, v, 0.01, -20.0..=20.0, " /s");
            });
        });
    });
    panel.section("Glow", "glow glows emissive unlit bright brightness bloom neon screen", |ui, _| {
        grid(ui, "material glow", |ui| {
            let hint = "Full brightness in the dark: neon, screens, lamp shades. Place a light next to it to light the room";
            field(ui, "Glows", hint, &mut material.glow, &normal.glow, |ui, v| drop(ui.checkbox(v, "")));
            if material.glow {
                let hint = "Lit per pixel: above 1 it's brighter than the screen shows, with a glow around it (Bloom). Lit per vertex it's as \
                    bright as its colour";
                field(ui, "Glow brightness", hint, &mut material.glow_brightness, &normal.glow_brightness, |ui, v| {
                    ui.add(number(ui, v, 0.02, 0.0..=MOST_GLOW_BRIGHTNESS, ""));
                });
            }
        });
    });
}

/// A material's PS2 options and what it is lit per pixel.
fn material_look_rows(panel: &mut Panel, material: &mut MaterialAsset) {
    let normal = MaterialAsset::default();
    use crate::import_settings::list;
    panel.section("PS2 Look", "filtering blocky smooth nearest linear up close vertex colours baked light tint two sided both sides back faces", |ui, _| {
        grid(ui, "material look", |ui| {
            let hint = "How its texture looks up close: as the texture's own settings say, its pixels as blocks (the PS2's), or blurred \
                together. Blocky or Smooth here keeps a copy of the texture for this material";
            let choices = [(MaterialFilter::Texture, "As Its Texture"), (MaterialFilter::Blocky, "Blocky"), (MaterialFilter::Smooth, "Smooth")];
            list(ui, "Up Close", hint, &mut material.filter, &choices);
            let hint = "What a mesh's vertex colours are: the light baked into them (the PS2 way; what Bake Lighting writes), or colours it's \
                tinted with, lit by the level's lights";
            list(ui, "Vertex Colours", hint, &mut material.vertex_colours, &[(VertexColours::Light, "Baked Light"), (VertexColours::Tint, "Tint")]);
            let hint = "The backs of its faces are drawn too: a curtain, paper, leaves. Otherwise only their fronts";
            field(ui, "Both sides", hint, &mut material.both_sides, &normal.both_sides, |ui, v| drop(ui.checkbox(v, "")));
        });
    });
    panel.section("Lit Per Pixel", "per pixel roughness metal metallic shine highlights pbr", |ui, _| {
        grid(ui, "material surface", |ui| {
            let hint = "Lit per pixel: 0 a mirror's sharp highlights, 1 none (matte). Lit per vertex there are no highlights";
            field(ui, "Roughness", hint, &mut material.roughness, &normal.roughness, |ui, v| part(ui, v));
            field(ui, "Metal", "Lit per pixel: how much like metal it is", &mut material.metallic, &normal.metallic, |ui, v| part(ui, v));
        });
    });
}

/// The settings a material lets its instances and game code change, each under a name of
/// its own (the Material tab; Unreal: a material's parameters, named on their nodes).
pub(crate) fn material_parameter_rows(panel: &mut Panel, material: &mut MaterialAsset) {
    panel.section("Parameters", "parameters instance instances game code names values change", |ui, _| {
        note(ui, "What its instances, and game code while playing, may change of it, each under a name");
        let mut gone = None;
        grid(ui, "material parameters", |ui| {
            for (setting, name) in material.parameters.iter_mut() {
                ui.label(setting.label()).on_hover_text(about_setting(*setting));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(name).desired_width(140.0).hint_text("Its name"))
                        .on_hover_text("The name its instances show and game code sets it by (rendering.set_material_number, _colour, _texture)");
                    if theme::icon_button(ui, icons::X, "Remove this parameter").clicked() {
                        gone = Some(*setting);
                    }
                });
                ui.end_row();
            }
        });
        if let Some(setting) = gone {
            material.parameters.remove(&setting);
        }
        let names: Vec<&String> = material.parameters.values().collect();
        if names.iter().any(|name| name.trim().is_empty()) {
            ui.colored_label(theme::WARNING, format!("{}  A parameter with no name can't be changed", icons::WARNING));
        } else if (1..names.len()).any(|at| names[..at].contains(&names[at])) {
            ui.colored_label(theme::WARNING, format!("{}  Two parameters of one name: only the first is changed", icons::WARNING));
        }
        // Built from blocks, its numbers, colours and textures are named on them.
        let blocks: Vec<&str> = material.graph.iter().flat_map(|graph| graph.parameters()).map(|(name, _)| name).collect();
        if !blocks.is_empty() {
            ui.label(format!("Named on its blocks: {}", blocks.join(", "))).on_hover_text("A Number, Colour or Texture block's Parameter, in its Block settings");
        }
        let made_by_blocks = |setting: &MaterialSetting| material.graph.is_some() && !matches!(setting, MaterialSetting::Roughness | MaterialSetting::Metal);
        let left: Vec<MaterialSetting> =
            MaterialSetting::ALL.into_iter().filter(|setting| !material.parameters.contains_key(setting) && !made_by_blocks(setting)).collect();
        if !left.is_empty() {
            let popup = ui.id().with("add parameter");
            let button = crate::asset_picker::dropdown_button(ui, popup, &format!("{}  Add Parameter", icons::PLUS), theme::TEXT, 190.0);
            crate::asset_picker::dropdown_menu(ui, popup, &button, |ui| {
                ui.set_min_width(150.0);
                for setting in left {
                    if ui.button(setting.label()).on_hover_text(about_setting(setting)).clicked() {
                        material.parameters.insert(setting, setting.label().to_owned());
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            });
        }
    });
}

/// The settings of the block `selected` of a material built from blocks (the Material tab;
/// Unreal: the Material Editor's Details for a node): its values, its name as a parameter,
/// what's wrong with it, and Remove. With none chosen, how to choose and add one.
pub(crate) fn material_block_rows(panel: &mut Panel, graph: &mut MaterialGraph, selected: Option<u32>, compiled: &Compiled, commands: &mut Commands) {
    panel.section("Block", "block node selected value parameter graph blocks", |ui, files| {
        let Some(block) = selected.and_then(|id| graph.block_mut(id)) else {
            ui.weak("Click a block to see its settings here. Right-click the graph to add one");
            return;
        };
        let id = block.id;
        ui.label(egui::RichText::new(block.kind.name()).strong()).on_hover_text(block.kind.about());
        note(ui, block.kind.about());
        grid(ui, "material block", |ui| {
            let key = format!("material block {id}");
            match &mut block.kind {
                BlockKind::Number { value } => field(ui, "Value", "The number it gives", value, &1.0, |ui, v| drop(ui.add(number(ui, v, 0.01, -1000.0..=1000.0, "")))),
                BlockKind::Colour { value } => field(ui, "Colour", "The colour and alpha it gives", value, &[1.0; 4], |ui, c| rgba(ui, &key, c)),
                BlockKind::Texture { file } => field(ui, "Texture", "An image in assets/; None reads white", file, &None, |ui, t| {
                    files.picker(ui, &key, t, ContentKind::Image, "None", commands);
                }),
                BlockKind::Uv { tiling } => field(ui, "Tiling", "How often a texture read at it repeats", tiling, &[1.0; 2], |ui, t| xyz(ui, t, 0.02, -200.0..=200.0, "")),
                BlockKind::MovingUv { speed } => field(ui, "Speed", "How far it moves a second, in textures", speed, &[0.1, 0.0], |ui, v| xyz(ui, v, 0.01, -20.0..=20.0, " /s")),
                BlockKind::Noise { scale } => field(ui, "Size", "How many clouds to a texture's width", scale, &4.0, |ui, v| drop(ui.add(number(ui, v, 0.05, 0.0..=500.0, "")))),
                BlockKind::Frames { columns, rows, speed } => {
                    // (Whole numbers, shown without a point.)
                    let count = |ui: &mut egui::Ui, v: &mut u32| drop(ui.add(crate::number_field::number(ui, v, 0.05, 1..=64, "").custom_formatter(|n, _| format!("{n:.0}"))));
                    field(ui, "Columns", "How many frames across its texture", columns, &4, count);
                    field(ui, "Rows", "How many frames down its texture, read row by row from the top", rows, &4, count);
                    field(ui, "Speed", "Frames a second, round and round; below 0 plays them backwards", speed, &12.0, |ui, v| drop(ui.add(number(ui, v, 0.1, -120.0..=120.0, " /s"))));
                }
                BlockKind::Code { inputs, gives, .. } => {
                    let hint = "The names its code uses for what goes into its pins, each as wide as what goes in (a number with no line)";
                    ui.label("Inputs").on_hover_text(hint);
                    ui.vertical(|ui| {
                        let mut gone = None;
                        for (nth, name) in inputs.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(name).desired_width(140.0).hint_text("Its name"));
                                if ui.small_button(icons::X).on_hover_text("Take this input away").clicked() {
                                    gone = Some(nth);
                                }
                            });
                        }
                        if let Some(nth) = gone {
                            inputs.remove(nth);
                        }
                        if ui.button(format!("{}  Add Input", icons::PLUS)).on_hover_text(hint).clicked() {
                            let name = (b'a'..=b'z').map(|c| (c as char).to_string()).find(|name| !inputs.contains(name)).unwrap_or_else(|| format!("in{}", inputs.len()));
                            inputs.push(name);
                        }
                    });
                    ui.end_row();
                    crate::import_settings::list(ui, "Gives", "What its code returns", gives, &Width::ALL.map(|width| (width, width.name())));
                }
                BlockKind::Group { file } => {
                    let mut chosen = Some(file.clone()).filter(|file| !file.trim().is_empty());
                    field(ui, "Group", "A block group in assets/ (.blocks.ron): its Group Inputs and Outputs are this block's pins", &mut chosen, &None, |ui, t| {
                        files.picker(ui, &key, t, ContentKind::BlockGroup, "None", commands);
                    });
                    *file = chosen.unwrap_or_default();
                    if !file.is_empty() {
                        ui.label("");
                        if ui.button(format!("{}  Open", ContentKind::BlockGroup.icon())).on_hover_text(format!("{file}, in the Material tab")).clicked() {
                            let path = file.clone();
                            commands.queue(move |world: &mut World| crate::material_tab::open(world, &path));
                        }
                        ui.end_row();
                    }
                }
                BlockKind::GroupInput { name, takes } => {
                    ui.label("Name").on_hover_text("Its pin's name on each Group block using this group");
                    ui.add(egui::TextEdit::singleline(name).desired_width(160.0));
                    ui.end_row();
                    let hint = "What it takes: a number, a UV or a colour (with no line: 0, or the mesh's UV)";
                    crate::import_settings::list(ui, "Takes", hint, takes, &Width::ALL.map(|width| (width, width.name())));
                }
                BlockKind::GroupOutput { name } => {
                    ui.label("Name").on_hover_text("Its pin's name on each Group block using this group");
                    ui.add(egui::TextEdit::singleline(name).desired_width(160.0));
                    ui.end_row();
                }
                _ => {}
            }
            if block.kind.takes_parameter() {
                let mut named = block.parameter.is_some();
                let hint = "A parameter: its instances, and game code while playing (rendering.set_material_number, _colour, _texture), \
                    change it by this name";
                ui.label("Parameter").on_hover_text(hint);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut named, "").on_hover_text(hint);
                    match (named, &mut block.parameter) {
                        (true, Some(name)) => drop(ui.add(egui::TextEdit::singleline(name).desired_width(140.0).hint_text("Its name"))),
                        (true, none) => *none = Some(block.kind.name().to_owned()),
                        (false, name) => *name = None,
                    }
                });
                ui.end_row();
            }
        });
        // Its code, given the width there is.
        if let BlockKind::Code { code, .. } = &mut block.kind {
            ui.label("Code").on_hover_text("WGSL: the body of a function of its inputs that ends with return and what it gives");
            ui.add(egui::TextEdit::multiline(code).code_editor().desired_rows(6).desired_width(f32::INFINITY));
        }
        for wrong in compiled.mistakes.get(&id).into_iter().flatten() {
            ui.add(egui::Label::new(egui::RichText::new(format!("{}  {wrong}", icons::WARNING)).color(theme::WARNING)).wrap());
        }
        if block.kind != BlockKind::Output && ui.button(format!("{}  Remove Block", icons::TRASH)).on_hover_text("Takes it and its lines away (Delete)").clicked() {
            graph.remove(id);
        }
    });
}

/// What a setting is, as a parameter.
fn about_setting(setting: MaterialSetting) -> &'static str {
    match setting {
        MaterialSetting::Colour => "Its colour and how solid it is (from code: a colour)",
        MaterialSetting::Texture => "Its texture (from code: an image's path)",
        MaterialSetting::Tiling => "How often its texture repeats (from code: a colour's first two numbers)",
        MaterialSetting::Moves => "How fast its texture moves (from code: a colour's first two numbers)",
        MaterialSetting::Glow => "How brightly it glows; 0 not at all (from code: a number)",
        MaterialSetting::Roughness => "Its roughness, lit per pixel (from code: a number)",
        MaterialSetting::Metal => "How much like metal it is, lit per pixel (from code: a number)",
    }
}

/// A material instance's rows (the Material tab; Unreal: a Material Instance's Details): its
/// parent, with Open, and each parameter its parent names with a tick box; unticked, the
/// parent's value shown greyed. `parent` is the parent as it's drawn, if it's there. Gives
/// true if Open was clicked.
pub(crate) fn material_instance_rows(panel: &mut Panel, material: &mut MaterialAsset, parent: Option<&Resolved>, commands: &mut Commands) -> bool {
    let mut open = false;
    panel.section("Parent", "parent instance base", |ui, files| {
        grid(ui, "material parent", |ui| {
            ui.label("Parent").on_hover_text("The material it's drawn as, with the values ticked below changed");
            ui.horizontal(|ui| {
                files.parent_picker(ui, &mut material.parent, commands);
                if theme::icon_button(ui, icons::ARROW_SQUARE_OUT, "Open its parent in the Material tab").clicked() {
                    open = true;
                }
            });
            ui.end_row();
        });
        let trouble = match parent.and_then(|parent| parent.trouble.as_ref()) {
            Some(nos_engine::material::ParentTrouble::Missing(path)) => Some(format!("{path} isn't there or can't be read: it's drawn plain white")),
            Some(nos_engine::material::ParentTrouble::Loop(round)) => Some(format!("Its parents go round in a loop ({}): it's drawn plain white", round.join(" → "))),
            None => None,
        };
        if let Some(trouble) = trouble {
            ui.add(egui::Label::new(egui::RichText::new(format!("{}  {trouble}", icons::WARNING)).color(theme::WARNING)).wrap());
        }
    });
    panel.section("Parameters", "parameters values instance override change ticked", |ui, files| {
        let Some(parent) = parent.map(|parent| &parent.material) else { return drop(ui.weak("Reading its parent…")) };
        let named = parent.named_parameters();
        if named.is_empty() {
            ui.weak("Its parent names no parameters: add some in its Parameters (or on its blocks), in the Material tab");
            return;
        }
        grid(ui, "material values", |ui| {
            for parameter in named {
                let name = &parameter.name;
                let own = material.values.get(name).cloned();
                let mut ticked = own.is_some();
                let about = parameter.setting.map_or_else(|| about_block_value(&parameter.value), about_setting);
                let hint = format!("{about}. Ticked, this instance's own; unticked, its parent's");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut ticked, "").on_hover_text("Changed in this instance");
                    ui.label(name.as_str()).on_hover_text(&hint);
                });
                let mut value = own.clone().unwrap_or(parameter.value.clone());
                ui.add_enabled_ui(ticked, |ui| ui.horizontal(|ui| value_widget(ui, parameter.setting, &mut value, name, files, commands)));
                ui.end_row();
                match (ticked, own) {
                    (false, Some(_)) => drop(material.values.remove(name)),
                    (true, Some(own)) if own == value => {}
                    (true, _) => drop(material.values.insert(name.clone(), value)),
                    (false, None) => {}
                }
            }
        });
    });
    panel.section("Physics", PHYSICS_WORDS, |ui, files| {
        // Ticked, its own (Unreal: a Material Instance's Phys Material override); unticked,
        // its parent's, greyed.
        let parents = parent.and_then(|parent| parent.material.physics_material.clone()).unwrap_or_default();
        grid(ui, "material instance physics", |ui| {
            let mut ticked = material.physics_material.is_some();
            let hint = format!("{PHYSICS_HINT}. Ticked, this instance's own; unticked, its parent's");
            ui.horizontal(|ui| {
                ui.checkbox(&mut ticked, "").on_hover_text("Changed in this instance");
                ui.label("Physics Material").on_hover_text(&hint);
            });
            let mut value = material.physics_material.clone().unwrap_or(parents);
            ui.add_enabled_ui(ticked, |ui| files.physics_material_picker(ui, "material instance physics material", &mut value, commands));
            ui.end_row();
            material.physics_material = ticked.then_some(value);
        });
    });
    open
}

/// What a block's parameter is, by its value.
fn about_block_value(value: &MaterialValue) -> &'static str {
    match value {
        MaterialValue::Colour(_) => "A Colour block's colour and alpha (from code: a colour)",
        MaterialValue::Texture(_) => "A Texture block's texture (from code: an image's path)",
        _ => "A Number block's number (from code: a number)",
    }
}

/// The box for a parameter's value, as the setting's own row has it (`None`: a block's).
fn value_widget(ui: &mut egui::Ui, setting: Option<MaterialSetting>, value: &mut MaterialValue, name: &str, files: &Files, commands: &mut Commands) {
    let id = format!("material value {name}");
    match value {
        MaterialValue::Colour(colour) => rgba(ui, &id, colour),
        MaterialValue::Texture(texture) => {
            let mut chosen = Some(texture.clone()).filter(|t| !t.is_empty());
            files.picker(ui, &id, &mut chosen, ContentKind::Image, "None", commands);
            *texture = chosen.unwrap_or_default();
        }
        MaterialValue::Pair(pair) if setting == Some(MaterialSetting::Moves) => xyz(ui, pair, 0.01, -20.0..=20.0, " /s"),
        // A UV's tiling or a Moving UV's speed (a block's): either way.
        MaterialValue::Pair(pair) if setting.is_none() => xyz(ui, pair, 0.02, -200.0..=200.0, ""),
        MaterialValue::Pair(pair) => xyz(ui, pair, 0.02, 0.01..=200.0, ""),
        MaterialValue::Number(v) if setting == Some(MaterialSetting::Glow) => drop(ui.add(number(ui, v, 0.02, 0.0..=MOST_GLOW_BRIGHTNESS, ""))),
        // A Number block's: any number.
        MaterialValue::Number(v) if setting.is_none() => drop(ui.add(number(ui, v, 0.01, -1000.0..=1000.0, ""))),
        MaterialValue::Number(v) => part(ui, v),
    }
}

/// One of each shape, in their usual size.
pub fn shapes() -> [Shape; 11] {
    [
        Shape::Cuboid { size: [1.0; 3] },
        Shape::Plane { size: [10.0, 10.0], subdivisions: 19 },
        Shape::Sphere { radius: 0.5 },
        Shape::Cylinder { radius: 0.5, height: 1.0 },
        Shape::Capsule { radius: 0.3, length: 1.0 },
        Shape::Cone { radius: 0.5, height: 1.0 },
        Shape::Torus { radius: 0.5, thickness: 0.2 },
        Shape::Pipe { radius: 0.5, thickness: 0.06, height: 1.0 },
        Shape::Ramp { size: [1.5, 1.0, 2.0] },
        Shape::Stairs { size: [1.2, 1.8, 2.5], steps: 10 },
        Shape::WallWithHole { size: [3.0, 2.7, 0.1], hole: [0.9, 2.05], sill: 0.0 },
    ]
}

pub fn shape_name(shape: &Shape) -> &'static str {
    match shape {
        Shape::Cuboid { .. } => "Cube",
        Shape::Plane { .. } => "Plane",
        Shape::Sphere { .. } => "Sphere",
        Shape::Cylinder { .. } => "Cylinder",
        Shape::Capsule { .. } => "Capsule",
        Shape::Cone { .. } => "Cone",
        Shape::Torus { .. } => "Ring",
        Shape::Pipe { .. } => "Pipe",
        Shape::Ramp { .. } => "Ramp",
        Shape::Stairs { .. } => "Stairs",
        Shape::WallWithHole { .. } => "Wall with opening",
    }
}

/// Cubic metres, about.
fn volume(shape: &Shape) -> f32 {
    use std::f32::consts::PI;
    match *shape {
        Shape::Cuboid { size: [x, y, z] } => x * y * z,
        Shape::Plane { .. } => 0.0,
        Shape::Sphere { radius: r } => 4.0 / 3.0 * PI * r.powi(3),
        Shape::Cylinder { radius: r, height } => PI * r * r * height,
        Shape::Capsule { radius: r, length } => PI * r * r * length + 4.0 / 3.0 * PI * r.powi(3),
        Shape::Cone { radius: r, height } => PI * r * r * height / 3.0,
        Shape::Torus { radius, thickness } => 2.0 * PI * radius * PI * (thickness / 2.0).powi(2),
        Shape::Pipe { radius, thickness, height } => {
            PI * (radius.powi(2) - (radius - thickness).max(0.0).powi(2)) * height
        }
        Shape::Ramp { size: [x, y, z] } | Shape::Stairs { size: [x, y, z], .. } => x * y * z / 2.0,
        Shape::WallWithHole { size: [x, y, z], hole: [w, h], .. } => (x * y - w * h).max(0.0) * z,
    }
}

// ---------------------------------------------------------------------------
// Several objects at once
// ---------------------------------------------------------------------------

/// Copies can't be all shown further away than none are: the distance that was
/// edited takes the other with it.
fn keep_in_order(hide: &mut HideDistance, was: HideDistance) {
    if hide.from > hide.gone {
        if hide.gone != was.gone {
            hide.from = hide.gone;
        } else if hide.from != was.from {
            hide.gone = hide.from;
        }
    }
}

/// Copies each of these fields that was edited.
macro_rules! copy_changes {
    ($to:expr, $before:expr, $after:expr, $($field:ident)*) => {
        {$(if $before.$field != $after.$field {
            $to.$field = $after.$field.clone();
        })*}
    };
}

/// Does to `to` what was done to the main object. What it doesn't have (a lamp
/// has no physics) stays as it is.
///
/// `in_proportion`: Scale's padlock changed the main one's scale, so the others'
/// own scales change by as much (Unreal's Preserve Scale Ratio on several).
pub(crate) fn copy_changes_to(to: &mut LevelObjectData, before: &LevelObjectData, after: &LevelObjectData, in_proportion: bool) {
    if !to.locked && before.transform != after.transform {
        let moved = move_along((&to.transform).into(), (&before.transform).into(), (&after.transform).into(), in_proportion);
        to.transform = (&moved).into();
    }
    copy_kind_changes(&mut to.kind, &before.kind, &after.kind);
    copy_changes!(to, before, after, flicker hidden_in_game);
    // Not onto itself.
    if before.attach != after.attach && after.attach.as_ref().is_none_or(|attach| attach.to != to.name) {
        to.attach.clone_from(&after.attach);
    }
    if has_surface(&to.kind) {
        let (own, was, now) = (&mut to.collision, &before.collision, &after.collision);
        copy_changes!(own, was, now, filter custom overlap_events hit_events);
    }
    copy_volume_changes(&mut to.volume, &before.volume, &after.volume);
    if has_surface(&to.kind) {
        copy_changes!(to, before, after, static_geometry blob_shadow hide_beyond lightmap_resolution light_groups);
        // On or off, kept as set only where it isn't the other's kind's own.
        if before.casts_shadow() != after.casts_shadow() {
            let on = after.casts_shadow();
            to.casts_shadow = (on != to.kind.casts_shadow()).then_some(on);
        }
    }
    if matches!(to.kind, ObjectKind::Model { .. }) && before.copies != after.copies {
        let [was, now] = [before, after].map(|object| CopyChoices(object.copies.clone()));
        let mut choices = CopyChoices(std::mem::take(&mut to.copies));
        for set in was.0.iter().chain(&now.0).filter(|set| was.of(&set.mesh) != now.of(&set.mesh)) {
            let (mut own, was, now) = (choices.of(&set.mesh), was.of(&set.mesh), now.of(&set.mesh));
            copy_changes!(own, was, now, together hide casts_shadow solid);
            match (&mut own.sway, &was.sway, &now.sway) {
                (Some(own), Some(was), Some(now)) => copy_changes!(own, was, now, distance speed painted),
                _ => copy_changes!(own, was, now, sway),
            }
            match (&mut own.leaves, &was.leaves, &now.leaves) {
                (Some(own), Some(was), Some(now)) => copy_changes!(own, was, now, lit_as both_sides full_far_away),
                _ => copy_changes!(own, was, now, leaves),
            }
            choices.set(own);
        }
        to.copies = choices.0;
    }
    if is_solid(&to.kind) {
        copy_changes!(to, before, after, footsteps);
        match (&mut to.physics, &before.physics, &after.physics) {
            (Some(to), Some(before), Some(after)) => copy_changes!(
                to, before, after,
                mass gravity friction bounciness drag spin_drag lock_move lock_turn waits start_speed precise hit_sound
            ),
            (_, Some(_), Some(_)) => {}
            (to, before, after) if before != after => to.clone_from(after),
            _ => {}
        }
        // Mobility set to Static on the main one: Static wins over the others'
        // physics, as on the main one.
        if after.static_geometry && !before.static_geometry {
            set_mobility(to, Mobility::Static);
        } else if to.physics.is_some() {
            to.static_geometry = false;
        }
        copy_changes!(to.look, before.look, after.look, tint texture tiling scroll glow glow_brightness);
        copy_changes!(to.look.sway, before.look.sway, after.look.sway, distance speed painted);
        copy_changes!(to.look.leaves, before.look.leaves, after.look.leaves, lit_as both_sides full_far_away);
        let (to, before, after) = (&mut to.look.layers, &before.look.layers, &after.look.layers);
        copy_changes!(to.red, before.red, after.red, texture tiling);
        copy_changes!(to.green, before.green, after.green, texture tiling);
        copy_changes!(to.blue, before.blue, after.blue, texture tiling);
        copy_changes!(to, before, after, mask);
    }
    // The same tags as the main one: as it has them, order and all. Others:
    // those taken off it go, those added to it come.
    if before.tags != after.tags && to.tags == before.tags {
        to.tags.clone_from(&after.tags);
    } else if before.tags != after.tags {
        to.tags.retain(|t| after.tags.contains(t) || !before.tags.contains(t));
        for tag in after.tags.iter().filter(|t| !before.tags.contains(t)) {
            if !to.tags.contains(tag) {
                to.tags.push(tag.clone());
            }
        }
    }
    if before.actor != after.actor {
        to.actor = actor_changes(to.actor.as_ref(), before.actor.as_ref(), after.actor.as_ref());
    }
}

/// Only the parts of the volume that were edited. The whole volume only when
/// the main object's was added (to those without one) or taken away; the whole shape only when another
/// kind of shape was chosen (and this one hasn't that kind already); a size only
/// on a volume of the same kind.
fn copy_volume_changes(to: &mut Option<CollisionVolume>, before: &Option<CollisionVolume>, after: &Option<CollisionVolume>) {
    let (Some(before), Some(after)) = (before, after) else {
        match (before, after) {
            (None, Some(added)) if to.is_none() => *to = Some(added.clone()),
            (Some(_), None) => *to = None,
            _ => {} // nothing changed, or this one has its own already
        }
        return;
    };
    // Edited, but this one has none: nothing to edit.
    let Some(to) = to else { return };
    let axes = |to: &mut [f32; 3], before: &[f32; 3], after: &[f32; 3]| {
        for i in 0..3 {
            if before[i] != after[i] {
                to[i] = after[i];
            }
        }
    };
    use std::mem::discriminant as kind;
    use VolumeShape as V;
    if kind(&before.shape) != kind(&after.shape) {
        if kind(&to.shape) != kind(&after.shape) {
            to.shape = after.shape;
        }
    } else {
        // Same kind on both sides: its sizes, on a volume of that kind only.
        match (&mut to.shape, &before.shape, &after.shape) {
            (V::Box { half_size: to }, V::Box { half_size: before }, V::Box { half_size: after }) => axes(to, before, after),
            (V::Sphere { radius }, V::Sphere { radius: r0 }, V::Sphere { radius: r1 }) => {
                if r0 != r1 {
                    *radius = *r1;
                }
            }
            (V::Capsule { radius, half_height }, V::Capsule { radius: r0, half_height: h0 }, V::Capsule { radius: r1, half_height: h1 }) => {
                if r0 != r1 {
                    *radius = *r1;
                }
                if h0 != h1 {
                    *half_height = *h1;
                }
            }
            _ => {} // another kind than the main object's: left alone
        }
    }
    axes(&mut to.offset, &before.offset, &after.offset);
    copy_changes!(to, before, after, filter only_tag);
}

fn copy_kind_changes(to: &mut ObjectKind, before: &ObjectKind, after: &ObjectKind) {
    use ObjectKind::*;
    /// The same, for fields that are matched out of an enum.
    macro_rules! copy {
        ($($to:ident $before:ident $after:ident),*) => {
            {$(if $before != $after { $to.clone_from($after); })*}
        };
    }
    if let (
        PointLight { color: c, intensity: i, range: r, mode: m, shadows: s, fog_glow: f, fades_evenly: e, fade_curve: v, shine: h, bounce: b, bulb_size: z, shadow_offset: o, shadow_offset_on_slopes: p, shadows_in_fog: g, warmth: w, colour_from_warmth: u, groups: k, .. }
        | SpotLight { color: c, intensity: i, range: r, mode: m, shadows: s, fog_glow: f, fades_evenly: e, fade_curve: v, shine: h, bounce: b, bulb_size: z, shadow_offset: o, shadow_offset_on_slopes: p, shadows_in_fog: g, warmth: w, colour_from_warmth: u, groups: k, .. },
        PointLight { color: c0, intensity: i0, range: r0, mode: m0, shadows: s0, fog_glow: f0, fades_evenly: e0, fade_curve: v0, shine: h0, bounce: b0, bulb_size: z0, shadow_offset: o0, shadow_offset_on_slopes: p0, shadows_in_fog: g0, warmth: w0, colour_from_warmth: u0, groups: k0, .. }
        | SpotLight { color: c0, intensity: i0, range: r0, mode: m0, shadows: s0, fog_glow: f0, fades_evenly: e0, fade_curve: v0, shine: h0, bounce: b0, bulb_size: z0, shadow_offset: o0, shadow_offset_on_slopes: p0, shadows_in_fog: g0, warmth: w0, colour_from_warmth: u0, groups: k0, .. },
        PointLight { color: c1, intensity: i1, range: r1, mode: m1, shadows: s1, fog_glow: f1, fades_evenly: e1, fade_curve: v1, shine: h1, bounce: b1, bulb_size: z1, shadow_offset: o1, shadow_offset_on_slopes: p1, shadows_in_fog: g1, warmth: w1, colour_from_warmth: u1, groups: k1, .. }
        | SpotLight { color: c1, intensity: i1, range: r1, mode: m1, shadows: s1, fog_glow: f1, fades_evenly: e1, fade_curve: v1, shine: h1, bounce: b1, bulb_size: z1, shadow_offset: o1, shadow_offset_on_slopes: p1, shadows_in_fog: g1, warmth: w1, colour_from_warmth: u1, groups: k1, .. },
    ) = (&mut *to, before, after)
    {
        copy!(c c0 c1, i i0 i1, r r0 r1, m m0 m1, s s0 s1, f f0 f1, e e0 e1, v v0 v1, h h0 h1, b b0 b1, z z0 z1, o o0 o1, p p0 p1, g g0 g1, w w0 w1, u u0 u1, k k0 k1);
    }
    match (to, before, after) {
        (PointLight { length: l, .. }, PointLight { length: l0, .. }, PointLight { length: l1, .. }) => {
            copy!(l l0 l1);
        }
        (SpotLight { angle: a, .. }, SpotLight { angle: a0, .. }, SpotLight { angle: a1, .. }) => {
            copy!(a a0 a1);
        }
        (Sound(to), Sound(before), Sound(after)) => copy_changes!(
            to, before, after,
            sound volume pitch vary_volume vary_pitch looping pause auto_play fade group attenuation
        ),
        (
            Primitive { shape: s, color: c, texture: t, glow: g, glow_brightness: b, .. },
            Primitive { shape: s0, color: c0, texture: t0, glow: g0, glow_brightness: b0, .. },
            Primitive { shape: s1, color: c1, texture: t1, glow: g1, glow_brightness: b1, .. },
        ) => copy!(s s0 s1, c c0 c1, t t0 t1, g g0 g1, b b0 b1),
        (SoundZone(to), SoundZone(before), SoundZone(after)) => {
            copy_changes!(to, before, after, size edge reverb room soft outside)
        }
        (Sky(to), Sky(before), Sky(after)) => copy_changes!(
            to, before, after,
            top horizon ground texture turn_speed stars disc_color disc_size disc_glow disc_height disc_direction
            haze lightning time
        ),
        (Clouds(to), Clouds(before), Clouds(after)) => copy_changes!(
            to, before, after,
            height thickness cover density size wind color dark_color steps
        ),
        (Particles(to), Particles(before), Particles(after)) => copy_changes!(
            to, before, after,
            system rate burst duration repeat delay life area speed spread gravity drag wander size color end_color size_over_life color_over_life speed_over_life texture glow add streak
            collision simulate_on
        ),
        (Tv { video: v, camera: c }, Tv { video: v0, camera: c0 }, Tv { video: v1, camera: c1 }) => {
            copy!(v v0 v1, c c0 c1)
        }
        (Camera(to), Camera(before), Camera(after)) => copy_changes!(to, before, after, fov width far effects),
        (BakeBounds(to), BakeBounds(before), BakeBounds(after)) => copy_changes!(to, before, after, size),
        (NavigationBounds(to), NavigationBounds(before), NavigationBounds(after)) => copy_changes!(to, before, after, size),
        (PostProcessVolume(to), PostProcessVolume(before), PostProcessVolume(after)) => {
            copy_changes!(to, before, after, size priority blend_radius blend_weight enabled unbound effects);
            let (to, before, after) = (&mut to.picture, &before.picture, &after.picture);
            copy_changes!(
                to, before, after,
                exposure toe shoulder bloom bloom_threshold ambient_occlusion occlusion_radius
                volumetric_fog fog_brightness fog_scattering fog_distance fog_baked_light color_levels dither
            );
        }
        (Model { path: p, autoplay: a, .. }, Model { path: p0, .. }, Model { path: p1, autoplay: a1, .. }) => {
            if p0 != p1 {
                p.clone_from(p1);
                a.clone_from(a1);
            }
        }
        _ => {}
    }
}

/// Moves `other` just as far as the main object, and sets the turn and size that
/// were edited; `in_proportion`, scales its own size by as much instead.
fn move_along(mut other: Transform, before: Transform, after: Transform, in_proportion: bool) -> Transform {
    other.translation += after.translation - before.translation;
    if after.rotation != before.rotation {
        other.rotation = after.rotation;
    }
    for axis in 0..3 {
        if after.scale[axis] == before.scale[axis] {
            continue;
        }
        if !in_proportion {
            other.scale[axis] = after.scale[axis];
        } else if before.scale[axis] != 0.0 {
            other.scale[axis] *= after.scale[axis] / before.scale[axis];
        }
    }
    other
}

/// What another object's class becomes after editing the main one's from
/// `before` to `after`. Objects of a different class keep it, unless the class
/// itself was changed.
fn actor_changes(
    old: Option<&ActorData>,
    before: Option<&ActorData>,
    after: Option<&ActorData>,
) -> Option<ActorData> {
    let class = |actor: Option<&ActorData>| actor.map(|a| a.class.clone());
    let (Some(before), Some(after)) = (before, after.filter(|_| class(before) == class(after))) else {
        return after.cloned();
    };
    let mut new = old.cloned()?;
    if new.class != after.class {
        return Some(new);
    }
    for name in before.fields.keys().chain(after.fields.keys()) {
        if before.fields.get(name) != after.fields.get(name) {
            match after.fields.get(name) {
                Some(value) => new.fields.insert(name.clone(), value.clone()),
                None => new.fields.remove(name),
            };
        }
    }
    Some(new)
}

/// Class picker and the class's fields. Only fields that differ from the
/// defaults are stored; the arrow resets one. The picker offers the object classes,
/// or with `for_component` the component classes (`ActorClass::component`).
///
/// What the class says about a field (`FieldInfo`, Unreal's `UPROPERTY` meta)
/// gives its name's tooltip, its number's unit and limits, an asset picker for
/// a text naming a file of `assets/`, and greys it out (or hides it) while its
/// edit condition isn't met. Fields that are arrays get `array_field`'s rows,
/// their ids made with `of` (the object shown). With `find` (lowercase), only the
/// fields it finds by their names, without the Class row ("" for all).
fn actor_settings(
    ui: &mut egui::Ui,
    (classes, for_component): (&ActorRegistry, bool),
    actor: &mut Option<ActorData>,
    of: egui::Id,
    find: &str,
    files: &Files,
    commands: &mut Commands,
) {
    // The class by name, so a pasted name changes it.
    let current = actor.as_ref().map_or("None", |a| a.class.as_str()).to_owned();
    let mut chosen = current.clone();
    // Found by its fields' names: only those, without it.
    if find.is_empty() {
        grid(ui, "actor_class_row", |ui| {
            let what = if for_component { "The game's class on this component" } else { "The game's class this object is" };
            field(ui, "Class", what, &mut chosen, &"None".to_owned(), |ui, chosen| {
                egui::ComboBox::from_id_salt("actor_class").selected_text(chosen.as_str()).show_ui(ui, |ui| {
                    for name in std::iter::once("None").chain(offered_classes(classes, for_component)) {
                        if ui.selectable_label(*chosen == name, name).clicked() {
                            *chosen = name.to_owned();
                        }
                    }
                });
            });
        });
    }
    if chosen != current {
        match chosen.as_str() {
            "None" => *actor = None,
            name if classes.0.get(name).is_some_and(|class| class.component == for_component) => *actor = Some(ActorData::new(name)),
            name => property_menu::cannot_paste(ui.ctx(), "Class", name),
        }
    }
    let Some(actor) = actor else { return };
    // Its fields' favourites are the class's (`details_view`).
    details_view::set_group(ui.ctx(), &details_view::class_group(&actor.class));
    let Some(class) = classes.0.get(&actor.class) else {
        ui.colored_label(
            theme::WARNING,
            "This class doesn't exist. Was it renamed, or not registered with add_actor?",
        );
        return;
    };
    field_rows(ui, &class.fields, &mut actor.fields, of, find, files, commands);
}

/// The classes a Class dropdown offers: the object classes, or with `for_component`
/// the component classes, as Unreal keeps actor and component classes apart.
fn offered_classes(classes: &ActorRegistry, for_component: bool) -> impl Iterator<Item = &str> {
    classes.0.iter().filter(move |(_, class)| class.component == for_component).map(|(name, _)| name.as_str())
}

/// What a field's row is found by: its name as shown and as in the code, lowercase.
fn search_words(class: &FieldList, name: &str) -> String {
    format!("{}\n{}", class.display_name(name), name).to_lowercase()
}

/// The rows of `class`'s fields, a class's or a kind of data's, over their `values`
/// (only those that differ from the defaults are kept there); only the rows `find`
/// (lowercase) finds, all with "".
fn field_rows(
    ui: &mut egui::Ui,
    class: &FieldList,
    values: &mut BTreeMap<String, Value>,
    of: egui::Id,
    find: &str,
    files: &Files,
    commands: &mut Commands,
) {
    // One grid, so the names line up: name, value, reset arrow. An array's rows
    // fill the first two columns, its boxes as wide as a text field's, so the
    // reset arrows of the other fields stay on the panel.
    egui::Grid::new("actor_fields").num_columns(3).show(ui, |ui| {
        for (name, default) in &class.defaults {
            if !find.is_empty() && !search_words(class, name).contains(find) {
                continue;
            }
            let info = class.info(name);
            // Unreal's EditCondition: greyed out, or with EditConditionHides
            // not shown, while the field it names isn't on.
            let enabled = class.editable(name, values);
            if !enabled && info.edit_condition_hides {
                continue;
            }
            let mut value = values.get(name).unwrap_or(default).clone();
            // As Unreal shows a property's name (`signed_by` is "Signed By"), or
            // as the class says (`DisplayName`).
            let shown_name = class.display_name(name);
            if !details_view::shows_row(ui, &shown_name, value != *default) {
                continue;
            }
            let label = ClassLabel { of, name, text: &shown_name, info, enabled };
            if let Some(kind) = class.arrays.get(name) {
                let object_class = class.objects.get(name).or_else(|| class.data.get(name)).or_else(|| class.rows.get(name)).map_or("", String::as_str);
                let field = ClassArray { label, kind: *kind, object_class };
                match class_array(ui, field, &value, default, files, commands) {
                    // Only what differs from the default is stored.
                    Some(value) if value == *default => drop(values.remove(name)),
                    Some(value) => drop(values.insert(name.clone(), value)),
                    None => {}
                }
                continue;
            }
            if let Some(object_class) = class.objects.get(name) {
                class_object(ui, ClassObject { label, class: object_class }, values, default, files, commands);
                continue;
            }
            if class.calls.contains(name) {
                class_event_call(ui, label, values, default, files, commands);
                continue;
            }
            if let Some(kind) = class.rows.get(name) {
                class_row(ui, label, kind, values, default, files, commands);
                continue;
            }
            let label = label.show(ui);
            // Its name drags a number, as on every row (`number_field`), and
            // shows the field's tooltip.
            let changed = number_field::with_name_drag(ui, &label, &shown_name, &info.tooltip, |ui| {
                greyed_unless(ui, enabled, |ui| match &mut value {
                    Value::Bool(b) => ui.checkbox(b, "").changed(),
                    Value::String(text) if class.data.contains_key(name) => {
                        ui.push_id(of.with(name), |ui| files.class_data_picker(ui, name, text, &class.data[name], commands)).inner
                    }
                    Value::String(text) => match info.asset {
                        Some(kind) => ui.push_id(of.with(name), |ui| files.class_asset_picker(ui, name, text, kind, commands)).inner,
                        None => {
                            // As wide also where all the other boxes of the column are narrower.
                            let sized = |ui: &mut egui::Ui| {
                                ui.set_width(CLASS_TEXT_WIDTH);
                                ui.add(egui::TextEdit::singleline(text).desired_width(CLASS_TEXT_WIDTH)).changed()
                            };
                            ui.scope(sized).inner
                        }
                    },
                    Value::Number(number) => {
                        // Keep whole numbers whole: the field may be an integer.
                        let is_whole = matches!(default, Value::Number(Number::Integer(_)));
                        let old = number.into_f64();
                        let mut n = old;
                        let whole = whole_range(info);
                        let range = if is_whole { *whole.start() as f64..=*whole.end() as f64 } else { info.range() };
                        let field = number_field::number(ui, &mut n, if is_whole { 1.0 } else { 0.05 }, range, unit_of(info));
                        // A value outside the limits in the level stays as it is
                        // until it's edited (Unreal's ClampMin only stops an edit).
                        let field = field.clamp_existing_to_range(false);
                        let field = if is_whole { field.fixed_decimals(0) } else { field };
                        ui.add(field);
                        if n != old {
                            *number = class_number(n, is_whole);
                        }
                        // Dragged by its name too, so not the box's `changed`.
                        n != old
                    }
                    _ => {
                        ui.weak("set in code");
                        false
                    }
                })
            });
            if changed {
                values.insert(name.clone(), value);
            }
            if enabled && values.contains_key(name) && ui.small_button(icons::ARROW_COUNTER_CLOCKWISE).on_hover_text("Reset to Default").clicked() {
                values.remove(name);
            }
            ui.end_row();
            let current = values.get(name).unwrap_or(default).clone();
            match class_field_menu(ui, &shown_name, row_rect(ui, label.rect), &current, default, enabled, info) {
                // Only what differs from the default is stored.
                Some(value) if value == *default => drop(values.remove(name)),
                Some(value) => drop(values.insert(name.clone(), value)),
                None => {}
            }
        }
    });
}

/// A class's number as the level keeps it: a whole one whole, another to three
/// decimals.
fn class_number(n: f64, is_whole: bool) -> Number {
    if is_whole {
        Number::Integer(n.round() as i64)
    } else {
        Number::new((n * 1000.0).round() / 1000.0)
    }
}

/// A number kept within a class field's limits (`ClampMin` / `ClampMax`).
fn within_limits(n: f64, info: &FieldInfo) -> f64 {
    // `range` is always one `clamp` takes (no NaN, the most not below the least).
    let range = info.range();
    n.clamp(*range.start(), *range.end())
}

/// The whole numbers within a class field's limits: the least rounded up, the
/// most down (a least of 0.5 lets 1 through, not 0); all of them for none.
fn whole_range(info: &FieldInfo) -> std::ops::RangeInclusive<i64> {
    let range = info.range();
    // Casts saturate: no limit is i64::MIN or i64::MAX.
    let (least, most) = (range.start().ceil() as i64, range.end().floor() as i64);
    least..=most.max(least)
}

/// A whole number kept within a class field's limits.
fn whole_within_limits(n: i64, info: &FieldInfo) -> i64 {
    let range = whole_range(info);
    n.clamp(*range.start(), *range.end())
}

/// What's shown after a class field's numbers: its unit (Unreal's `Units`), as
/// the engine's own fields show theirs (`" m"`, `"°"`), or nothing.
fn unit_of(info: &FieldInfo) -> &'static str {
    match info.units {
        None => "",
        Some(Unit::Metres) => " m",
        Some(Unit::Degrees) => "°",
        Some(Unit::Radians) => " rad",
        Some(Unit::Seconds) => " s",
        Some(Unit::Kilograms) => " kg",
        Some(Unit::MetresPerSecond) => " m/s",
        Some(Unit::DegreesPerSecond) => "°/s",
        Some(Unit::Percent) => "%",
        Some(Unit::Pixels) => " px",
    }
}

/// Whether a light's Fade curve, Shine and Bounce do anything, lit by `lighting`.
fn light_settings_used(lighting: LightingMethod, is_point: bool, mode: LightMobility, fades_evenly: bool) -> [bool; 3] {
    match lighting {
        // Every light fades evenly, none has shiny spots, and the bake bounces.
        LightingMethod::PerVertex => [true, false, mode != LightMobility::Dynamic],
        LightingMethod::PerPixel => [fades_evenly, true, is_point],
    }
}

/// Whether a light's settings about its shadows do anything: all only when lit per
/// pixel.
struct ShadowSettingsUsed {
    bulb_size: bool,
    /// Shadow offset, and on slopes.
    offsets: bool,
    in_fog: bool,
}

impl ShadowSettingsUsed {
    fn new(files: &Files, shadows: bool, fog_glow: f32) -> Self {
        let per_pixel = files.lighting == LightingMethod::PerPixel;
        let cast = per_pixel && shadows && files.real_time_shadows;
        // Without shadows a bulb's shiny spots are still as big as it is.
        Self { bulb_size: per_pixel, offsets: cast, in_fog: cast && fog_glow > 0.0 && files.volumetric_fog }
    }
}

/// The three Light groups side by side, each on or off.
fn light_groups(ui: &mut egui::Ui, groups: &mut LightGroups) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for group in 1..=LightGroups::COUNT {
            let mut on = groups.has(group);
            ui.toggle_value(&mut on, group.to_string());
            *groups = groups.with(group, on);
        }
    });
}

/// A section's seldom used rows, folded away under "Advanced" until opened (Unreal:
/// a category's Advanced). `open`: shown anyway, as what's searched for is there.
/// Where only some rows show (only changed ones, the pinned), these do without the
/// fold.
fn advanced(ui: &mut egui::Ui, open: bool, rows: impl FnOnce(&mut egui::Ui)) {
    if details_view::picks_rows(ui) {
        return rows(ui);
    }
    let title = egui::RichText::new("Advanced").color(theme::TEXT_DIM);
    // Opened by a search it's another fold, so afterwards it's as the user left it.
    let salt = if open { "advanced found" } else { "advanced" };
    let fold = egui::CollapsingHeader::new(title).id_salt(salt).icon(theme::tree_arrow).open(open.then_some(true));
    let mut rows = Some(rows);
    fold.show_unindented(ui, |ui| rows.take().map(|rows| rows(ui)));
    if let Some(rows) = rows {
        // Folded: still there for the section's Copy All and Paste All, drawn
        // unseen and out of the mouse's way.
        let aside = egui::Rect::from_min_size(egui::pos2(-10_000.0, -10_000.0), ui.max_rect().size());
        rows(&mut ui.new_child(egui::UiBuilder::new().max_rect(aside).sizing_pass().invisible()));
    }
}

/// [`field`], its name and value greyed out unless `enabled`: where the setting
/// does nothing.
fn field_where<T: Clone + PartialEq + Serialize + DeserializeOwned>(
    ui: &mut egui::Ui,
    enabled: bool,
    label: &str,
    hint: &str,
    value: &mut T,
    default: &T,
    widget: impl FnOnce(&mut egui::Ui, &mut T),
) {
    let name = |ui: &mut egui::Ui| {
        ui.add_enabled(enabled, egui::Label::new(label)).on_hover_text(hint).on_disabled_hover_text(hint);
    };
    field_row(ui, label, hint, name, value, Some(default), |ui, v| greyed_unless(ui, enabled, |ui| widget(ui, v)));
}

/// Draws `add` greyed out unless `enabled` (a class field whose edit condition
/// isn't met); where it's enabled, straight into `ui`, as any other row's value.
fn greyed_unless<R>(ui: &mut egui::Ui, enabled: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if enabled {
        add(ui)
    } else {
        ui.add_enabled_ui(false, add).inner
    }
}

/// The name cell of a class field, and what's said about the field.
#[derive(Clone, Copy)]
struct ClassLabel<'a> {
    /// The object shown.
    of: egui::Id,
    /// The field's name, as saved.
    name: &'a str,
    /// As shown.
    text: &'a str,
    info: &'a FieldInfo,
    /// Its edit condition is met (else greyed out).
    enabled: bool,
}

impl ClassLabel<'_> {
    /// The name, greyed out where it can't be edited, with the field's tooltip
    /// (shown greyed out too, as Unreal's).
    fn show(&self, ui: &mut egui::Ui) -> egui::Response {
        let label = ui.add_enabled(self.enabled, egui::Label::new(self.text));
        let hint = self.info.tooltip.as_str();
        if hint.is_empty() {
            return label;
        }
        label.on_hover_text(hint).on_disabled_hover_text(hint)
    }
}

/// How wide a class's text field is, and each text of its arrays.
const CLASS_TEXT_WIDTH: f32 = 130.0;

/// A class field naming another object, for [`class_object`].
struct ClassObject<'a> {
    label: ClassLabel<'a>,
    /// The class the object must have, "" for any.
    class: &'a str,
}

/// A class field naming another object of the level (`ObjectRef<T>` in Rust,
/// a `nos::Entity` in C++; Unreal's `TObjectPtr<AActor>`): an object picker over
/// the level's objects of its class, its reset arrow and its right-click menu,
/// whose value is the object's name or none as TV > Camera's. The name is kept
/// in `values` only where it differs from the default.
fn class_object(ui: &mut egui::Ui, field: ClassObject, values: &mut BTreeMap<String, Value>, default: &Value, files: &Files, commands: &mut Commands) {
    let ClassLabel { of, name, text, enabled, .. } = field.label;
    // As TV > Camera's: the name, or none for "".
    let chosen_in = |value: &Value| Option::<String>::from_value(value).flatten();
    let default_chosen = chosen_in(default);
    let store = |values: &mut BTreeMap<String, Value>, chosen: Option<String>| {
        if chosen == default_chosen {
            values.remove(name);
        } else {
            values.insert(name.to_owned(), chosen.value());
        }
    };
    let label = field.label.show(ui);
    let mut chosen = chosen_in(values.get(name).unwrap_or(default));
    // Its id is the object's and the field's.
    let id = class_array_id(name);
    let changed = greyed_unless(ui, enabled, |ui| ui.push_id(of.with(name), |ui| files.class_object_picker(ui, &id, &mut chosen, field.class, commands)).inner);
    if changed {
        store(values, chosen);
    }
    if enabled && values.contains_key(name) && ui.small_button(icons::ARROW_COUNTER_CLOCKWISE).on_hover_text("Reset to Default").clicked() {
        values.remove(name);
    }
    ui.end_row();
    // Copied and pasted as TV > Camera's: `Some("…")` or `None`.
    let current = chosen_in(values.get(name).unwrap_or(default));
    let rect = row_rect(ui, label.rect);
    if let Some(pasted) = property_menu::row(ui, text, rect, &current, Some(&default_chosen.clone()), enabled) {
        store(values, pasted);
    }
}

/// A class field that's an array, for [`class_array`].
struct ClassArray<'a> {
    label: ClassLabel<'a>,
    /// Its elements' kind.
    kind: FieldKind,
    /// For an array of objects, the class they must have ("" for any); for one of
    /// data assets, their kind of data; for one of rows, the kind of their tables'
    /// rows ("" for any).
    object_class: &'a str,
}

/// The id of a class field's array (`--properties-item-menu "class.lines,0"`),
/// apart from Tags' even where a class has a field called `tags`.
fn class_array_id(name: &str) -> String {
    format!("class.{name}")
}

/// A class field that's an array (`Vec<T>` in Rust, `std::vector<T>` in C++;
/// Unreal's `TArray`), as Details > Tags: `array_field`'s rows, each element a
/// box of the field's kind (a number box with the field's unit and limits, a
/// whole number's, a check box, a text box or, for texts naming an asset, an
/// asset picker of its kind; an object picker for an array of objects). Gives
/// the new array if it changed.
fn class_array(ui: &mut egui::Ui, field: ClassArray, value: &Value, default: &Value, files: &Files, commands: &mut Commands) -> Option<Value> {
    let ClassLabel { name, info, .. } = field.label;
    let id = class_array_id(name);
    fn row<'a, T>(id: &'a str, label: ClassLabel<'a>, new: T) -> Array<'a, T> {
        let ClassLabel { of, text, info, enabled, .. } = label;
        Array { id, of, label: text, hint: &info.tooltip, enabled, default: &[], new, within: None }
    }
    let (range, unit) = (info.range(), unit_of(info));
    // Pasted numbers kept within the field's limits, as what's dragged or typed.
    let float_within = |n: f64| within_limits(n, info);
    let whole_within = |n: i64| whole_within_limits(n, info);
    match field.kind {
        FieldKind::Float => typed_array(ui, Array { within: Some(&float_within), ..row(&id, field.label, float_within(0.0)) }, value, default, |ui, _, n: &mut f64| {
            let old = *n;
            ui.add(number_field::number(ui, n, 0.05, range.clone(), unit).clamp_existing_to_range(false));
            if *n != old {
                // As a class's number field keeps it.
                *n = (*n * 1000.0).round() / 1000.0;
            }
        }),
        FieldKind::Int => typed_array(ui, Array { within: Some(&whole_within), ..row(&id, field.label, whole_within(0)) }, value, default, |ui, _, n: &mut i64| {
            // (No limit: as far as a whole number goes.)
            let whole = whole_range(info);
            ui.add(number_field::number(ui, n, 1.0, whole, unit).clamp_existing_to_range(false).fixed_decimals(0));
        }),
        FieldKind::Bool => typed_array(ui, row(&id, field.label, false), value, default, |ui, _, on: &mut bool| drop(ui.checkbox(on, ""))),
        FieldKind::Text => match info.asset {
            Some(kind) => typed_array(ui, row(&id, field.label, String::new()), value, default, |ui, id, path: &mut String| {
                beside_resets(ui, |ui| files.class_asset_picker(ui, &format!("{name} {id:?}"), path, kind, commands));
            }),
            None => typed_array(ui, row(&id, field.label, String::new()), value, default, |ui, id, text: &mut String| {
                // As wide as a class's text field: the grid's third column (the
                // other fields' reset arrows) stays on the panel.
                array_field::text(ui, id, text, "", Some(CLASS_TEXT_WIDTH), str::to_owned);
            }),
        },
        FieldKind::Data => typed_array(ui, row(&id, field.label, String::new()), value, default, |ui, id, path: &mut String| {
            beside_resets(ui, |ui| files.class_data_picker(ui, &format!("{name} {id:?}"), path, field.object_class, commands));
        }),
        // Unreal's TArray<TObjectPtr<AActor>>: an object picker per element,
        // each its own (its eyedropper picks for that element).
        FieldKind::Object => typed_array(ui, row(&id, field.label, None), value, default, |ui, id, chosen: &mut Option<String>| {
            beside_resets(ui, |ui| files.class_object_picker(ui, &format!("{} {id:?}", class_array_id(name)), chosen, field.object_class, commands));
        }),
        // Unity's UnityEvent: each element an object picker, and under it the
        // dropdown of that object's events.
        FieldKind::EventCall => {
            let mut items = CallValue::list(value);
            let defaults = CallValue::list(default);
            let enabled = field.label.enabled;
            let array = Array { default: &defaults, ..row(&id, field.label, CallValue::default()) };
            // The elements' events by their place (`--properties-picker "event class.tell,0"`).
            let mut index = 0;
            let changed = array_field::array_with_children(
                ui,
                array,
                &mut items,
                |ui, id, call| {
                    ui.push_id(id, |ui| {
                        beside_resets(ui, |ui| call_object_picker(ui, &format!("{} {id:?}", class_array_id(name)), call, files, commands))
                    });
                },
                |ui, id, call| {
                    event_row(ui, id, &format!("event {},{index}", class_array_id(name)), call, files, enabled);
                    index += 1;
                },
            );
            changed.then(|| Value::Seq(items.into_iter().map(CallValue::value).collect()))
        }
        // Each element a table picker, and under it the dropdown of that table's rows.
        FieldKind::Row => {
            let mut items = RowValue::list(value);
            let defaults = RowValue::list(default);
            let enabled = field.label.enabled;
            let array = Array { default: &defaults, ..row(&id, field.label, RowValue::default()) };
            // The elements' rows by their place (`--properties-picker "row class.rows,0"`).
            let mut index = 0;
            let changed = array_field::array_with_children(
                ui,
                array,
                &mut items,
                |ui, id, at| {
                    ui.push_id(id, |ui| beside_resets(ui, |ui| table_picker(ui, &format!("{} {id:?}", class_array_id(name)), at, field.object_class, files, commands)));
                },
                |ui, id, at| {
                    row_row(ui, id, &format!("row {},{index}", class_array_id(name)), at, files, enabled);
                    index += 1;
                },
            );
            changed.then(|| Value::Seq(items.into_iter().map(RowValue::value).collect()))
        }
    }
}

/// A row field as Properties edits it (Unreal's `FDataTableRowHandle`): the table's
/// path, "" for none, and the row's name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct RowValue {
    table: String,
    row: String,
}

impl ElementValue for RowValue {
    fn from_value(value: &Value) -> Option<Self> {
        let at: RowRef = RowRef::read(value)?;
        Some(RowValue { table: at.table, row: at.row })
    }
    fn value(self) -> Value {
        RowRef::<AnyRow>::new(self.table, self.row).saved()
    }
}

/// What the Row row says.
const ROW_HINT: &str = "Which row of the table: the names of its rows, in its order";

/// A row field's table picker (over the tables whose rows are of `kind`, all for "").
/// Choosing another table that hasn't the row chosen leaves none chosen, as
/// Unreal's row name goes back to None. Gives true if it changed.
fn table_picker(ui: &mut egui::Ui, id: &str, at: &mut RowValue, kind: &str, files: &Files, commands: &mut Commands) -> bool {
    let changed = files.class_table_picker(ui, id, &mut at.table, kind, commands);
    let has = |rows: &[String]| rows.iter().any(|row| row.eq_ignore_ascii_case(at.row.trim()));
    if changed && !files.rows_of(&at.table).is_some_and(has) {
        at.row.clear();
    }
    changed
}

/// The row under a row field's table: **Row**, indented, and a dropdown with a radio
/// button for None and each of that table's rows. One it hasn't (written in the level,
/// or taken out of the table) is shown in the warning colour until another is chosen.
/// `picker` names the dropdown for `--properties-picker`. Gives true if it changed.
fn row_row(ui: &mut egui::Ui, id: egui::Id, picker: &str, at: &mut RowValue, files: &Files, enabled: bool) -> bool {
    ui.horizontal(|ui| {
        ui.add_space(SETTING_INDENT);
        ui.add_enabled(enabled, egui::Label::new("Row")).on_hover_text(ROW_HINT).on_disabled_hover_text(ROW_HINT);
    });
    let rows = files.rows_of(&at.table);
    let open = enabled && !at.table.trim().is_empty();
    let popup = id.with("row");
    if open {
        open_if_asked(ui, picker, popup);
    }
    let changed = greyed_unless(ui, open, |ui| row_dropdown(ui, popup, &mut at.row, rows));
    ui.end_row();
    changed
}

/// The dropdown of a row field's row: None and `rows` (none if the table can't be
/// read) with a radio button each, a row found in any case as game code finds it.
fn row_dropdown(ui: &mut egui::Ui, popup: egui::Id, row: &mut String, rows: Option<&[String]>) -> bool {
    let chosen = rows.unwrap_or_default().iter().find(|r| r.eq_ignore_ascii_case(row.trim()));
    let (text, colour) = match chosen {
        _ if row.trim().is_empty() => ("None".to_owned(), theme::TEXT_DIM),
        Some(found) => (found.clone(), theme::TEXT),
        None => (row.clone(), MISSING),
    };
    let button = dropdown_button(ui, popup, &text, colour, CLASS_TEXT_WIDTH);
    let button = match (chosen, rows) {
        (None, Some(_)) if !row.trim().is_empty() => button.on_hover_text(format!("{row}: the table has no row of this name")),
        (_, None) => button.on_hover_text("The table can't be read, or isn't there"),
        _ => button,
    };
    let mut changed = false;
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(CLASS_TEXT_WIDTH);
        // A long table scrolls (as Unreal's row list does).
        egui::ScrollArea::vertical().max_height(ROWS_HEIGHT).show(ui, |ui| {
            let mut choose = |ui: &mut egui::Ui, name: &str, shown: &str| {
                let is = if name.is_empty() { row.trim().is_empty() } else { chosen.is_some_and(|c| c == name) };
                if ui.radio(is, shown).clicked() {
                    changed = !is;
                    *row = name.to_owned();
                    ui.memory_mut(|m| m.close_popup());
                }
            };
            choose(ui, "", "None");
            for name in rows.unwrap_or_default() {
                choose(ui, name, name);
            }
            if rows.is_some_and(<[String]>::is_empty) {
                ui.weak("It has no rows");
            }
        });
    });
    changed
}

/// How tall a row dropdown's list is before it scrolls.
const ROWS_HEIGHT: f32 = 320.0;

/// A class field that's one row of a table (`RowRef<T>` in Rust, `nos::RowRef<T>` in
/// C++; Unreal's `FDataTableRowHandle`): a table picker of the tables whose rows are of
/// `kind` ("" for any) on its row, its reset arrow, and the **Row** row under it. Kept
/// in `values` only where it differs from the default.
fn class_row(ui: &mut egui::Ui, label: ClassLabel, kind: &str, values: &mut BTreeMap<String, Value>, default: &Value, files: &Files, commands: &mut Commands) {
    let ClassLabel { of, name, enabled, .. } = label;
    let default_at = RowValue::from_value(default).unwrap_or_default();
    let mut at = values.get(name).and_then(RowValue::from_value).unwrap_or_else(|| default_at.clone());
    let before = at.clone();
    label.show(ui);
    let id = class_array_id(name);
    greyed_unless(ui, enabled, |ui| ui.push_id(of.with(name), |ui| table_picker(ui, &id, &mut at, kind, files, commands)));
    if enabled && at != default_at && ui.small_button(icons::ARROW_COUNTER_CLOCKWISE).on_hover_text("Reset to Default").clicked() {
        at = default_at.clone();
    }
    ui.end_row();
    row_row(ui, of.with((name, "row")), &format!("row {id}"), &mut at, files, enabled);
    if at != before {
        if at == default_at {
            values.remove(name);
        } else {
            values.insert(name.to_owned(), at.value());
        }
    }
}

/// An event call as Properties edits it (Unity's persistent call: a target and one
/// of its functions): the object's name, none for "", and the event.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct CallValue {
    object: Option<String>,
    event: String,
}

impl CallValue {
    /// As a placed object keeps one (a Sequence Player's When Finished).
    fn of_call(call: &EventCall) -> Self {
        let object = call.object.name();
        CallValue { object: (!object.is_empty()).then(|| object.to_owned()), event: call.event.clone() }
    }

    fn call(self) -> EventCall {
        self.value().into_rust().unwrap_or_default()
    }
}

impl ElementValue for CallValue {
    fn from_value(value: &Value) -> Option<Self> {
        let (object, event) = EventCall::read(value)?;
        Some(CallValue { object: (!object.is_empty()).then_some(object), event })
    }
    fn value(self) -> Value {
        EventCall::saved(self.object.as_deref().unwrap_or(""), &self.event)
    }
}

/// What the Event row says.
const EVENT_HINT: &str = "What the object is told: the events its class answers, then those every light, sound or object does";

/// The events of the object `call` names; none while it names none.
fn events_of<'a>(call: &CallValue, files: &'a Files) -> &'a [EventInfo] {
    call.object.as_ref().and_then(|object| files.events.get(object)).map_or(&[], Vec::as_slice)
}

/// An event call's object picker (over every object of the level). Choosing
/// another object that doesn't answer the event chosen leaves none chosen, as
/// Unity's "No Function". Gives true if it changed.
fn call_object_picker(ui: &mut egui::Ui, id: &str, call: &mut CallValue, files: &Files, commands: &mut Commands) -> bool {
    let changed = files.class_object_picker(ui, id, &mut call.object, "", commands);
    if changed && !events_of(call, files).iter().any(|e| e.name == call.event) {
        call.event.clear();
    }
    changed
}

/// The row under an event call's object: **Event**, indented, and a dropdown with a
/// radio button for each event that object answers (`answered_by`), each with what
/// it does. One it doesn't answer (written in the level, or the class changed) is
/// shown in the warning colour until another is chosen. `picker` names the dropdown
/// for `--properties-picker`. Gives true if it changed.
fn event_row(ui: &mut egui::Ui, id: egui::Id, picker: &str, call: &mut CallValue, files: &Files, enabled: bool) -> bool {
    ui.horizontal(|ui| {
        ui.add_space(SETTING_INDENT);
        ui.add_enabled(enabled, egui::Label::new("Event")).on_hover_text(EVENT_HINT).on_disabled_hover_text(EVENT_HINT);
    });
    let events = events_of(call, files);
    let open = enabled && call.object.is_some();
    let popup = id.with("event");
    if open {
        open_if_asked(ui, picker, popup);
    }
    let changed = greyed_unless(ui, open, |ui| event_dropdown(ui, popup, &mut call.event, events));
    ui.end_row();
    changed
}

/// The dropdown of an event call's event: `events` with a radio button each.
fn event_dropdown(ui: &mut egui::Ui, popup: egui::Id, event: &mut String, events: &[EventInfo]) -> bool {
    let chosen = events.iter().find(|e| e.name == *event);
    let (text, colour) = match chosen {
        _ if event.is_empty() => ("None".to_owned(), theme::TEXT_DIM),
        Some(_) => (display_name(event, false), theme::TEXT),
        None => (display_name(event, false), MISSING),
    };
    let hint = |e: &EventInfo| if e.tooltip.is_empty() { e.name.clone() } else { format!("{}: {}", e.name, e.tooltip) };
    let button = dropdown_button(ui, popup, &text, colour, CLASS_TEXT_WIDTH);
    let button = match chosen {
        Some(e) => button.on_hover_text(hint(e)),
        None if !event.is_empty() => button.on_hover_text(format!("{event}: the object doesn't answer this event")),
        None => button,
    };
    let mut changed = false;
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(CLASS_TEXT_WIDTH);
        if events.is_empty() {
            ui.weak("It answers no events");
        }
        for each in events {
            if ui.radio(*event == each.name, display_name(&each.name, false)).on_hover_text(hint(each)).clicked() {
                changed = *event != each.name;
                event.clone_from(&each.name);
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
    changed
}

/// A class field that's one event call (`EventCall` in Rust, `nos::EventCall` in
/// C++): an object picker on its row, its reset arrow and right-click menu, and the
/// **Event** row under it. Kept in `values` only where it differs from the default.
fn class_event_call(ui: &mut egui::Ui, label: ClassLabel, values: &mut BTreeMap<String, Value>, default: &Value, files: &Files, commands: &mut Commands) {
    let ClassLabel { of, name, text, enabled, .. } = label;
    let default_call = CallValue::from_value(default).unwrap_or_default();
    let mut call = values.get(name).and_then(CallValue::from_value).unwrap_or_else(|| default_call.clone());
    let before = call.clone();
    let shown = label.show(ui);
    let id = class_array_id(name);
    greyed_unless(ui, enabled, |ui| ui.push_id(of.with(name), |ui| call_object_picker(ui, &id, &mut call, files, commands)));
    if enabled && call != default_call && ui.small_button(icons::ARROW_COUNTER_CLOCKWISE).on_hover_text("Reset to Default").clicked() {
        call = default_call.clone();
    }
    ui.end_row();
    let rect = row_rect(ui, shown.rect);
    if let Some(pasted) = property_menu::row(ui, text, rect, &call, Some(&default_call), enabled) {
        call = pasted;
    }
    event_row(ui, of.with((name, "event")), &format!("event {id}"), &mut call, files, enabled);
    if call != before {
        if call == default_call {
            values.remove(name);
        } else {
            values.insert(name.to_owned(), call.value());
        }
    }
}

/// Draws a picker in an array's row, which has no reset arrow of its own, as narrow as
/// the other fields' are: theirs stay on the panel beside it (a picker fills what it
/// sees of its row).
fn beside_resets(ui: &mut egui::Ui, picker: impl FnOnce(&mut egui::Ui) -> bool) {
    let clip = ui.clip_rect();
    let resets = RESET_ROOM + ui.spacing().item_spacing.x + theme::PANEL_MARGIN as f32;
    ui.set_clip_rect(clip.with_max_x((clip.right() - resets).max(ui.cursor().min.x)));
    picker(ui);
    ui.set_clip_rect(clip);
}

/// [`class_array`] for one kind of element, `T` (what `value` and `default`
/// hold, read with [`ElementValue`]). Each element's widgets get the element's
/// own id, so their ids are the object's and the field's.
fn typed_array<T: ElementValue>(
    ui: &mut egui::Ui,
    row: Array<T>,
    value: &Value,
    default: &Value,
    mut element: impl FnMut(&mut egui::Ui, egui::Id, &mut T),
) -> Option<Value> {
    let mut items = T::list(value);
    let default = T::list(default);
    let row = Array { default: &default, ..row };
    let changed = array_field::array(ui, row, &mut items, |ui, id, item| {
        ui.push_id(id, |ui| element(ui, id, item));
    });
    changed.then(|| Value::Seq(items.into_iter().map(T::value).collect()))
}

/// An element of a class's array as Details edits it, and as the level saves it.
trait ElementValue: Clone + PartialEq + Serialize + DeserializeOwned {
    /// Nothing for a value of another kind.
    fn from_value(value: &Value) -> Option<Self>;
    fn value(self) -> Value;
    /// The elements of an array (none if it isn't one).
    fn list(value: &Value) -> Vec<Self> {
        match value {
            Value::Seq(items) => items.iter().filter_map(Self::from_value).collect(),
            _ => Vec::new(),
        }
    }
}

impl ElementValue for f64 {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Number(n) => Some(n.into_f64()),
            _ => None,
        }
    }
    fn value(self) -> Value {
        Value::Number(Number::new(self))
    }
}

impl ElementValue for i64 {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Number(Number::Integer(n)) => Some(*n),
            Value::Number(n) => Some(n.into_f64().round() as i64),
            _ => None,
        }
    }
    fn value(self) -> Value {
        Value::Number(Number::Integer(self))
    }
}

impl ElementValue for bool {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn value(self) -> Value {
        Value::Bool(self)
    }
}

impl ElementValue for String {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::String(text) => Some(text.clone()),
            _ => None,
        }
    }
    fn value(self) -> Value {
        Value::String(self)
    }
}

/// An object's name (none for ""), as an object picker and its row's menu
/// take it; saved as the name, "" for none.
impl ElementValue for Option<String> {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::String(name) => Some((!name.is_empty()).then(|| name.clone())),
            _ => None,
        }
    }
    fn value(self) -> Value {
        Value::String(self.unwrap_or_default())
    }
}

/// The right-click menu of a class field, with the field's own kind of value:
/// words, a check box, a whole number (as the field may be an integer) or a
/// number, a pasted number kept within the field's limits. Other kinds ("set in
/// code"), and a field greyed out by its edit condition (not `enabled`), can
/// only be copied.
fn class_field_menu(ui: &egui::Ui, label: &str, rect: egui::Rect, current: &Value, default: &Value, enabled: bool, info: &FieldInfo) -> Option<Value> {
    match (current, default) {
        (Value::Bool(v), Value::Bool(d)) => property_menu::row(ui, label, rect, v, Some(d), enabled).map(Value::Bool),
        (Value::String(v), Value::String(d)) => property_menu::row(ui, label, rect, v, Some(d), enabled).map(Value::String),
        (Value::Number(v), Value::Number(Number::Integer(d))) => {
            let v = v.into_f64().round() as i64;
            let pasted = property_menu::row(ui, label, rect, &v, Some(d), enabled)?;
            // Reset to Default puts back the class's default as it is.
            let pasted = if pasted == *d { pasted } else { whole_within_limits(pasted, info) };
            Some(Value::Number(Number::Integer(pasted)))
        }
        (Value::Number(v), Value::Number(d)) => {
            let (v, d) = (v.into_f64(), d.into_f64());
            let pasted = property_menu::row(ui, label, rect, &v, Some(&d), enabled)?;
            let pasted = if pasted == d { pasted } else { within_limits(pasted, info) };
            Some(Value::Number(Number::new(pasted)))
        }
        _ => property_menu::row(ui, label, rect, current, Some(default), false),
    }
}

/// What finds [`Leaves`] in Search settings.
const LEAF_WORDS: &str = "leaves leaf foliage grass plants trees bush crown light lit as ground normals both sides two-sided double \
    sided back faces curtain paper full far away cut out alpha coverage mipmaps thin";

/// What a surface can be lit as, with the names shown.
const LIT_AS: [(LitAs, &str, &str); 3] = [
    (LitAs::Itself, "Itself", "By the way its faces look, as everything else"),
    (LitAs::Ground, "The ground", "As the ground below it: grass, low plants. Their up is the object's, so it can be turned and moved"),
    (LitAs::Crown, "A round crown", "As one round thing: a tree's crown, a bush. Each object in Blender is one, all its materials \
        together. Leaves linked all over a tree there (Alt+D) are in the whole object's crown, unless they have leaves of their own"),
];

/// The rows of how leaves, grass and other thin things are lit and drawn.
fn leaf_rows(ui: &mut egui::Ui, id: &str, leaves: &mut Leaves) {
    let normal = Leaves::default();
    let hint = "What light falls on it as if it were. Leaves turned from the light are dark by themselves: grass is darker than its \
        ground, a crown spotted. If it has cut-out parts only those follow this (see-through ones don't), so a trunk and the ground stay as they are. With \
        Static mobility the light is baked anew";
    field(ui, "Lit as", hint, &mut leaves.lit_as, &normal.lit_as, |ui, lit_as| {
        let name = |of: LitAs| LIT_AS.iter().find(|(other, ..)| *other == of).map_or("", |(_, name, _)| *name);
        egui::ComboBox::from_id_salt((id, "lit_as")).selected_text(name(*lit_as)).show_ui(ui, |ui| {
            for (choice, name, hint) in LIT_AS {
                ui.radio_value(lit_as, choice, name).on_hover_text(hint);
            }
        });
    });
    let hint = "The backs of its faces are drawn too, for leaves, a curtain, a sheet of paper. Otherwise only their fronts are, so in \
        Blender each is there twice. Lit per vertex, light that's baked is that of the front on both sides";
    field(ui, "Show both sides", hint, &mut leaves.both_sides, &normal.both_sides, |ui, v| drop(ui.checkbox(v, "")));
    let hint = "Cut-out leaves and blades are as full far away as close by. Otherwise thin ones vanish, as the texture gets smaller \
        there (Project Settings > Rendering > Mipmaps)";
    field(ui, "Stay full far away", hint, &mut leaves.full_far_away, &normal.full_far_away, |ui, v| drop(ui.checkbox(v, "")));
}

/// The rows of how something sways in the wind.
fn sway_rows(ui: &mut egui::Ui, sway: &mut Sway) {
    let normal = Sway::default();
    let hint = "How far its top moves at most in a wind of strength 1 (Level Settings > Wind), in metres: grass about 0.1, a tree \
        0.3. 0 stays still. What's level with its origin stays put, and it moves more the higher up. \
        Light that's baked and what things bump into stay as they are at rest";
    field(ui, "Sways", hint, &mut sway.distance, &normal.distance, |ui, v| {
        ui.add(number(ui, v, 0.005, 0.0..=MOST_SWAY, " m").max_decimals(3));
    });
    if !sway.is_on() {
        return;
    }
    let hint = "How often it swings back and forth: grass about 0.7 a second, a tree 0.2";
    field(ui, "Swings", hint, &mut sway.speed, &normal.speed, |ui, v| {
        ui.add(number(ui, v, 0.01, 0.0..=MOST_SWAY_SPEED, " /s"));
    });
    let hint = "It moves as painted in Blender, in the mesh's Color Attribute, not by height: black stays put, white moves all \
        the way. For what hangs or is held at its side. Red counts, as for Texture Layers' first texture";
    field(ui, "As painted", hint, &mut sway.painted, &normal.painted, |ui, v| drop(ui.checkbox(v, "")));
}

/// Why it doesn't sway, in red.
fn sway_problem(ui: &mut egui::Ui, problem: Option<&str>) {
    if let Some(problem) = problem.filter(|_| details_view::shows_extras(ui)) {
        let text = format!("{}  Doesn't sway: {problem}", icons::WARNING);
        ui.add(egui::Label::new(egui::RichText::new(text).color(theme::STOP)).wrap());
    }
}

/// Level Settings' rows' names, all of them: the sections' grids share
/// one names' column, the widest, so their values line up.
const WORLD_ROWS: [&str; 9] = ["Rules class", "Player class", "HUD class", "Gravity", "Kill height", "Time scale", "Lighting method", "Wind strength", "Wind direction"];

/// A row for one of the picture's settings, on an Effect Volume.
struct PictureRow {
    setting: PictureSetting,
    name: &'static str,
    hint: &'static str,
    unit: &'static str,
    speed: f64,
}

/// The picture's rows, in order.
const PICTURE_ROWS: [PictureRow; 7] = [
    PictureRow {
        setting: PictureSetting::Exposure,
        name: "Exposure",
        hint: "How much brighter the view is, before its brightest light is fitted in: 1 is twice the light, -1 half",
        unit: " stops",
        speed: 0.02,
    },
    PictureRow {
        setting: PictureSetting::Toe,
        name: "Toe",
        hint: "How much darker the darks get, 0 (as lit) to 1: more contrast",
        unit: "",
        speed: 0.01,
    },
    PictureRow {
        setting: PictureSetting::Shoulder,
        name: "Shoulder",
        hint: "How much of the bright end is pressed together to make room for light brighter than the screen can show. \
               0 cuts it off. Colours darker than 1 minus this stay as lit",
        unit: "",
        speed: 0.01,
    },
    PictureRow {
        setting: PictureSetting::Bloom,
        name: "Bloom",
        hint: "How strong the glow around bright things is, 0 for none. How it's drawn: Project Settings > Rendering > \
               Bloom Quality",
        unit: "",
        speed: 0.01,
    },
    PictureRow {
        setting: PictureSetting::BloomThreshold,
        name: "Bloom threshold",
        hint: "How bright something has to be to glow: 1 is the brightest a screen shows, 0 lets everything glow",
        unit: "",
        speed: 0.01,
    },
    PictureRow {
        setting: PictureSetting::AmbientOcclusion,
        name: "Ambient occlusion",
        hint: "How much darker corners and places where things touch get, of the light that comes from all around \
               (ambient light and what lamps bounce back; not a light's own): 1 is as much as they hide, 0 none. How \
               it's drawn: Project Settings > Rendering > Ambient Occlusion Quality",
        unit: "",
        speed: 0.01,
    },
    PictureRow {
        setting: PictureSetting::OcclusionRadius,
        name: "Occlusion radius",
        hint: "How near things have to be to darken each other so",
        unit: " m",
        speed: 0.01,
    },
];

/// The rows of the fog that light shows up in.
const FOG_ROWS: [PictureRow; 5] = [
    PictureRow {
        setting: PictureSetting::VolumetricFog,
        name: "Volumetric fog",
        hint: "How thick the air is that light shows up in: shafts through a window, cones of spot lights, glows \
               around lamps. About the share of light lost in a metre: 0.02 is haze, 0.2 thick smoke, 0 none. How it's \
               drawn: Project Settings > Rendering > Volumetric Fog Quality. How much a light shows: its Fog glow",
        unit: " / m",
        speed: 0.001,
    },
    PictureRow {
        setting: PictureSetting::FogBrightness,
        name: "Fog brightness",
        hint: "How much of the light it meets the volumetric fog passes on: 1 is white mist, 0 black smoke",
        unit: "",
        speed: 0.01,
    },
    PictureRow {
        setting: PictureSetting::FogScattering,
        name: "Fog scattering",
        hint: "Which way light goes on in the volumetric fog: above 0 on the way it was going, so it's brightest looking \
               towards the light; below 0 back; 0 all ways alike",
        unit: "",
        speed: 0.01,
    },
    PictureRow {
        setting: PictureSetting::FogDistance,
        name: "Fog distance",
        hint: "How far from the view the volumetric fog is worked out; nearer makes it finer. The distance fog's end, \
               when that's nearer",
        unit: " m",
        speed: 0.5,
    },
    PictureRow {
        setting: PictureSetting::FogBakedLight,
        name: "Fog baked light",
        hint: "How much of the baked light the volumetric fog shows: once Build > Bake Lighting has baked them, Baked \
               lights (and a Baked sun or moon) glow in it from the light probes instead of in real time, with what \
               bounces off the level. 1 as it is, 0 none, more brighter",
        unit: "",
        speed: 0.01,
    },
];

/// A picture setting: a tick box, and its number. Not ticked it's left as it is
/// without it.
fn picture_value(ui: &mut egui::Ui, row: &PictureRow, value: &mut Option<f32>) {
    let normal = Picture::default().get(row.setting);
    let mut on = value.is_some();
    if ui.checkbox(&mut on, "").on_hover_text(row.hint).changed() {
        *value = on.then_some(normal);
    }
    let (least, most) = row.setting.range();
    let decimals = if row.speed < 0.01 { 3 } else { 2 };
    if let Some(value) = value {
        ui.add(number(ui, value, row.speed, least..=most, row.unit).max_decimals(decimals));
    }
}

/// What Colour levels and Dither say about themselves.
const COLOUR_LEVELS_HINT: &str = "Levels per colour channel the whole level is drawn in: 31 is the PS2's 16-bit \
     colour, 0 full colour. Counts in both lighting methods, and only in an Effect Volume set to Everywhere (lit per \
     vertex every surface is drawn in them, for every view at once). Not ticked: the engine's 31";
const DITHER_HINT: &str = "A 4x4 pattern that hides the steps between colour levels. As Colour levels, only in an \
     Effect Volume set to Everywhere. Not ticked: on";

/// An Effect Volume's Colour levels: a tick box and its whole number, greyed
/// unless the volume is set to Everywhere (`everywhere`), where alone it counts.
fn colour_levels_value(ui: &mut egui::Ui, value: &mut Option<f32>, everywhere: bool) {
    ui.add_enabled_ui(everywhere, |ui| {
        let mut on = value.is_some();
        if ui.checkbox(&mut on, "").on_hover_text(COLOUR_LEVELS_HINT).changed() {
            *value = on.then_some(NosEnvironment::default().color_levels);
        }
        if let Some(levels) = value {
            ui.add(number_field::slider(ui, levels, 0.0..=COLOR_LEVELS_MAX, "").max_decimals(0));
            *levels = levels.round();
        }
    })
    .response
    .on_disabled_hover_text("Only in an Effect Volume set to Everywhere");
}

/// An Effect Volume's Dither: a tick box and whether it's on, as Colour levels.
fn dither_value(ui: &mut egui::Ui, value: &mut Option<bool>, everywhere: bool) {
    ui.add_enabled_ui(everywhere, |ui| {
        let mut on = value.is_some();
        if ui.checkbox(&mut on, "").on_hover_text(DITHER_HINT).changed() {
            *value = on.then_some(NosEnvironment::default().dither);
        }
        if let Some(dither) = value {
            ui.checkbox(dither, "4x4 ordered");
        }
    })
    .response
    .on_disabled_hover_text("Only in an Effect Volume set to Everywhere");
}

/// A grid of Level Settings, its names' column `names` wide.
fn world_grid(ui: &mut egui::Ui, name: &str, names: f32, rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(name).num_columns(2).min_col_width(names).spacing([COLUMN_GAP, 5.0]).show(ui, rows);
}

/// What a Sky's Time of day says about itself.
const TIME_OF_DAY_HINT: &str = "Moves the sun and moon and changes the sky, the sun's and ambient light, the fog and \
     the clouds together: 12 is noon, with the light set in Level Settings; the sun is up from 6 to 18, the moon at \
     night. Off: all as set. Lit per vertex, baked surfaces change with the next bake; the sky, fog and moving \
     objects at once. Game code moves it while playing: sky.set_time_of_day.";

/// A Sky's time of day: a tick box, and the hours when it has one.
fn time_of_day(ui: &mut egui::Ui, time: &mut Option<f32>) {
    let mut on = time.is_some();
    if ui.checkbox(&mut on, "").changed() {
        *time = on.then_some(12.0);
    }
    if let Some(hours) = time {
        ui.add(number(ui, hours, 0.05, 0.0..=24.0, " h").max_decimals(2));
    }
}

/// What Wind strength and Wind direction say about themselves.
const WIND_STRENGTH_HINT: &str = "How hard the wind blows: 0 still air, 1 an ordinary wind, 3 a storm. Grass, plants and \
     whatever else sways leans and swings as much more. Game code changes it while playing: sky.set_wind_strength";
const WIND_DIRECTION_HINT: &str = "Where it blows to, in degrees as on a compass in the Top view: 0 is up (-Z), 90 to the \
     right (+X). Game code: sky.set_wind_direction";

/// What Sun shadows says about itself.
const SUN_SHADOWS_HINT: &str = "Things cast shadows in the sun's light: in real time when lit per pixel (how far and \
     how sharp: Project Settings > Rendering > Shadow Quality). Lit per vertex, baked surfaces change with the next \
     bake, moving objects at once. Off, the sun shines through roofs and walls.";

/// What a Directional Light's Mobility says about itself, and while a Sky's time
/// of day moves it.
const SUN_MOBILITY_HINT: &str = "Lit per pixel. Dynamic: shines in real time. Baked: baked into the lightmaps and light \
     probes by Build > Bake Lighting; then nothing of it is worked out while playing (what moves takes its light from \
     the probes and casts no shadow in it) and game code can't change or turn it. Both: baked onto what stays, in real \
     time on what moves, with its shiny spots. Lit per vertex it's baked into static objects whatever this says";
const SUN_MOBILITY_TIMED_HINT: &str = "The Sky's Time of day moves it, so it's lit as Dynamic, whatever this says";

/// What Sun fog glow says about itself.
const SUN_FOG_GLOW_HINT: &str = "How much the sun's or moon's light shows in volumetric fog, when lit per pixel: 1 as \
     bright as it is, 0 not at all, more for stronger shafts through a window without lighting the level more";

/// What Gravity, Kill height and Time scale say about themselves.
const GRAVITY_HINT: &str = "How strong gravity is in this level, in metres per second each second along the up axis: \
     below 0 falls down, -9.81 as on Earth, -1.62 on the Moon. Not ticked: Earth's. Physics objects fall with it times \
     their own Gravity, characters times their gravity scale, and jump higher where it's weaker. Game code changes it \
     while playing: world.set_gravity";
const KILL_HEIGHT_HINT: &str = "Characters and physics objects that fall below this height are out of the level: \
     their class is told (on_fell_out_of_level) and decides what happens, say putting the player back; a class that \
     doesn't say, and an object without one, is removed until play stops. Not ticked: nothing is out of the level.";
const TIME_SCALE_HINT: &str = "How fast the game's time goes while playing: 1 as it is, 0.5 half as fast (slow \
     motion), 2 twice. Physics, characters, animations, particles, timers and on_tick go with it; sounds and the \
     screen's widgets don't. Game code changes it while playing: world.set_time_scale";

/// A row whose value is the level's own when ticked, `instead` as it's ticked;
/// not ticked, what's used then is shown greyed: `instead`, or "None" if
/// `nothing_else` (nothing is used).
#[allow(clippy::too_many_arguments)]
fn own_value_row(ui: &mut egui::Ui, name: &str, hint: &str, value: &mut Option<f32>, instead: f32, nothing_else: bool, speed: f64, range: std::ops::RangeInclusive<f32>, unit: &'static str) {
    let label = ui.label(name);
    number_field::with_name_drag(ui, &label, name, hint, |ui| {
        ui.horizontal(|ui| {
            let mut on = value.is_some();
            if ui.checkbox(&mut on, "").on_hover_text(hint).changed() {
                *value = on.then_some(instead);
            }
            match value {
                Some(own) => ui.add(number(ui, own, speed, range, unit)),
                None if nothing_else => ui.add_enabled(false, egui::Label::new("None")),
                None => ui.add_enabled(false, number(ui, &mut instead.clone(), speed, range, unit)),
            };
        });
    });
    ui.end_row();
}

/// What Level Settings > Game's rows say about themselves.
const RULES_CLASS_HINT: &str = "The class that holds this level's rules: made on an object of its own as play starts, \
     there until play stops (game code finds it with world.game_rules). Not ticked: the project's (Project Settings > \
     Levels).";
const PLAYER_CLASS_HINT: &str = "The class of the level's Player when it has none of its own in Properties (a Player \
     with its own keeps it). Not ticked: the project's (Project Settings > Levels).";
const HUD_CLASS_HINT: &str = "The class that shows what's on the screen over the view: made on an object of its own as \
     play starts, there until play stops (game code finds it with world.hud). Not ticked: the project's (Project \
     Settings > Levels).";

/// The name and tooltip of each row of Level Settings > Game.
pub(crate) fn game_class_row(which: GameClass) -> (&'static str, &'static str) {
    match which {
        GameClass::Rules => ("Rules class", RULES_CLASS_HINT),
        GameClass::Player => ("Player class", PLAYER_CLASS_HINT),
        GameClass::Hud => ("HUD class", HUD_CLASS_HINT),
    }
}

/// A dropdown of the game's classes, None (an empty name) first, one chosen
/// with its radio button. A name there's no class of (renamed, or not built)
/// is shown as it is, in the warning colour.
pub(crate) fn class_list(ui: &mut egui::Ui, id: impl std::hash::Hash, chosen: &mut String, classes: &[String]) {
    let missing = !chosen.is_empty() && !classes.contains(chosen);
    let shown = match chosen.as_str() {
        "" => egui::RichText::new("None"),
        name if missing => egui::RichText::new(name).color(theme::WARNING),
        name => egui::RichText::new(name),
    };
    let list = egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
        for name in std::iter::once("").chain(classes.iter().map(String::as_str)) {
            let label = if name.is_empty() { "None" } else { name };
            if ui.radio(chosen == name, label).clicked() {
                *chosen = name.to_owned();
            }
        }
    });
    if missing {
        list.response.on_hover_text("There's no class of this name: was it renamed, or not built?");
    }
}

/// What Level Settings > Game chooses from: the project's classes, and
/// whether the game is playing (they're chosen as play starts).
pub(crate) struct GameChoices<'a> {
    project: &'a ProjectSettings,
    classes: &'a [String],
    playing: bool,
}

/// Level Settings' Game section: the classes the level's game runs with, each
/// the level's own when ticked, else the project's shown greyed.
fn game_classes_section(ui: &mut egui::Ui, game: &mut GameClasses, choices: &GameChoices, names: f32) {
    theme::section(ui, "Game", |ui| {
        ui.add_enabled_ui(!choices.playing, |ui| {
            world_grid(ui, "game classes", names, |ui| {
                for which in GameClass::ALL {
                    let (name, hint) = game_class_row(which);
                    let project = choices.project.levels.default_class(which);
                    ui.label(name).on_hover_text(hint);
                    ui.horizontal(|ui| {
                        let own = game.own_mut(which);
                        let mut on = own.is_some();
                        if ui.checkbox(&mut on, "").on_hover_text(hint).changed() {
                            *own = on.then(|| project.to_owned());
                        }
                        match own {
                            Some(class) => class_list(ui, ("level game class", name), class, choices.classes),
                            None => {
                                let shown = if project.is_empty() { "None" } else { project };
                                ui.add_enabled(false, egui::Label::new(shown)).on_disabled_hover_text(hint);
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        });
        ui.small("Chosen when Play starts.");
    });
}

/// Level Settings' World section: the level's rules for everything in it.
fn world_rules_section(ui: &mut egui::Ui, rules: &mut WorldRules, names: f32) {
    theme::section(ui, "World", |ui| {
        world_grid(ui, "world rules", names, |ui| {
            own_value_row(ui, "Gravity", GRAVITY_HINT, &mut rules.gravity, STANDARD_GRAVITY, false, 0.05, -100.0..=100.0, " m/s²");
            own_value_row(ui, "Kill height", KILL_HEIGHT_HINT, &mut rules.kill_height, -50.0, true, 0.1, -10_000.0..=10_000.0, " m");
            let label = ui.label("Time scale");
            number_field::with_name_drag(ui, &label, "Time scale", TIME_SCALE_HINT, |ui| {
                ui.add(number(ui, &mut rules.time_scale, 0.01, LEAST_TIME_SCALE..=MOST_TIME_SCALE, "").max_decimals(4));
            });
            ui.end_row();
        });
    });
}

/// Level Settings' rows in sections, as Properties'; `choices` has the project's
/// settings (its Lighting Method, which the level's follows unless it has its
/// own, and its default classes) and the game's classes. The sun, the light from
/// all around and the fog are objects of the level, its picture Effect Volumes,
/// as in Unreal 5.
fn world_settings(ui: &mut egui::Ui, env: &mut NosEnvironment, rules: &mut WorldRules, game: &mut GameClasses, choices: &GameChoices) {
    let project = choices.project.rendering.lighting_method;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let widest = WORLD_ROWS.iter().map(|row| ui.painter().layout_no_wrap((*row).to_owned(), font.clone(), theme::TEXT).size().x);
    let names = widest.fold(NAME_COLUMN, f32::max);
    game_classes_section(ui, game, choices, names);
    world_rules_section(ui, rules, names);
    theme::section(ui, "Light", |ui| {
        world_grid(ui, "world light", names, |ui| {
            let hint = format!("{LIGHTING_METHOD_HINT} Project Setting follows Project Settings > Rendering.");
            ui.label("Lighting method").on_hover_text(hint);
            lighting_method_list(ui, "level lighting method", &mut env.lighting_method, Some(project));
            ui.end_row();
        });
        ui.small("The sun, the light from all around and the fog are objects in the level: Create > Lights > Directional Light and Ambient Light, Create > Sky and weather > Height Fog.");
        ui.small("The picture (colour levels, dither, exposure, bloom, volumetric fog) is in Effect Volumes: Create > Effects > Effect Volume, set to Everywhere for the whole level.");
    });
    theme::section(ui, "Wind", |ui| {
        world_grid(ui, "world wind", names, |ui| {
            for (name, hint, value, speed, range, unit) in [
                ("Wind strength", WIND_STRENGTH_HINT, &mut env.wind.strength, 0.02, 0.0..=MOST_WIND, ""),
                ("Wind direction", WIND_DIRECTION_HINT, &mut env.wind.direction, 1.0, -360.0..=360.0, "°"),
            ] {
                let label = ui.label(name);
                number_field::with_name_drag(ui, &label, name, hint, |ui| {
                    ui.add(number(ui, value, speed, range, unit));
                });
                ui.end_row();
            }
        });
        ui.small("Moves what's set to sway: Properties > Wind. Show > Wind in the viewport holds it still.");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::render::picture::PictureSettings;

    /// Each kind of asset a class's field names is chosen from its own files: a Level
    /// field from the levels (it was offered the sounds).
    #[test]
    fn a_class_field_chooses_from_files_of_its_own_kind() {
        let one = |name: &str| vec![name.to_owned()];
        let files = Files {
            sounds: one("sound"),
            textures: one("texture"),
            videos: one("video"),
            models: one("model"),
            shaders: one("shader"),
            prefabs: one("prefab"),
            states: one("states"),
            sequences: one("sequence"),
            materials: one("material"),
            levels: one("level"),
            particle_systems: one("particle system"),
            data_tables: one("data table"),
            curves: one("curve"),
            ..default()
        };
        let mut offered: Vec<&str> = AssetKind::ALL.iter().filter_map(|&kind| content_kind_of(kind)).map(|kind| files.of_kind(kind)[0].as_str()).collect();
        offered.sort_unstable();
        assert_eq!(offered, ["curve", "data table", "level", "material", "model", "particle system", "prefab", "sequence", "shader", "states", "texture", "video"]);
        assert_eq!(content_kind_of(AssetKind::Sound), None, "a sound has a picker of its own");
    }

    #[test]
    fn vector_boxes_give_way_in_a_narrow_panel() {
        // Room for three full boxes and the reset arrow: full width.
        assert_eq!(axis_box_width(400.0, 3), AXIS_BOX_WIDTH);
        // Less: they share what's left, but never get smaller than the least.
        let narrow = axis_box_width(210.0, 3);
        assert!(narrow < AXIS_BOX_WIDTH && narrow > AXIS_BOX_LEAST, "{narrow}");
        assert_eq!(axis_box_width(100.0, 3), AXIS_BOX_LEAST);
        // Two boxes (Tiling) line up with three (Location); four get smaller.
        assert_eq!(axis_box_width(210.0, 2), narrow);
        assert!(axis_box_width(210.0, 4) < narrow);

        // Drawn in a 250 px panel: the boxes end before the reset arrow's room.
        let ctx = egui::Context::default();
        let mut v = [0.45, 0.0, 1.6];
        let mut right = 0.0;
        for _ in 0..2 {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(250.0, 100.0));
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    right = ui.horizontal(|ui| xyz(ui, &mut v, 0.1, -10.0..=10.0, " m")).response.rect.right();
                });
            });
        }
        assert!(right <= 250.0 - RESET_ROOM + 0.5, "drawn out to {right}");
    }

    fn lamp(name: &str, intensity: f32, range: f32) -> LevelObjectData {
        let (color, mode) = ([1.0; 3], LightMobility::Baked);
        let kind = ObjectKind::PointLight { color, intensity, range, mode, length: 0.0, shadows: true, fog_glow: 1.0, fades_evenly: false, fade_curve: nos_engine::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: nos_engine::render::SHADOW_OFFSET, shadow_offset_on_slopes: nos_engine::render::SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: nos_engine::render::WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
        LevelObjectData::new(name, Transform::from_xyz(1.0, 0.0, 0.0), kind)
    }

    fn cube() -> LevelObjectData {
        let shape = Shape::Cuboid { size: [1.0; 3] };
        let (color, texture) = ([1.0; 4], None);
        let kind = ObjectKind::Primitive { shape, color, texture, vertex_color_is_lighting: true, glow: false, glow_brightness: 1.0 };
        LevelObjectData::new("Cube", Transform::from_xyz(5.0, 1.0, 0.0), kind)
    }

    #[test]
    fn a_skys_time_of_day_goes_over_to_other_skies() {
        let sky = |sky| LevelObjectData::new("Sky", Transform::IDENTITY, ObjectKind::Sky(sky));
        let before = sky(Sky::day());
        let evening = sky(Sky { time: Some(18.5), ..Sky::day() });
        let mut other = sky(Sky::dusk());
        copy_changes_to(&mut other, &before, &evening, false);
        assert_eq!(other, sky(Sky { time: Some(18.5), ..Sky::dusk() }), "only the time");
        copy_changes_to(&mut other, &evening, &before, false);
        assert_eq!(other, sky(Sky::dusk()), "and off again");
    }

    /// A click on 2 puts a light or an object in that Light group too; the same on
    /// the others selected, whichever kind of light they are.
    #[test]
    fn light_groups_are_switched_one_by_one_on_lights_and_objects() {
        use std::cell::RefCell;
        let of_light = |light: &LevelObjectData| match &light.kind {
            ObjectKind::PointLight { groups, .. } | ObjectKind::SpotLight { groups, .. } => *groups,
            _ => unreachable!(),
        };
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        for (before, section) in [(lamp("Lamp", 1.0, 5.0), "Point / tube light"), (cube(), "Rendering")] {
            let object = RefCell::new(before.clone());
            let draw = |panel: &mut Panel, _: &mut Commands| {
                panel.light(&mut object.borrow_mut());
                if has_surface(&before.kind) {
                    panel.rendering(&mut object.borrow_mut());
                }
            };
            let groups = || if has_surface(&before.kind) { object.borrow().light_groups } else { of_light(&object.borrow()) };
            let click = |group: &str| {
                panel_frame_input(&ctx, "", default(), &default(), draw);
                let texts = panel_frame_input(&ctx, "", default(), &default(), draw).2;
                let row = texts.iter().find(|(text, _)| text == "Light groups").unwrap().1.center().y;
                let at = texts.iter().find(|(text, at)| text.trim() == group && (at.center().y - row).abs() < 8.0).unwrap().1.center();
                click_in_panel(&ctx, &default(), "", at, draw);
            };
            assert_eq!(groups(), LightGroups::default());
            click("2");
            assert_eq!(groups(), LightGroups::new(true, true, false), "{section}");
            click("1");
            assert_eq!(groups(), LightGroups::new(false, true, false), "{section}");
            let after = object.borrow().clone();
            property_menu::open_menu_of(&ctx, "Light groups");
            panel_frame_input(&ctx, "", default(), &default(), draw);
            property_menu::choose_in_open_menu(&ctx, property_menu::Action::Reset);
            panel_frame_input(&ctx, "", default(), &default(), draw);
            assert_eq!(*object.borrow(), before, "{section}: reset");
            on_section(&ctx, section, property_menu::Action::PasteAll, "Light groups=[2]", draw);
            assert_eq!(*object.borrow(), after, "{section}: pasted");

            let mut same = LevelObjectData { name: "Another".into(), ..before.clone() };
            copy_changes_to(&mut same, &before, &after, false);
            assert_eq!(same, LevelObjectData { name: "Another".into(), ..after.clone() });
        }
        // From a point light to a spot light.
        let set = |mut light: LevelObjectData| {
            if let ObjectKind::PointLight { groups, .. } = &mut light.kind {
                *groups = LightGroups::new(false, false, true);
            }
            light
        };
        let point = lamp("Lamp", 1.0, 5.0);
        let spot = ron::from_str("SpotLight(color: (1.0, 1.0, 1.0), intensity: 2.0, range: 5.0, angle: 30.0, mode: Dynamic)").unwrap();
        let mut spot = LevelObjectData::new("Spot", Transform::IDENTITY, spot);
        copy_changes_to(&mut spot, &point, &set(point.clone()), false);
        assert_eq!(of_light(&spot), LightGroups::new(false, false, true));
    }

    #[test]
    fn blocks_light_goes_over_as_on_or_off_kept_only_where_not_the_kinds_own() {
        let before = cube();
        let off = LevelObjectData { casts_shadow: Some(false), ..cube() };
        let mut player = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player);
        let mut other = cube();
        copy_changes_to(&mut player, &before, &off, false);
        copy_changes_to(&mut other, &before, &off, false);
        assert_eq!(player.casts_shadow, None, "off is the Player's own");
        assert_eq!(other.casts_shadow, Some(false));
        // Switched on again: the cube back to its kind's, the Player set on.
        copy_changes_to(&mut player, &off, &before, false);
        copy_changes_to(&mut other, &off, &before, false);
        assert_eq!((player.casts_shadow, other.casts_shadow), (Some(true), None));
        // Something else edited: left as it is.
        let moved = LevelObjectData { transform: (&Transform::from_xyz(1.0, 2.0, 3.0)).into(), ..before.clone() };
        copy_changes_to(&mut player, &before, &moved, false);
        assert_eq!(player.casts_shadow, Some(true));
    }

    #[test]
    fn others_only_take_over_what_was_edited_of_their_volume() {
        let zone = |x: f32| cube().with_volume(CollisionVolume::cuboid(Vec3::new(x, 1.0, 2.0)).at(Vec3::new(x, 0.0, 0.0)));
        let before = zone(1.0);
        let mut after = before.clone();
        let volume = after.volume.as_mut().unwrap();
        (volume.filter, volume.only_tag) = ("Overlap Characters".into(), "Player".into());
        let mut other = zone(3.0);
        copy_changes_to(&mut other, &before, &after, false);
        let edited = other.volume.clone().unwrap();
        assert_eq!((edited.shape, edited.offset), (VolumeShape::Box { half_size: [3.0, 1.0, 2.0] }, [3.0, 0.0, 0.0]), "its own size and place");
        assert!(edited.filter == "Overlap Characters" && edited.only_tag == "Player");

        // One axis of the extent: only that axis.
        let mut deeper = before.clone();
        deeper.volume.as_mut().unwrap().shape = VolumeShape::Box { half_size: [1.0, 1.0, 5.0] };
        copy_changes_to(&mut other, &before, &deeper, false);
        assert_eq!(other.volume.as_ref().unwrap().shape, VolumeShape::Box { half_size: [3.0, 1.0, 5.0] });
        // Another kind of shape: the whole shape.
        let mut round = before.clone();
        round.volume.as_mut().unwrap().shape = VolumeShape::Sphere { radius: 2.0 };
        copy_changes_to(&mut other, &before, &round, false);
        assert_eq!(other.volume.as_ref().unwrap().shape, VolumeShape::Sphere { radius: 2.0 });
        // ... but one that has that kind already keeps its own size.
        let mut ball = cube().with_volume(CollisionVolume::sphere(3.0));
        copy_changes_to(&mut ball, &before, &round, false);
        assert_eq!(ball.volume.as_ref().unwrap().shape, VolumeShape::Sphere { radius: 3.0 });

        // A field edited: one without a volume doesn't get one.
        let mut bare = cube();
        copy_changes_to(&mut bare, &before, &after, false);
        copy_changes_to(&mut bare, &before, &deeper, false);
        assert_eq!(bare.volume, None);

        // The main one a Sphere, the other a Box: its radius edited leaves the Box
        // a Box of its own size; the tag still goes over.
        let sphere = cube().with_volume(CollisionVolume::sphere(1.0));
        let mut bigger = sphere.clone();
        let volume = bigger.volume.as_mut().unwrap();
        (volume.shape, volume.only_tag) = (VolumeShape::Sphere { radius: 4.0 }, "Player".into());
        let mut boxed = zone(3.0);
        copy_changes_to(&mut boxed, &sphere, &bigger, false);
        let kept = boxed.volume.unwrap();
        assert_eq!((kept.shape, kept.only_tag.as_str()), (VolumeShape::Box { half_size: [3.0, 1.0, 2.0] }, "Player"));
        let mut capsule = cube().with_volume(CollisionVolume::capsule(0.5, 1.0));
        copy_changes_to(&mut capsule, &sphere, &bigger, false);
        assert_eq!(capsule.volume.unwrap().shape, VolumeShape::Capsule { radius: 0.5, half_height: 1.0 });

        // Added to the main one: to those without one, not over another's own.
        let mut own = zone(3.0);
        let mut none = cube();
        copy_changes_to(&mut own, &cube(), &before, false);
        copy_changes_to(&mut none, &cube(), &before, false);
        assert_eq!((own.volume, none.volume), (zone(3.0).volume, before.volume.clone()));

        // Taken away from the main one: from the others too.
        let mut gone = zone(3.0);
        copy_changes_to(&mut gone, &before, &cube(), false);
        assert_eq!(gone.volume, None);
    }

    #[test]
    fn a_locked_scale_keeps_its_proportions() {
        let locked = |old, new| keep_scale_ratio(old, new).unwrap_or(new);
        // One axis doubled: the others double too.
        assert_eq!(keep_scale_ratio([1.0, 2.0, 0.5], [2.0, 2.0, 0.5]), Some([2.0, 4.0, 1.0]));
        // Halved on Z.
        assert_eq!(keep_scale_ratio([2.0, 4.0, 1.0], [2.0, 4.0, 0.5]), Some([1.0, 2.0, 0.5]));
        // Nothing changed, the reset arrow (all at once), or an axis that was 0: as typed.
        assert_eq!(keep_scale_ratio([1.0, 2.0, 3.0], [1.0, 2.0, 3.0]), None);
        assert_eq!(locked([2.0, 3.0, 4.0], [1.0, 1.0, 1.0]), [1.0, 1.0, 1.0]);
        assert_eq!(locked([0.0, 3.0, 4.0], [2.0, 3.0, 4.0]), [2.0, 3.0, 4.0]);
        // An axis that becomes 0 (a drag landing on 0.00) doesn't squash the others.
        assert_eq!(locked([1.0, 2.0, 3.0], [0.0, 2.0, 3.0]), [0.0, 2.0, 3.0]);
        // Typing "0.5" into X: the boxes commit on Enter while the padlock is on
        // (`update_while_editing(false)`), but even key by key, "0" then "0.5",
        // the others stay.
        let typed = locked(locked([1.0, 2.0, 3.0], [0.0, 2.0, 3.0]), [0.5, 2.0, 3.0]);
        assert_eq!(typed, [0.5, 2.0, 3.0]);
        assert_eq!(locked([1.0, 2.0, 3.0], [0.5, 2.0, 3.0]), [0.5, 1.0, 1.5], "on Enter: in proportion");
        // Negative (mirrored) scales keep their sign.
        assert_eq!(locked([-1.0, 1.0, 1.0], [-3.0, 1.0, 1.0]), [-3.0, 3.0, 3.0]);
    }

    #[test]
    fn a_locked_scale_scales_the_others_selected_by_as_much() {
        let sized = |scale: [f32; 3]| {
            let mut cube = cube();
            cube.transform.scale = scale;
            cube
        };
        let (before, after) = (sized([1.0; 3]), sized([2.0; 3]));
        // The padlock doubled the main one: each other doubles its own scale.
        let mut other = sized([1.0, 2.0, 1.0]);
        copy_changes_to(&mut other, &before, &after, true);
        assert_eq!(other.transform.scale, [2.0, 4.0, 2.0]);
        // An axis of the main one at 0 stays out of it.
        let (flat, wide) = (sized([1.0, 0.0, 1.0]), sized([3.0, 0.0, 3.0]));
        let mut other = sized([1.0, 5.0, 2.0]);
        copy_changes_to(&mut other, &flat, &wide, true);
        assert_eq!(other.transform.scale, [3.0, 5.0, 6.0]);
        // Without the padlock (the reset arrow, one axis typed): the main one's values.
        let mut other = sized([1.0, 2.0, 1.0]);
        copy_changes_to(&mut other, &before, &after, false);
        assert_eq!(other.transform.scale, [2.0; 3]);
    }

    #[test]
    fn mobility_is_static_geometry_and_static_turns_physics_off() {
        let mut crate_ = cube();
        crate_.physics = Some(PhysicsProp::default());
        assert_eq!(mobility_of(&crate_), Mobility::Movable);
        set_mobility(&mut crate_, Mobility::Movable);
        assert!(crate_.physics.is_some(), "Movable keeps physics");
        set_mobility(&mut crate_, Mobility::Static);
        assert_eq!((mobility_of(&crate_), crate_.static_geometry, crate_.physics.clone()), (Mobility::Static, true, None));
        set_mobility(&mut crate_, Mobility::Movable);
        assert!(!crate_.static_geometry);

        // Several selected: Static on the main one wins over the others' physics.
        let (before, mut after) = (cube(), cube());
        set_mobility(&mut after, Mobility::Static);
        let mut other = cube();
        other.physics = Some(PhysicsProp::default());
        copy_changes_to(&mut other, &before, &after, false);
        assert_eq!((other.static_geometry, other.physics), (true, None));
        // Something else edited: the others' physics stays and keeps them Movable.
        let mut other = cube();
        other.physics = Some(PhysicsProp::default());
        let mut tagged = after.clone();
        tagged.tags.push("Door".into());
        copy_changes_to(&mut other, &after, &tagged, false);
        assert!(other.physics.is_some() && !other.static_geometry);
    }

    /// One frame of Details' Transform section for `object`; `clipboard` is
    /// what a paste reads.
    fn transform_frame(ctx: &egui::Context, object: &mut LevelObjectData, clipboard: &str) -> Option<String> {
        transform_frame_with(ctx, object, clipboard, vec![]).0
    }

    /// [`transform_frame`] with input `events`; also gives where each text is.
    fn transform_frame_with(
        ctx: &egui::Context,
        object: &mut LevelObjectData,
        clipboard: &str,
        events: Vec<egui::Event>,
    ) -> (Option<String>, Vec<(String, egui::Pos2)>) {
        let files = Files::default();
        let mut failed = None;
        let input = egui::RawInput { events, ..Default::default() };
        let output = ctx.run(input, |ctx| {
            property_menu::start_frame(ctx, || Some(clipboard.to_owned()));
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut panel = Panel { ui, find: String::new(), files: &files, shown: 0, pass: Pass::Sections };
                panel.transform(object);
            });
            failed = property_menu::end_frame(ctx);
        });
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0)),
                _ => None,
            })
            .collect();
        (failed, texts)
    }

    /// One frame of Details drawn by `draw`; gives what it copied.
    fn panel_frame(ctx: &egui::Context, clipboard: &str, draw: impl Fn(&mut Panel, &mut Commands)) -> Vec<String> {
        panel_frame_with(ctx, clipboard, vec![], draw).0
    }

    /// [`panel_frame`] with these events; also gives the toast it would show and
    /// where each text was drawn.
    fn panel_frame_with(
        ctx: &egui::Context,
        clipboard: &str,
        events: Vec<egui::Event>,
        draw: impl Fn(&mut Panel, &mut Commands),
    ) -> (Vec<String>, Option<String>, Vec<(String, egui::Pos2)>) {
        let input = egui::RawInput { events, ..Default::default() };
        let (copied, failed, texts) = panel_frame_input(ctx, clipboard, input, &Files::default(), draw);
        (copied, failed, texts.into_iter().map(|(text, rect)| (text, rect.center())).collect())
    }

    /// [`panel_frame_with`] with this input and these files; gives where each
    /// text was drawn as its whole rectangle.
    fn panel_frame_input(
        ctx: &egui::Context,
        clipboard: &str,
        input: egui::RawInput,
        files: &Files,
        draw: impl Fn(&mut Panel, &mut Commands),
    ) -> (Vec<String>, Option<String>, Vec<(String, egui::Rect)>) {
        let (world, mut queue) = (World::new(), CommandQueue::default());
        let mut commands = Commands::new(&mut queue, &world);
        let mut failed = None;
        let output = ctx.run(input, |ctx| {
            property_menu::start_frame(ctx, || Some(clipboard.to_owned()));
            egui::CentralPanel::default().show(ctx, |ui| {
                draw(&mut Panel { ui, find: String::new(), files, shown: 0, pass: Pass::Sections }, &mut commands);
            });
            failed = property_menu::end_frame(ctx);
        });
        let copy = |c: &egui::OutputCommand| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        };
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
                _ => None,
            })
            .collect();
        (output.platform_output.commands.iter().filter_map(copy).collect(), failed, texts)
    }

    /// Chooses `action` on the title of `section`, then draws the frame that does it.
    fn on_section(ctx: &egui::Context, section: &str, action: property_menu::Action, clipboard: &str, draw: impl Fn(&mut Panel, &mut Commands)) -> Vec<String> {
        property_menu::open_section_menu_of(ctx, section);
        panel_frame(ctx, "", &draw);
        property_menu::choose_in_open_menu(ctx, action);
        panel_frame(ctx, clipboard, &draw)
    }

    /// Clicks at `at` over three frames of `draw` (moved, pressed, released),
    /// `clipboard` being what a paste reads; gives what was copied and the
    /// toast of what couldn't be pasted, if any.
    fn click_in_panel(ctx: &egui::Context, files: &Files, clipboard: &str, at: egui::Pos2, draw: impl Fn(&mut Panel, &mut Commands)) -> (Vec<String>, Option<String>) {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
        let (mut copied, mut failed) = (Vec::new(), None);
        for events in [vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![]] {
            let (copy, fail, _) = panel_frame_input(ctx, clipboard, egui::RawInput { events, ..default() }, files, &draw);
            copied.extend(copy);
            failed = failed.or(fail);
        }
        (copied, failed)
    }

    /// A class with a few fields, for the search.
    #[derive(Component, Default, serde::Serialize, serde::Deserialize, nos_engine::actor::ClassFields)]
    #[serde(default)]
    struct Zone {
        particle_system: String,
        particle_number_value: f32,
        delay: f32,
    }

    impl nos_engine::actor::Actor for Zone {}

    /// Properties' search finds a class's fields by their names (as shown and as in the
    /// code), only those, without the Class row; the section's own words show them all.
    #[test]
    fn the_search_finds_a_class_field_by_its_name() {
        use nos_engine::actor::{ActorAppExt, ActorData};
        use std::cell::RefCell;
        let mut app = App::new();
        app.add_actor::<Zone>();
        let classes = app.world_mut().remove_resource::<ActorRegistry>().unwrap();
        let object = RefCell::new(LevelObjectData { actor: Some(ActorData::new("Zone")), ..cube() });
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let (world, mut queue, files) = (World::new(), CommandQueue::default(), Files::default());
        let mut texts = |find: &str| {
            let mut commands = Commands::new(&mut queue, &world);
            let mut shown = (Vec::new(), 0);
            for _ in 0..2 {
                let output = ctx.run(default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut panel = Panel { ui, find: find.to_owned(), files: &files, shown: 0, pass: Pass::Sections };
                        panel.class(&mut object.borrow_mut(), Entity::from_raw(1), &classes, &mut commands);
                        shown.1 = panel.shown;
                    });
                });
                let said = output.shapes.iter().filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                });
                shown.0 = said.collect::<Vec<_>>();
            }
            shown
        };
        let (shown, sections) = texts("particle");
        assert_eq!(sections, 1, "found by its fields' names: {shown:?}");
        assert!(shown.iter().any(|t| t == "Particle System") && shown.iter().any(|t| t == "Particle Number Value"), "{shown:?}");
        assert!(!shown.iter().any(|t| t == "Delay" || t == "Class"), "only the fields it finds: {shown:?}");
        let (shown, _) = texts("particle_number");
        assert!(shown.iter().any(|t| t == "Particle Number Value") && !shown.iter().any(|t| t == "Particle System"), "by its name in the code: {shown:?}");
        let (shown, _) = texts("class");
        assert!(["Class", "Particle System", "Delay"].iter().all(|row| shown.iter().any(|t| t == row)), "the section's own word: all its rows: {shown:?}");
        assert_eq!(texts("nothing like it").1, 0);
        assert_eq!(texts("").1, 1);
    }

    /// Properties > Particles: a row for each parameter of the system it plays, its value
    /// here kept only while it differs from the default, the reset arrow taking it back;
    /// another system clears them; none for its own settings.
    #[test]
    fn a_particles_objects_parameters_are_set_and_reset_in_properties() {
        use nos_engine::particles::Particles;
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let file = "Particles/Sparks.particles.ron".to_owned();
        let declared = vec![
            UserParameter { name: "Amount".into(), value: ParameterValue::Number(1.0) },
            UserParameter { name: "Tint".into(), value: ParameterValue::Colour([1.0, 0.5, 0.0, 1.0]) },
        ];
        let mut files = Files { particle_systems: vec![file.clone(), "Other.particles.ron".into()], ..default() };
        files.particle_parameters.insert(file.clone(), declared.clone());
        let particles = Particles { system: Some(file.clone()), ..default() };
        let object = RefCell::new(LevelObjectData::new("Sparks", Transform::IDENTITY, ObjectKind::Particles(particles)));
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.particles(&mut object.borrow_mut(), commands);
        let shown = || panel_frame_input(&ctx, "", default(), &files, draw).2;
        shown();
        let texts: Vec<String> = shown().into_iter().map(|(text, _)| text).collect();
        assert!(["Particle System", "Amount", "Tint"].iter().all(|row| texts.iter().any(|t| t == row)), "{texts:?}");
        assert!(!texts.iter().any(|t| t == "Rate"), "its own settings hidden");
        let values = |object: &RefCell<LevelObjectData>| match &object.borrow().kind {
            ObjectKind::Particles(p) => p.parameter_values.clone(),
            _ => unreachable!(),
        };
        assert!(values(&object).is_empty(), "drawn, nothing set");
        // Pasted onto its row: kept, as it differs; the default again: not kept.
        on_menu(&ctx, &files, ("Amount", false), property_menu::Action::Paste, "Number(2.5)", draw);
        assert_eq!(values(&object), [UserParameter { name: "Amount".into(), value: ParameterValue::Number(2.5) }]);
        on_menu(&ctx, &files, ("Amount", false), property_menu::Action::Paste, "Colour((1.0, 1.0, 1.0, 1.0))", draw);
        assert_eq!(values(&object).len(), 1, "a colour isn't a number's");
        on_menu(&ctx, &files, ("Amount", false), property_menu::Action::Reset, "", draw);
        assert!(values(&object).is_empty(), "back to its default: not kept");
        on_menu(&ctx, &files, ("Amount", false), property_menu::Action::Paste, "Number(3.0)", draw);
        // Another system: its values cleared.
        if let ObjectKind::Particles(p) = &mut object.borrow_mut().kind {
            p.system = Some("Other.particles.ron".into());
        }
        on_menu(&ctx, &files, ("Particle System", false), property_menu::Action::Paste, &file, draw);
        assert!(values(&object).is_empty());
    }

    /// Properties > Particles, its own settings: Simulate On (Processor), Graphics Card
    /// pasted onto it and kept, a note then saying what's left out there.
    #[test]
    fn a_particles_objects_simulate_on_is_set_in_properties() {
        use nos_engine::particles::{Particles, SimulateOn};
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files::default();
        let object = RefCell::new(LevelObjectData::new("Rain", Transform::IDENTITY, ObjectKind::Particles(Particles::rain())));
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.particles(&mut object.borrow_mut(), commands);
        let shown = || panel_frame_input(&ctx, "", default(), &files, draw).2.into_iter().map(|(text, _)| text).collect::<Vec<_>>();
        shown();
        let texts = shown();
        assert!(texts.iter().any(|t| t == "Simulate On") && texts.iter().any(|t| t == "Processor"), "{texts:?}");
        assert!(!texts.iter().any(|t| t.starts_with("On the graphics card")));
        on_menu(&ctx, &files, ("Simulate On", false), property_menu::Action::Paste, "GraphicsCard", draw);
        let on = match &object.borrow().kind {
            ObjectKind::Particles(p) => p.simulate_on,
            _ => unreachable!(),
        };
        assert_eq!(on, SimulateOn::GraphicsCard);
        let texts = shown();
        assert!(texts.iter().any(|t| t == "Graphics Card"), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("On the graphics card: up to 131072") && t.contains("Collision is left out there")), "{texts:?}");
    }

    /// Properties > Collision: Default and its filter's responses in a line;
    /// Custom with its Kind and a row per kind of object and ray; the events.
    #[test]
    fn the_collision_section_shows_the_filter_and_custom_responses() {
        use nos_engine::collision::{ObjectCollision, STATIC};
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(cube().with_static());
        let collision = |panel: &mut Panel, commands: &mut Commands| panel.collision(&mut object.borrow_mut(), commands);
        let files = Files::default();
        let texts = |ctx: &egui::Context| {
            panel_frame_input(ctx, "", default(), &files, collision);
            panel_frame_input(ctx, "", default(), &files, collision).2.into_iter().map(|(text, _)| text).collect::<Vec<_>>()
        };
        let shown = texts(&ctx);
        for row in ["Collision Filter", "Default", "Responses", "Blocks everything", "Overlap Events", "Hit Events", "Affects Navigation", "Navigation Link"] {
            assert!(shown.iter().any(|t| t == row), "{row} in {shown:?}");
        }
        assert!(!shown.iter().any(|t| t == "Kind"), "only Custom shows its kind");
        object.borrow_mut().collision = ObjectCollision {
            filter: CollisionFilter::CUSTOM.into(),
            custom: Some(CollisionFilter::new("", STATIC).with("Sight", CollisionResponse::Ignore)),
            ..default()
        };
        let shown = texts(&ctx);
        for row in ["Custom", "Kind", "Static", "Character", "Objects", "Rays", "Sight", "Camera", "Ignore", "Overlap", "Block"] {
            assert!(shown.iter().any(|t| t == row), "{row} in {shown:?}");
        }
        assert_eq!(object.borrow().collision.custom.as_ref().unwrap().responses.len(), 1, "drawing changes nothing");
        // Pasted: the filter by name, the events.
        on_section(&ctx, "Collision", property_menu::Action::PasteAll, "Collision Filter=\"No Collision\"\nHit Events=false", collision);
        let pasted = object.borrow().collision.clone();
        assert_eq!((pasted.filter.as_str(), pasted.hit_events), ("No Collision", false));
        assert!(object.borrow().affects_navigation, "on by default");
        on_section(&ctx, "Collision", property_menu::Action::PasteAll, "Affects Navigation=false", collision);
        assert!(!object.borrow().affects_navigation, "a door's, unticked");
        assert!(!object.borrow().navigation_link, "off by default");
        on_section(&ctx, "Collision", property_menu::Action::PasteAll, "Navigation Link=true", collision);
        assert!(object.borrow().navigation_link, "a door's, ticked");
    }

    /// A pawn class, for Properties > Perception.
    #[derive(Component, Default, serde::Deserialize, Serialize, ClassFields)]
    #[require(nos_engine::character::Character)]
    struct Walker;
    impl Actor for Walker {}

    /// Properties > Perception: on objects whose class is a pawn, Sight and Hearing
    /// ticked to show their rows, Dark Distance once it needs light.
    #[test]
    fn the_perception_section_shows_a_pawns_senses() {
        use nos_engine::actor::{HearingSense, SightSense};
        use std::cell::RefCell;
        let mut app = App::new();
        app.add_actor::<Walker>();
        let classes = app.world().resource::<ActorRegistry>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(cube());
        let perception = |panel: &mut Panel, _: &mut Commands| panel.perception(&mut object.borrow_mut(), classes);
        let files = Files::default();
        let texts = |ctx: &egui::Context| {
            panel_frame_input(ctx, "", default(), &files, perception);
            panel_frame_input(ctx, "", default(), &files, perception).2.into_iter().map(|(text, _)| text).collect::<Vec<_>>()
        };
        assert!(texts(&ctx).is_empty(), "not for an object without a pawn's class");
        object.borrow_mut().actor = Some(ActorData::new("Walker"));
        let shown = texts(&ctx);
        for row in ["PERCEPTION", "Sight", "Hearing"] {
            assert!(shown.iter().any(|t| t == row), "{row} in {shown:?}");
        }
        assert!(!shown.iter().any(|t| t == "Sight Distance" || t == "Hearing Range"), "senses off: {shown:?}");
        on_section(&ctx, "Perception", property_menu::Action::PasteAll, "Sight=true\nHearing=true", perception);
        assert_eq!(object.borrow().perception.sight, Some(SightSense::default()));
        assert_eq!(object.borrow().perception.hearing, Some(HearingSense::default()));
        let shown = texts(&ctx);
        for row in ["Sight Distance", "Loses Sight At", "View Angle", "Needs Line Of Sight", "Needs Light", "Hearing Range", "Hears Through Walls", "Remembers For"] {
            assert!(shown.iter().any(|t| t == row), "{row} in {shown:?}");
        }
        assert!(!shown.iter().any(|t| t == "Dark Distance"), "only once it needs light");
        on_section(&ctx, "Perception", property_menu::Action::PasteAll, "Needs Light=0.4\nView Angle=45.0", perception);
        let sight = object.borrow().perception.sight.unwrap();
        assert_eq!((sight.needs_light, sight.angle), (0.4, 45.0));
        assert!(texts(&ctx).iter().any(|t| t == "Dark Distance"));
        // Unticked: gone from the object, and so from its level file.
        on_section(&ctx, "Perception", property_menu::Action::PasteAll, "Sight=false\nHearing=false", perception);
        assert!(object.borrow().perception.is_none());
        object.borrow_mut().actor = None;
        assert!(texts(&ctx).is_empty());
    }

    #[test]
    fn a_filters_responses_are_said_in_a_line() {
        let project = ProjectCollision::default();
        let line = |name: &str| responses_in_words(&project.filter(name).unwrap(), &project);
        assert_eq!(line("Solid"), "Blocks everything");
        assert_eq!(line("No Collision"), "Ignores everything");
        assert_eq!(line("Overlap Characters"), "Ignores everything but Character (Overlap)");
        assert_eq!(line("Overlap All Movable"), "Overlaps everything but Sight, Camera (Ignore)");
        let bars = CollisionFilter::new("", "Static").with("Sight", CollisionResponse::Ignore).with("Camera", CollisionResponse::Overlap);
        assert_eq!(responses_in_words(&bars, &project), "Blocks everything but Sight (Ignore), Camera (Overlap)");
    }

    #[test]
    fn an_asset_pickers_copy_and_paste_are_its_rows() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { textures: vec!["Textures/wood.png".into(), "Textures/sky.png".into()], ..default() };
        let mut crate_ = cube();
        if let ObjectKind::Primitive { texture, .. } = &mut crate_.kind {
            *texture = Some("Textures/wood.png".into());
        }
        let object = RefCell::new(crate_);
        let material = |panel: &mut Panel, commands: &mut Commands| panel.material(&mut object.borrow_mut(), commands);
        let texture = |object: &LevelObjectData| match &object.kind {
            ObjectKind::Primitive { texture, .. } => texture.clone(),
            _ => None,
        };
        let open = |clipboard: &str| {
            crate::asset_picker::open_picker_of(&ctx, "texture");
            panel_frame_input(&ctx, clipboard, default(), &files, material);
            panel_frame_input(&ctx, clipboard, default(), &files, material).2
        };
        let find = |texts: &[(String, egui::Rect)], text: &str| {
            texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).1.center()
        };
        // Copy in its dropdown copies the row's value, as the row's right-click menu.
        let texts = open("");
        let (copied, _) = click_in_panel(&ctx, &files, "", find(&texts, "Copy"), material);
        assert_eq!(copied, ["Some(\"Textures/wood.png\")"]);
        // Paste takes a path from the clipboard, as the row's Paste.
        let texts = open("");
        click_in_panel(&ctx, &files, "Textures/sky.png", find(&texts, "Paste"), material);
        assert_eq!(texture(&object.borrow()).as_deref(), Some("Textures/sky.png"));
    }

    #[test]
    fn a_model_takes_only_a_model_and_has_no_clear() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { models: vec!["Meshes/sofa.glb".into(), "Meshes/chair.glb".into()], ..default() };
        let kind = |path: &str| ObjectKind::Model { path: path.into(), animated: false, autoplay: None };
        let object = RefCell::new(LevelObjectData::new("Sofa", Transform::default(), kind("Meshes/sofa.glb")));
        let model = |panel: &mut Panel, commands: &mut Commands| panel.model(&mut object.borrow_mut(), commands);
        let open = || {
            crate::asset_picker::open_picker_of(&ctx, "model");
            panel_frame_input(&ctx, "", default(), &files, model);
            panel_frame_input(&ctx, "", default(), &files, model).2
        };
        let find = |texts: &[(String, egui::Rect)], text: &str| {
            texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).1.center()
        };
        // A texture isn't a model: the usual toast, nothing changes.
        let texts = open();
        let (_, failed) = click_in_panel(&ctx, &files, "Textures/wood.png", find(&texts, "Paste"), model);
        assert_eq!(failed.as_deref(), Some("Can't paste \"Textures/wood.png\" into Model"));
        assert_eq!(object.borrow().kind, kind("Meshes/sofa.glb"));
        // Nor nothing: a model always has a file.
        let texts = open();
        let (_, failed) = click_in_panel(&ctx, &files, "None", find(&texts, "Paste"), model);
        assert!(failed.is_some());
        assert_eq!(object.borrow().kind, kind("Meshes/sofa.glb"));
        // Clear is greyed out.
        let texts = open();
        click_in_panel(&ctx, &files, "", find(&texts, "Clear"), model);
        assert_eq!(object.borrow().kind, kind("Meshes/sofa.glb"));
        // Another model is taken.
        let texts = open();
        let (_, failed) = click_in_panel(&ctx, &files, "Meshes/chair.glb", find(&texts, "Paste"), model);
        assert_eq!(failed, None);
        assert_eq!(object.borrow().kind, kind("Meshes/chair.glb"));
    }

    /// Make a Material from This for each slot showing its own: a shape's one, a model's by
    /// the name of its material from Blender (those showing a file have none).
    #[test]
    fn each_slot_showing_its_own_can_be_made_a_material() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files::default();
        let kind = ObjectKind::Model { path: "Meshes/shelf.glb".into(), animated: false, autoplay: None };
        let object = RefCell::new(LevelObjectData::new("Shelf", Transform::default(), kind));
        let own = [("Wood".to_owned(), MaterialAsset::default()), ("Glass".to_owned(), MaterialAsset::default())];
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.material_slots(&mut object.borrow_mut(), &own, commands);
        let buttons = || {
            panel_frame_input(&ctx, "", default(), &files, draw);
            let texts = panel_frame_input(&ctx, "", default(), &files, draw).2;
            texts.into_iter().filter(|(text, _)| text.contains("Make a Material")).map(|(text, _)| text).collect::<Vec<_>>()
        };
        let made = |slot: &str| format!("{}  Make a Material from {slot}", icons::SPARKLE);
        assert_eq!(buttons(), [made("Wood"), made("Glass")]);
        object.borrow_mut().materials.insert("Wood".into(), "Materials/Oak.material.ron".into());
        assert_eq!(buttons(), [made("Glass")], "one showing a file has none");
        let one = [own[1].clone()];
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.material_slots(&mut object.borrow_mut(), &one, commands);
        object.borrow_mut().materials.clear();
        panel_frame_input(&ctx, "", default(), &files, draw);
        let texts = panel_frame_input(&ctx, "", default(), &files, draw).2;
        assert!(texts.iter().any(|(text, _)| *text == made("This")), "one slot: this");
    }

    /// Chooses `action` in the right-click menu of the row (or the section,
    /// `section`) called `name` with these files, then draws the frame that does
    /// it; gives what was copied and the "Can't paste" toast, if any.
    fn on_menu(
        ctx: &egui::Context,
        files: &Files,
        (name, section): (&str, bool),
        action: property_menu::Action,
        clipboard: &str,
        draw: impl Fn(&mut Panel, &mut Commands),
    ) -> (Vec<String>, Option<String>) {
        if section {
            property_menu::open_section_menu_of(ctx, name);
        } else {
            property_menu::open_menu_of(ctx, name);
        }
        panel_frame_input(ctx, "", default(), files, &draw);
        property_menu::choose_in_open_menu(ctx, action);
        let (copied, failed, _) = panel_frame_input(ctx, clipboard, default(), files, &draw);
        (copied, failed)
    }

    #[test]
    fn sound_rows_paste_into_each_other() {
        use property_menu::Action::{Copy, CopyAll, Paste, PasteAll};
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { sounds: vec!["Sounds/a.ogg".into(), "Sounds/b.ogg".into()], ..default() };
        let mut barrel = cube();
        barrel.physics = Some(PhysicsProp { hit_sound: "Sounds/a.ogg".into(), ..default() });
        let object = RefCell::new(barrel);
        let physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut object.borrow_mut(), commands);
        // A sound row copied ("Sounds/a.ogg", quoted) and pasted into another.
        let (copied, _) = on_menu(&ctx, &files, ("Hit sound", false), Copy, "", physics);
        assert_eq!(copied, ["\"Sounds/a.ogg\""]);
        let (_, failed) = on_menu(&ctx, &files, ("Footsteps", false), Paste, &copied[0], physics);
        assert_eq!((failed, object.borrow().footsteps.as_str()), (None, "Sounds/a.ogg"));
        // A sound row of none ("") clears one.
        let (_, failed) = on_menu(&ctx, &files, ("Hit sound", false), Paste, "\"\"", physics);
        assert_eq!((failed, object.borrow().physics.as_ref().unwrap().hit_sound.as_str()), (None, ""));
        // Copy All of a section with no footsteps, pasted into one with some.
        let source = RefCell::new(cube());
        let source_physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut source.borrow_mut(), commands);
        let (copied, _) = on_menu(&ctx, &files, ("Physics", true), CopyAll, "", source_physics);
        assert!(copied[0].contains("Footsteps=\"\""), "{copied:?}");
        object.borrow_mut().footsteps = "Sounds/b.ogg".into();
        let (_, failed) = on_menu(&ctx, &files, ("Physics", true), PasteAll, &copied[0], physics);
        assert_eq!(failed, None);
        assert_eq!(object.borrow().footsteps, "");
        assert!(object.borrow().physics.is_none(), "Simulate physics=false");
        // A sound that isn't in assets/ is refused.
        let (_, failed) = on_menu(&ctx, &files, ("Footsteps", false), Paste, "\"Sounds/gone.ogg\"", physics);
        assert!(failed.is_some());
        assert_eq!(object.borrow().footsteps, "");
    }

    #[test]
    fn a_pasted_asset_is_stored_as_its_row_keeps_it() {
        use property_menu::Action::Paste;
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { textures: vec!["Textures/wood.png".into()], sounds: vec!["Sounds/a.ogg".into()], ..default() };
        let mut barrel = cube();
        barrel.physics = Some(PhysicsProp::default());
        let object = RefCell::new(barrel);
        let material = |panel: &mut Panel, commands: &mut Commands| panel.material(&mut object.borrow_mut(), commands);
        let physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut object.borrow_mut(), commands);
        // A sound row's quoted path, typed or copied, into a texture row: the
        // path, not the quotes.
        let (_, failed) = on_menu(&ctx, &files, ("Texture", false), Paste, "\"Textures/wood.png\"", material);
        assert_eq!(failed, None);
        let texture = match &object.borrow().kind {
            ObjectKind::Primitive { texture, .. } => texture.clone(),
            _ => None,
        };
        assert_eq!(texture.as_deref(), Some("Textures/wood.png"));
        // A texture row's `Some("…")` into a sound row: the path, not that text.
        let (_, failed) = on_menu(&ctx, &files, ("Hit sound", false), Paste, "Some(\"Sounds/a.ogg\")", physics);
        assert_eq!(failed, None);
        assert_eq!(object.borrow().physics.as_ref().unwrap().hit_sound, "Sounds/a.ogg");
        // `None` into a sound row clears it, as "".
        let (_, failed) = on_menu(&ctx, &files, ("Hit sound", false), Paste, "None", physics);
        assert_eq!(failed, None);
        assert_eq!(object.borrow().physics.as_ref().unwrap().hit_sound, "");
    }

    fn tv(camera: Option<&str>) -> LevelObjectData {
        let kind = ObjectKind::Tv { video: None, camera: camera.map(str::to_owned) };
        LevelObjectData::new("CCTV Monitor", Transform::default(), kind)
    }

    fn storage_camera() -> Candidate {
        Candidate { entity: Entity::from_raw(7), name: "Storage Camera".into(), icon: icons::VIDEO_CAMERA, colour: theme::TEXT, kind: String::new() }
    }

    #[test]
    fn a_tvs_camera_takes_only_a_camera_of_the_level() {
        use property_menu::Action::{Copy, Paste};
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { cameras: vec![storage_camera()], ..default() };
        let monitor = RefCell::new(tv(None));
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.tv(&mut monitor.borrow_mut(), commands);
        let camera = || match &monitor.borrow().kind {
            ObjectKind::Tv { camera, .. } => camera.clone(),
            _ => None,
        };
        // A camera's name, as typed or as a row copies it.
        let (_, failed) = on_menu(&ctx, &files, ("Camera", false), Paste, "Storage Camera", draw);
        assert_eq!((failed, camera().as_deref()), (None, Some("Storage Camera")));
        let (copied, _) = on_menu(&ctx, &files, ("Camera", false), Copy, "", draw);
        assert_eq!(copied, ["Some(\"Storage Camera\")"]);
        // Not an object of the level that's a camera: refused, nothing changes.
        let (_, failed) = on_menu(&ctx, &files, ("Camera", false), Paste, "\"Sofa\"", draw);
        assert!(failed.is_some());
        assert_eq!(camera().as_deref(), Some("Storage Camera"));
        // None clears it.
        let (_, failed) = on_menu(&ctx, &files, ("Camera", false), Paste, "None", draw);
        assert_eq!((failed, camera()), (None, None));
    }

    #[test]
    fn what_the_eyedropper_picked_is_the_tvs_camera() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let monitor = Entity::from_raw(1);
        let scene = PickerScene { editing: Some(monitor), picked: Some(("tv_camera".into(), storage_camera().entity)), ..default() };
        let files = Files { cameras: vec![storage_camera()], scene, ..default() };
        let object = std::cell::RefCell::new(tv(None));
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.tv(&mut object.borrow_mut(), commands);
        panel_frame_input(&ctx, "", default(), &files, draw);
        assert!(matches!(&object.borrow().kind, ObjectKind::Tv { camera: Some(c), .. } if c == "Storage Camera"));
    }

    #[test]
    fn details_hands_the_eyedroppers_pick_to_its_picker_and_ends_it() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let world = app.world_mut();
        let storage = LevelObjectData::new("Storage Camera", Transform::default(), ObjectKind::Camera(SecurityCamera::default()));
        let camera = spawn_object(world, &storage);
        let monitor = spawn_object(world, &tv(None));
        let mut state = world.resource_mut::<EditorState>();
        state.selected.set([monitor]);
        state.object_pick = Some(crate::object_picker::ObjectPick {
            picker: "tv_camera".into(),
            owner: Some(monitor),
            choices: vec![camera],
            picked: Some(camera),
            ..default()
        });
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let _ = ctx.run(default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| details_tab(ui, world));
        });
        assert!(world.resource::<EditorState>().object_pick.is_none(), "ended");
        let kind = &world.get::<LevelObject>(monitor).unwrap().0;
        assert!(matches!(kind, ObjectKind::Tv { camera: Some(c), .. } if c == "Storage Camera"), "{kind:?}");
    }

    #[test]
    fn a_colour_picked_shows_on_every_selected_light_and_cancel_puts_back_each_ones_own() {
        use colour_picker::{Owner, Restore};
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let world = app.world_mut();
        let lamp = |name: &str, color| {
            let kind = ObjectKind::PointLight { color, intensity: 1.5, range: 6.0, mode: LightMobility::Dynamic, length: 0.0, shadows: true, fog_glow: 1.0, fades_evenly: false, fade_curve: nos_engine::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: nos_engine::render::SHADOW_OFFSET, shadow_offset_on_slopes: nos_engine::render::SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: nos_engine::render::WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
            LevelObjectData::new(name, Transform::default(), kind)
        };
        let red = spawn_object(world, &lamp("Red", [1.0, 0.0, 0.0]));
        let blue = spawn_object(world, &lamp("Blue", [0.0, 0.0, 1.0]));
        world.resource_mut::<EditorState>().selected.set([blue, red]);
        let main = world.resource::<EditorState>().selected.main().unwrap();
        let colour = |world: &World, e: Entity| match object_data(world.entity(e)).unwrap().kind {
            ObjectKind::PointLight { color, .. } => color,
            other => panic!("{other:?}"),
        };
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let draw = |world: &mut World| {
            let _ = ctx.run(default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| details_tab(ui, world));
            });
        };

        colour_picker::open_of(&ctx, "light_colour");
        draw(world);
        draw(world);
        let mut pick = colour_picker::current(&ctx).expect("the Light section's Colour opened it");
        assert_eq!(pick.owner, Some(Owner::Object(main)));
        assert!(matches!(&pick.restore, Some(Restore::Objects(o)) if o.len() == 2), "both selected kept");
        pick.set_rgb([0.0, 1.0, 0.0]);
        colour_picker::store(&ctx, Some(pick));
        draw(world);
        assert_eq!((colour(world, red), colour(world, blue)), ([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]), "shown live on both");

        let mut pick = colour_picker::current(&ctx);
        pick.as_mut().unwrap().end = Some(colour_picker::End::Cancel);
        colour_picker::end_if_done(&mut pick, Some(main), [false, false], 0).expect("something to put back").apply(world);
        assert!(pick.is_none());
        assert_eq!((colour(world, red), colour(world, blue)), ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), "each its own again");
    }

    #[test]
    fn tags_reset_in_details_go_from_every_selected_object() {
        use property_menu::Action::Reset;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let world = app.world_mut();
        let tagged = |tags: &[&str]| LevelObjectData { tags: tags.iter().map(|t| t.to_string()).collect(), ..cube() };
        let same = spawn_object(world, &tagged(&["Door", "Old"]));
        let own = spawn_object(world, &tagged(&["Old", "Pickup"]));
        let main = spawn_object(world, &tagged(&["Door", "Old"]));
        world.resource_mut::<EditorState>().selected.set([same, own, main]);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let draw = |world: &mut World| {
            let _ = ctx.run(default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| details_tab(ui, world));
            });
        };
        draw(world);
        property_menu::open_menu_of(&ctx, "Tags");
        draw(world);
        property_menu::choose_in_open_menu(&ctx, Reset);
        draw(world);
        let tags = |world: &World, e: Entity| object_data(world.entity(e)).unwrap().tags;
        assert!(tags(world, main).is_empty() && tags(world, same).is_empty());
        assert_eq!(tags(world, own), ["Pickup"], "its own stays");
    }

    /// A class with arrays (Unreal's `TArray` properties), empty by default.
    #[derive(Component, Default, serde::Deserialize, Serialize, ClassFields)]
    #[serde(default)]
    struct Lists {
        delays: Vec<f32>,
        codes: Vec<i32>,
        names: Vec<String>,
    }
    impl Actor for Lists {}

    #[test]
    fn class_arrays_are_edited_in_details_on_every_selected_object() {
        use property_menu::Action::Reset;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .add_actor::<Lists>();
        let world = app.world_mut();
        let lists = |fields: &[(&str, &str)]| {
            let mut actor = ActorData::new("Lists");
            fields.iter().for_each(|(name, value)| actor.set(name, value).unwrap());
            cube().with_actor(actor)
        };
        let other = spawn_object(world, &lists(&[("codes", "[5]")]));
        let main = spawn_object(world, &lists(&[("names", r#"["Hall"]"#)]));
        world.resource_mut::<EditorState>().selected.set([other, main]);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let draw = |world: &mut World, events: Vec<egui::Event>| {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 1900.0)));
            let input = egui::RawInput { events, screen_rect, ..default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| details_tab(ui, world));
            });
        };
        let click = |world: &mut World, at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
            draw(world, vec![egui::Event::PointerMoved(at), button(true)]);
            draw(world, vec![button(false)]);
            draw(world, vec![]);
        };
        let fields = |world: &World, e: Entity| object_data(world.entity(e)).unwrap().actor.unwrap().fields;
        let seq = |text: &str| ron::from_str::<Value>(text).unwrap();
        draw(world, vec![]);
        draw(world, vec![]);

        // [0]'s dropdown, Duplicate: on both, the other keeping its own codes.
        array_field::open_element_menu_of(&ctx, "class.names", 0);
        // The first frame measures the dropdown.
        draw(world, vec![]);
        draw(world, vec![]);
        let array = array_field::array_id("class.names", egui::Id::new(main));
        let popup = array.with(("element", 0usize)).with("element dropdown");
        let menu = ctx.memory(|m| m.area_rect(popup)).expect("the element's dropdown");
        click(world, egui::pos2(menu.center().x, menu.top() + 6.0 + 24.0 * 2.5));
        assert_eq!(fields(world, main)["names"], seq(r#"["Hall", "Hall"]"#));
        assert_eq!(fields(world, other)["names"], seq(r#"["Hall", "Hall"]"#), "to every selected object");
        assert_eq!(fields(world, other)["codes"], seq("[5]"), "its own other fields stay");
        // Its text boxes as wide as a text field's, not out to the panel's edge,
        // which would push the other fields' reset arrows (third column) off it.
        let text = ctx.read_response(array.with(("element", 1usize)).with("text")).expect("the element's box");
        // (and its margins: 130 typed, 138 drawn, as a class's text field)
        assert!(text.rect.width() < CLASS_TEXT_WIDTH + 10.0, "{}", text.rect.width());

        // + on an empty array of numbers: a 0.0 at the end, saved as a number.
        let add = ctx.read_response(array_field::array_id("class.delays", egui::Id::new(main)).with("add")).unwrap();
        click(world, add.rect.center());
        assert_eq!(fields(world, main)["delays"], Value::Seq(vec![Value::Number(Number::new(0.0))]));
        assert_eq!(fields(world, other)["delays"], fields(world, main)["delays"]);

        // Reset to Default (none): no longer stored, as any field at its default.
        property_menu::open_menu_of(&ctx, "Names");
        draw(world, vec![]);
        property_menu::choose_in_open_menu(&ctx, Reset);
        draw(world, vec![]);
        assert!(!fields(world, main).contains_key("names") && !fields(world, other).contains_key("names"));
    }

    /// A class that says more about its fields (Unreal's `UPROPERTY` meta).
    #[derive(Component, Default, serde::Deserialize, Serialize, ClassFields)]
    #[serde(default)]
    struct Lamp {
        lit: bool,
        range: f32,
        steps: i32,
        hum_sound: String,
        picture: String,
        note: String,
        delays: Vec<f32>,
        level: i32,
        counts: Vec<i32>,
    }
    impl Actor for Lamp {
        fn fields(f: &mut Fields) {
            f.field("lit").tooltip("On as play starts.");
            f.field("range").tooltip("How far it lights.").units(Unit::Metres).clamp_min(0.0).clamp_max(20.0).edit_condition("lit");
            f.field("steps").edit_condition("!lit").edit_condition_hides();
            f.field("hum_sound").asset(AssetKind::Sound);
            f.field("picture").asset(AssetKind::Texture);
            f.field("delays").units(Unit::Seconds).clamp_min(0.0).edit_condition("lit");
            f.field("level").clamp_min(0.5).clamp_max(9.7).display_name("How Loud");
            f.field("counts").clamp_min(0.5).clamp_max(10.0);
        }
    }

    #[test]
    fn limits_that_cant_be_never_panic() {
        // As a class could hand them over before its check: a most below the
        // least, limits that aren't numbers.
        let reversed = FieldInfo { clamp_min: Some(5.0), clamp_max: Some(1.0), ..FieldInfo::NONE };
        let nan = FieldInfo { clamp_min: Some(f64::NAN), clamp_max: Some(f64::NAN), ..FieldInfo::NONE };
        assert_eq!((within_limits(0.0, &reversed), within_limits(9.0, &reversed)), (5.0, 5.0));
        assert_eq!(within_limits(-3.0, &nan), -3.0, "no limits");
        assert_eq!(whole_range(&reversed), 5..=5);
        assert_eq!(whole_range(&nan), i64::MIN..=i64::MAX);
        assert_eq!(whole_within_limits(0, &nan), 0);
    }

    /// The texts of two frames of Details' sections drawn by `draw` (the
    /// first measures its grids), with Show Only Modified Properties on.
    fn only_modified_texts(ctx: &egui::Context, draw: impl Fn(&mut Panel, &mut Commands)) -> Vec<String> {
        let (world, mut queue) = (World::new(), CommandQueue::default());
        let mut commands = Commands::new(&mut queue, &world);
        let files = Files::default();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                property_menu::start_frame(ctx, || None);
                details_view::begin(ctx, &details_view::DetailsViewOptions { only_modified: true, ..default() });
                egui::CentralPanel::default().show(ctx, |ui| {
                    draw(&mut Panel { ui, find: String::new(), files: &files, shown: 0, pass: Pass::Sections }, &mut commands);
                });
                details_view::end(ctx, &mut default());
                property_menu::end_frame(ctx);
            });
            texts = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        texts
    }

    #[test]
    fn show_only_modified_shows_only_what_differs_and_the_titles_over_it() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_actor::<Lamp>();
        let classes = app.world().resource::<ActorRegistry>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut actor = ActorData::new("Lamp");
        actor.set("note", "\"hello\"").unwrap();
        let mut object = lamp("Lamp", 3.0, 6.0).with_actor(actor);
        object.tags = vec!["Light".to_owned()];
        let object = std::cell::RefCell::new(object);
        let draw = |panel: &mut Panel, commands: &mut Commands| {
            let object = &mut *object.borrow_mut();
            panel.transform(object);
            panel.light(object);
            panel.rendering(object);
            panel.tags(object, Entity::PLACEHOLDER);
            panel.class(object, Entity::PLACEHOLDER, classes, commands);
        };
        let texts = only_modified_texts(&ctx, draw);
        let has = |text: &str| texts.iter().any(|t| t == text);
        // Location (1, 0, 0) differs; Rotation and Scale don't.
        assert!(has("TRANSFORM") && has("Location") && !has("Rotation") && !has("Scale"), "{texts:?}");
        // Brightness 3 differs (1.5), Reach 6 m doesn't; Colour white differs.
        assert!(has("Brightness") && !has("Reach") && has("Colour") && !has("Flickers"), "{texts:?}");
        // Nothing of Rendering differs: no title either.
        assert!(!has("RENDERING") && !has("Hidden in game"), "{texts:?}");
        // Arrays and class fields alike.
        assert!(has("Tags") && has("1 item"), "{texts:?}");
        assert!(has("GAME CLASS") && has("Class") && has("Note") && !has("Range") && !has("Hum Sound"), "{texts:?}");
        // Off, all of them again.
        let all = panel_frame_with(&ctx, "", vec![], draw).2;
        let all = panel_frame_with(&ctx, "", vec![], draw).2.into_iter().chain(all).map(|(t, _)| t).collect::<Vec<_>>();
        assert!(["Rotation", "Reach", "RENDERING", "Hidden in game", "Range"].iter().all(|t| all.iter().any(|a| a == t)), "{all:?}");

        // Reset to Default on a shown row: it goes.
        property_menu::open_menu_of(&ctx, "Brightness");
        only_modified_texts(&ctx, draw);
        property_menu::choose_in_open_menu(&ctx, property_menu::Action::Reset);
        let texts = only_modified_texts(&ctx, draw);
        assert!(!texts.iter().any(|t| t == "Brightness"), "{texts:?}");
        assert!(matches!(object.borrow().kind, ObjectKind::PointLight { intensity: 1.5, .. }));
    }

    /// One frame of Details as `details_tab` draws it: the Favorites section,
    /// then the sections `draw` draws; gives each text and where it is.
    fn favourites_frame(
        ctx: &egui::Context,
        options: &mut details_view::DetailsViewOptions,
        events: Vec<egui::Event>,
        draw: &dyn Fn(&mut Panel, &mut Commands),
    ) -> Vec<(String, egui::Rect)> {
        favourites_frame_copied(ctx, options, events, draw).0
    }

    /// [`favourites_frame`], with what the frame copied to the clipboard.
    fn favourites_frame_copied(
        ctx: &egui::Context,
        options: &mut details_view::DetailsViewOptions,
        events: Vec<egui::Event>,
        draw: &dyn Fn(&mut Panel, &mut Commands),
    ) -> (Vec<(String, egui::Rect)>, Vec<String>) {
        let (world, mut queue) = (World::new(), CommandQueue::default());
        let mut commands = Commands::new(&mut queue, &world);
        let files = Files::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 1400.0));
        let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
        let output = ctx.run(input, |ctx| {
            property_menu::start_frame(ctx, || None);
            details_view::begin(ctx, options);
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut all = |panel: &mut Panel| {
                    draw(panel, &mut commands);
                    false
                };
                favourites(ui, "", &files, &mut all);
                all(&mut Panel { ui, find: String::new(), files: &files, shown: 0, pass: Pass::Sections });
            });
            details_view::end(ctx, options);
            property_menu::end_frame(ctx);
        });
        let copied = output
            .platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
                _ => None,
            })
            .collect();
        (texts, copied)
    }

    #[test]
    fn favourites_show_at_the_top_and_in_their_sections_and_are_added_and_removed() {
        use egui::PointerButton::{Primary, Secondary};
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_actor::<Lamp>();
        let classes = app.world().resource::<ActorRegistry>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut actor = ActorData::new("Lamp");
        actor.set("note", "\"hello\"").unwrap();
        let object = std::cell::RefCell::new(lamp("Lamp", 3.0, 6.0).with_actor(actor));
        let draw = |panel: &mut Panel, commands: &mut Commands| {
            let object = &mut *object.borrow_mut();
            panel.transform(object);
            panel.light(object);
            panel.class(object, Entity::PLACEHOLDER, classes, commands);
        };
        // A point light's section.
        const LIGHT: &str = "Point / tube light";
        let mut options = details_view::DetailsViewOptions::default();
        options.favourites.insert(details_view::Favourite::new(LIGHT, "Reach"));
        options.favourites.insert(details_view::Favourite::new(&details_view::class_group("Lamp"), "Note"));
        // Drawn twice (the first measures the grids), then after each click.
        let frames = |options: &mut details_view::DetailsViewOptions, events: Vec<egui::Event>| {
            favourites_frame(&ctx, options, events, &draw);
            favourites_frame(&ctx, options, vec![], &draw)
        };
        let all = |texts: &[(String, egui::Rect)], text: &str| texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect::<Vec<_>>();
        let click = |options: &mut details_view::DetailsViewOptions, pos: egui::Pos2, button| {
            let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
            frames(options, vec![egui::Event::PointerMoved(pos), press(true)]);
            frames(options, vec![press(false)]);
            // What a menu chose is done in the frame after.
            favourites_frame(&ctx, options, vec![], &draw)
        };

        let texts = frames(&mut options, vec![]);
        let (favourites, transform) = (all(&texts, "PINNED"), all(&texts, "TRANSFORM"));
        assert_eq!(favourites.len(), 1, "{texts:?}");
        // At the top, the favourite rows; again in their own sections.
        let reach = all(&texts, "Reach");
        let note = all(&texts, "Note");
        assert_eq!((reach.len(), note.len()), (2, 2), "{texts:?}");
        assert!(favourites[0].top() < reach[0].top() && reach[0].top() < note[0].top() && note[0].top() < transform[0].top());
        assert!(transform[0].top() < reach[1].top());
        // Only those: no other row, nor a section's note, among them.
        assert_eq!(all(&texts, "Brightness").len(), 1);
        assert_eq!(all(&texts, "Class").len(), 1);
        assert_eq!(texts.iter().filter(|(t, _)| t.starts_with("After changing a baked light")).count(), 1);

        // Right-click Brightness in its section: Pin.
        let brightness = all(&texts, "Brightness")[0];
        let menu = click(&mut options, brightness.center(), Secondary);
        let add = all(&menu, "Pin");
        assert_eq!(add.len(), 1, "{menu:?}");
        let texts = click(&mut options, add[0].center(), Primary);
        assert!(options.favourites.contains(&details_view::Favourite::new(LIGHT, "Brightness")));
        assert_eq!(all(&texts, "Brightness").len(), 2, "{texts:?}");

        // Right-click Reach in Pinned: Unpin.
        let menu = click(&mut options, all(&texts, "Reach")[0].center(), Secondary);
        let remove = all(&menu, "Unpin");
        assert_eq!(remove.len(), 1, "{menu:?}");
        let texts = click(&mut options, remove[0].center(), Primary);
        assert!(!options.favourites.contains(&details_view::Favourite::new(LIGHT, "Reach")));
        assert_eq!(all(&texts, "Reach").len(), 1, "{texts:?}");

        // The star left of a favourite's name takes it out too (Brightness in
        // its own section, the second one drawn).
        let brightness = all(&texts, "Brightness")[1];
        let texts = click(&mut options, egui::pos2(brightness.left() - property_menu::STAR_LEFT, brightness.center().y), Primary);
        assert!(!options.favourites.contains(&details_view::Favourite::new(LIGHT, "Brightness")));
        assert_eq!(all(&texts, "Brightness").len(), 1, "{texts:?}");
        // The star of a row that isn't one adds it.
        let texts = click(&mut options, egui::pos2(brightness.left() - property_menu::STAR_LEFT, all(&texts, "Brightness")[0].center().y), Primary);
        assert!(options.favourites.contains(&details_view::Favourite::new(LIGHT, "Brightness")), "{texts:?}");

        // Copy All on the Pinned title: a line per pinned row, once each.
        property_menu::open_section_menu_of(&ctx, "Pinned");
        frames(&mut options, vec![]);
        property_menu::choose_in_open_menu(&ctx, property_menu::Action::CopyAll);
        let (_, copied) = favourites_frame_copied(&ctx, &mut options, vec![], &draw);
        assert_eq!(copied, ["Brightness=3.0\nNote=\"hello\"".to_owned()], "with Only Changed Settings off");
        options.only_modified = true;
        frames(&mut options, vec![]);
        property_menu::open_section_menu_of(&ctx, "Pinned");
        frames(&mut options, vec![]);
        property_menu::choose_in_open_menu(&ctx, property_menu::Action::CopyAll);
        let (_, copied) = favourites_frame_copied(&ctx, &mut options, vec![], &draw);
        assert_eq!(copied, ["Brightness=3.0\nNote=\"hello\"".to_owned()], "with Only Changed Settings on");
        options.only_modified = false;

        // Nothing pinned: no Pinned section.
        options.favourites.clear();
        let texts = frames(&mut options, vec![]);
        assert!(all(&texts, "Pinned").is_empty() && all(&texts, "Reach").len() == 1);
    }

    #[test]
    fn class_fields_show_their_tooltips_units_limits_conditions_and_assets() {
        use property_menu::Action::Paste;
        use std::cell::RefCell;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_actor::<Lamp>();
        let classes = app.world().resource::<ActorRegistry>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files::default();
        let lamp = |fields: &[(&str, &str)]| {
            let mut actor = ActorData::new("Lamp");
            fields.iter().for_each(|(name, value)| actor.set(name, value).unwrap());
            RefCell::new(cube().with_actor(actor))
        };
        let shown = |object: &RefCell<LevelObjectData>, clipboard: &str, input: egui::RawInput| {
            let draw = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut object.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
            panel_frame_input(&ctx, clipboard, input, &files, draw)
        };
        let fields = |object: &RefCell<LevelObjectData>| object.borrow().actor.clone().unwrap().fields;
        let texts = |object: &RefCell<LevelObjectData>| {
            shown(object, "", default());
            shown(object, "", default()).2
        };
        let has = |texts: &[(String, egui::Rect)], text: &str| texts.iter().any(|(t, _)| t == text);

        // Off: range and delays greyed out, steps shown; units after the numbers.
        let off = lamp(&[]);
        let seen = texts(&off);
        assert!(has(&seen, "Range") && has(&seen, "0.0 m") && has(&seen, "Steps"), "{seen:?}");
        // Names shown as Unreal shows them (`hum_sound` is "Hum Sound"), or as the
        // class says (DisplayName).
        assert!(has(&seen, "Hum Sound") && has(&seen, "How Loud") && !has(&seen, "hum sound"), "{seen:?}");
        // The sound and the picture are asset pickers ("None" chosen), the note a text box.
        assert_eq!(seen.iter().filter(|(t, _)| t == "None").count(), 2, "{seen:?}");
        // Greyed out: Paste into it does nothing.
        let range = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut off.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
        on_menu(&ctx, &files, ("Range", false), Paste, "5.0", range);
        assert!(!fields(&off).contains_key("range"), "greyed out");
        // Its tooltip, over its name.
        let at = seen.iter().find(|(t, _)| t == "Range").unwrap().1.center();
        ctx.style_mut(|style| style.interaction.tooltip_delay = 0.0);
        let hover = || egui::RawInput { events: vec![egui::Event::PointerMoved(at)], ..default() };
        shown(&off, "", hover());
        let (_, _, hovered) = shown(&off, "", hover());
        assert!(has(&hovered, "How far it lights."), "the tooltip shows over a greyed-out name too");

        // On: range can be edited, kept within its limits; steps hidden.
        let on = lamp(&[("lit", "true")]);
        let seen = texts(&on);
        assert!(!has(&seen, "Steps"), "hidden while lit (EditConditionHides)");
        let range = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut on.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
        on_menu(&ctx, &files, ("Range", false), Paste, "50", range);
        assert_eq!(fields(&on)["range"], Value::Number(Number::new(20.0)), "at most 20");
        on_menu(&ctx, &files, ("Range", false), Paste, "-3", range);
        assert!(!fields(&on).contains_key("range"), "at least 0: the default, so not stored");
        // A value outside the limits in the level stays until it's edited.
        let far = lamp(&[("lit", "true"), ("range", "35.0")]);
        texts(&far);
        assert_eq!(fields(&far)["range"], Value::Number(Number::new(35.0)));
        // An array's numbers have the field's unit.
        let listed = lamp(&[("lit", "true"), ("delays", "[0.5]")]);
        assert!(has(&texts(&listed), "0.5 s"));

        // Pasted numbers of arrays are kept within the limits too, on the
        // array and on an element.
        let lists = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut listed.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
        let seq = |text: &str| ron::from_str::<Value>(text).unwrap();
        on_menu(&ctx, &files, ("Delays", false), Paste, "[-5, 50]", lists);
        assert_eq!(fields(&listed)["delays"], seq("[0.0, 50.0]"));
        on_menu(&ctx, &files, ("[1]", false), Paste, "-3", lists);
        assert_eq!(fields(&listed)["delays"], seq("[0.0, 0.0]"));
        // Whole numbers: the least rounded up, the most down.
        on_menu(&ctx, &files, ("Counts", false), Paste, "[0, 20, 4]", lists);
        assert_eq!(fields(&listed)["counts"], seq("[1, 10, 4]"));
        // (Not 0: that's the default, which Reset to Default puts back as it is.)
        on_menu(&ctx, &files, ("How Loud", false), Paste, "-2", lists);
        assert_eq!(fields(&listed)["level"], seq("1"), "0.5 lets 1 through, not 0");
        on_menu(&ctx, &files, ("How Loud", false), Paste, "12", lists);
        assert_eq!(fields(&listed)["level"], seq("9"));
        // Copy Display Name copies the name shown; the level still saves `level`.
        let (copied, _) = on_menu(&ctx, &files, ("How Loud", false), property_menu::Action::CopyName, "", lists);
        assert_eq!(copied, ["How Loud"]);

        // + adds a value within the limits (and the click lands, as below).
        let click = |object: &RefCell<LevelObjectData>, at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
            shown(object, "", egui::RawInput { events: vec![egui::Event::PointerMoved(at), button(true)], ..default() });
            shown(object, "", egui::RawInput { events: vec![button(false)], ..default() });
            texts(object);
        };
        let counts = array_field::array_id("class.counts", egui::Id::new(Entity::PLACEHOLDER));
        click(&listed, ctx.read_response(counts.with("add")).expect("its + button").rect.center());
        assert_eq!(fields(&listed)["counts"], seq("[1, 10, 4, 1]"));

        // A greyed-out array: no Paste on it or its elements, no +, no Insert.
        let greyed = lamp(&[("delays", "[0.5]")]);
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut greyed.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
        texts(&greyed);
        on_menu(&ctx, &files, ("Delays", false), Paste, "[2.0]", draw);
        on_menu(&ctx, &files, ("[0]", false), Paste, "2.0", draw);
        assert_eq!(fields(&greyed)["delays"], seq("[0.5]"));
        let array = array_field::array_id("class.delays", egui::Id::new(Entity::PLACEHOLDER));
        click(&greyed, ctx.read_response(array.with("add")).expect("its + button").rect.center());
        assert_eq!(fields(&greyed)["delays"], seq("[0.5]"), "+ greyed out");
        array_field::open_element_menu_of(&ctx, "class.delays", 0);
        texts(&greyed);
        let dropdown = array.with(("element", 0usize)).with("element dropdown");
        assert!(!ctx.memory(|m| m.is_popup_open(dropdown)), "no Insert / Delete / Duplicate");
    }

    /// A class another one's fields may want: only one of these.
    #[derive(Component, Default, serde::Deserialize, Serialize, ClassFields)]
    #[serde(default)]
    struct Bulb {
        on: bool,
    }
    impl Actor for Bulb {}

    /// A class with fields naming other objects (Unreal's `TObjectPtr<ABulb>`).
    #[derive(Component, Default, serde::Deserialize, Serialize, ClassFields)]
    #[serde(default)]
    struct Switch {
        bulb: ObjectRef<Bulb>,
        target: ObjectRef,
        bulbs: Vec<ObjectRef<Bulb>>,
    }
    impl Actor for Switch {}

    /// A kind of data, another, and a class with fields taking the first.
    #[derive(Default, Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Item {
        name: String,
    }
    impl GameData for Item {}
    #[derive(Default, Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Lock {
        code: i32,
    }
    impl GameData for Lock {}
    #[derive(Component, Default, Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Pickup {
        /// What it is.
        item: DataRef<Item>,
        spares: Vec<DataRef<Item>>,
        lock: DataRef<Lock>,
    }
    impl Actor for Pickup {}

    #[test]
    fn class_data_fields_pick_data_assets_of_their_kind() {
        use std::cell::RefCell;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_data::<Item>().add_data::<Lock>().add_actor::<Pickup>();
        let classes = app.world().resource::<ActorRegistry>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let data = [("Items/Key.data.ron", "Item"), ("Items/Tape.data.ron", "Item"), ("Locks/Hall.data.ron", "Lock"), ("Items/Broken.data.ron", "")];
        let files = Files { data: data.map(|(path, kind)| (path.into(), kind.into())).into(), ..default() };
        let mut actor = ActorData::new("Pickup");
        actor.set("spares", r#"["Items/Key.data.ron"]"#).unwrap();
        let object = RefCell::new(cube().with_actor(actor));
        let class = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut object.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
        let open = |id: &str| {
            crate::asset_picker::open_picker_of(&ctx, id);
            panel_frame_input(&ctx, "", default(), &files, class);
            panel_frame_input(&ctx, "", default(), &files, class).2
        };
        let field = |name: &str| object.borrow().actor.as_ref().unwrap().fields.get(name).cloned();
        let has = |texts: &[(String, egui::Rect)], text: &str| texts.iter().any(|(t, _)| t == text);
        // Only those of its kind; the one chosen is the field's, by its path.
        let texts = open("data item");
        assert!(has(&texts, "Tape.data.ron") && !has(&texts, "Hall.data.ron"), "{texts:?}");
        let tape = texts.iter().find(|(t, _)| t == "Tape.data.ron").unwrap().1.center();
        click_in_panel(&ctx, &files, "", tape, class);
        assert_eq!(field("item"), Some(Value::String("Items/Tape.data.ron".into())));
        let locks = open("data lock");
        assert!(has(&locks, "Hall.data.ron"), "{locks:?}");
        // A kind the game doesn't list has none, not the files that can't be read.
        let unlisted = |panel: &mut Panel, commands: &mut Commands| {
            let Panel { ui, files, .. } = panel;
            files.class_data_picker(ui, "unlisted", &mut String::new(), "", commands);
        };
        crate::asset_picker::open_picker_of(&ctx, "data unlisted");
        panel_frame_input(&ctx, "", default(), &files, unlisted);
        let texts = panel_frame_input(&ctx, "", default(), &files, unlisted).2;
        assert!(has(&texts, "0 items") && !has(&texts, "Broken.data.ron"), "{texts:?}");
        open("data item");
        // One of another kind isn't pasted.
        let (_, failed) = on_menu(&ctx, &files, ("Item", false), property_menu::Action::Paste, "\"Locks/Hall.data.ron\"", class);
        assert!(failed.is_some());
        assert_eq!(field("item"), Some(Value::String("Items/Tape.data.ron".into())));
        let (_, failed) = on_menu(&ctx, &files, ("Item", false), property_menu::Action::Paste, "\"Items/Key.data.ron\"", class);
        assert_eq!((failed, field("item")), (None, Some(Value::String("Items/Key.data.ron".into()))));
        // An element of the array has one too.
        let element = array_field::array_id("class.spares", egui::Id::new(Entity::PLACEHOLDER)).with(("element", 0usize));
        let texts = open(&format!("data spares {element:?}"));
        assert!(has(&texts, "Tape.data.ron") && !has(&texts, "Hall.data.ron"), "{texts:?}");
    }

    /// A class with fields choosing a table's row (Unreal's `FDataTableRowHandle`).
    #[derive(Component, Default, Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Shelf {
        /// What's on it.
        item: RowRef<Item>,
        more: Vec<RowRef<Item>>,
        any: RowRef,
    }
    impl Actor for Shelf {}

    #[test]
    fn row_fields_pick_tables_of_their_kind_then_one_of_its_rows() {
        use std::cell::RefCell;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_data::<Item>().add_data::<Lock>().add_actor::<Shelf>();
        let classes = app.world().resource::<ActorRegistry>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let table = |path: &str, kind: &str, rows: &[&str]| TableInfo { path: path.into(), kind: kind.into(), rows: rows.iter().map(|r| r.to_string()).collect() };
        let tables = vec![
            table("Data/Items.table.ron", "Item", &["Key", "Tape"]),
            table("Data/More Items.table.ron", "Item", &["Lamp"]),
            table("Data/Locks.table.ron", "Lock", &["Hall"]),
        ];
        let data_tables = tables.iter().map(|t| t.path.clone()).collect();
        let files = Files { tables, data_tables, ..default() };
        let mut actor = ActorData::new("Shelf");
        actor.set("more", r#"[{"table": "Data/Items.table.ron", "row": "Gone"}]"#).unwrap();
        let object = RefCell::new(cube().with_actor(actor));
        let class = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut object.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
        let open = |id: &str| {
            crate::asset_picker::open_picker_of(&ctx, id);
            panel_frame_input(&ctx, "", default(), &files, class);
            panel_frame_input(&ctx, "", default(), &files, class).2
        };
        let has = |texts: &[(String, egui::Rect)], text: &str| texts.iter().any(|(t, _)| t == text);
        // The last one, in the dropdown open over the rows.
        let click = |texts: &[(String, egui::Rect)], text: &str| {
            let at = texts.iter().rev().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text}: {texts:?}")).1.center();
            click_in_panel(&ctx, &files, "", at, class);
        };
        let field = |name: &str| object.borrow().actor.as_ref().unwrap().fields.get(name).cloned();
        let saved = |table: &str, row: &str| RowRef::<AnyRow>::new(table, row).saved();

        // Each on its row, a Row row under it (and under each of the list's).
        let shown = panel_frame_input(&ctx, "", default(), &files, class).2;
        assert!(has(&shown, "Item") && has(&shown, "More") && has(&shown, "Gone"), "{shown:?}");
        assert_eq!(shown.iter().filter(|(t, _)| t == "Row").count(), 3, "{shown:?}");
        // Only the tables of its rows' kind (Unreal's RowType meta).
        let texts = open("table class.item");
        assert!(has(&texts, "Items.table.ron") && has(&texts, "More Items.table.ron") && !has(&texts, "Locks.table.ron"), "{texts:?}");
        click(&texts, "Items.table.ron");
        assert_eq!(field("item"), Some(saved("Data/Items.table.ron", "")), "no row yet");
        // Its rows, with None, as radio buttons; the one chosen kept by its name.
        let texts = open("row class.item");
        assert!(has(&texts, "None") && has(&texts, "Key") && has(&texts, "Tape") && !has(&texts, "Lamp"), "{texts:?}");
        click(&texts, "Tape");
        assert_eq!(field("item"), Some(saved("Data/Items.table.ron", "Tape")));
        // Another table without that row: the row goes back to none.
        let texts = open("table class.item");
        click(&texts, "More Items.table.ron");
        assert_eq!(field("item"), Some(saved("Data/More Items.table.ron", "")));
        // Rows of any kind: every table.
        let texts = open("table class.any");
        assert!(has(&texts, "Locks.table.ron") && has(&texts, "Items.table.ron"), "{texts:?}");

        // An element of the list: a row the table hasn't is kept until another is chosen.
        let texts = open("row class.more,0");
        assert!(has(&texts, "Key") && has(&texts, "Tape"), "{texts:?}");
        click(&texts, "Key");
        assert_eq!(field("more"), Some(Value::Seq(vec![saved("Data/Items.table.ron", "Key")])));

        // Reset to Default: the table and the row together, nothing kept.
        let reset = panel_frame_input(&ctx, "", default(), &files, class).2;
        let arrows: Vec<_> = reset.iter().filter(|(t, _)| t == icons::ARROW_COUNTER_CLOCKWISE).map(|(_, rect)| *rect).collect();
        let item_row = reset.iter().find(|(t, _)| t == "Item").unwrap().1;
        let arrow = arrows.iter().find(|rect| (rect.center().y - item_row.center().y).abs() < 4.0).expect("Item's reset arrow");
        click_in_panel(&ctx, &files, "", arrow.center(), class);
        assert_eq!(field("item"), None);
    }

    /// A class with event calls (Unity's `UnityEvent`): one, and a list.
    #[derive(Component, Default, Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Teller {
        one: EventCall,
        tell: Vec<EventCall>,
    }
    impl Actor for Teller {}

    #[test]
    fn event_calls_offer_the_events_their_object_answers() {
        use std::cell::RefCell;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_actor::<Teller>();
        let classes = app.world().resource::<ActorRegistry>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let candidate = |name: &str| {
            (Candidate { entity: Entity::PLACEHOLDER, name: name.into(), icon: icons::CUBE, colour: theme::TEXT, kind: String::new() }, String::new())
        };
        let info = |name: &str, tooltip: &str| EventInfo { name: name.into(), tooltip: tooltip.into() };
        let events = BTreeMap::from([
            ("Door".to_owned(), vec![info("open", "Opens it"), info("close", ""), info("show", ""), info("hide", "")]),
            ("Lamp".to_owned(), vec![info("turn_on", ""), info("turn_off", "Switches it off"), info("show", ""), info("hide", "")]),
        ]);
        let files = Files { objects: vec![candidate("Door"), candidate("Lamp")], events, ..default() };
        let mut actor = ActorData::new("Teller");
        actor.set("tell", r#"[{"object": "Door", "event": "close"}, {"object": "Lamp", "event": "explode"}]"#).unwrap();
        let object = RefCell::new(cube().with_actor(actor));
        let class = |panel: &mut Panel, commands: &mut Commands| panel.class(&mut object.borrow_mut(), Entity::PLACEHOLDER, classes, commands);
        let open = |id: &str| {
            crate::asset_picker::open_picker_of(&ctx, id);
            panel_frame_input(&ctx, "", default(), &files, class);
            panel_frame_input(&ctx, "", default(), &files, class).2
        };
        let has = |texts: &[(String, egui::Rect)], text: &str| texts.iter().any(|(t, _)| t == text);
        let tell = || object.borrow().actor.as_ref().unwrap().fields.get("tell").cloned();

        // The first's: what the Door answers, by the names Properties shows.
        let shown = panel_frame_input(&ctx, "", default(), &files, class).2;
        assert!(has(&shown, "Tell") && has(&shown, "Close") && has(&shown, "Explode"), "each element's event on a row of its own: {shown:?}");
        assert_eq!(shown.iter().filter(|(t, _)| t == "Event").count(), 3, "under the single one and each of the list's");
        let texts = open("event class.tell,0");
        assert!(has(&texts, "Open") && has(&texts, "Hide") && !has(&texts, "Turn Off"), "{texts:?}");
        let at = texts.iter().find(|(t, _)| t == "Open").unwrap().1.center();
        click_in_panel(&ctx, &files, "", at, class);
        let saved = |calls: &[(&str, &str)]| Some(Value::Seq(calls.iter().map(|(o, e)| EventCall::saved(o, e)).collect()));
        assert_eq!(tell(), saved(&[("Door", "open"), ("Lamp", "explode")]), "chosen by its name as on_event gets it");

        // The second's: the Lamp's; the event it doesn't answer is kept until another is chosen.
        let texts = open("event class.tell,1");
        assert!(has(&texts, "Turn On") && has(&texts, "Turn Off") && !has(&texts, "Close"), "{texts:?}");
        let at = texts.iter().find(|(t, _)| t == "Turn Off").unwrap().1.center();
        click_in_panel(&ctx, &files, "", at, class);
        assert_eq!(tell(), saved(&[("Door", "open"), ("Lamp", "turn_off")]));

        // The single one names no object: its dropdown stays shut and says None.
        let texts = open("event class.one");
        assert!(has(&texts, "None") && !has(&texts, "Hide") && !has(&texts, "Turn On"), "{texts:?}");
        assert!(object.borrow().actor.as_ref().unwrap().fields.get("one").is_none(), "only what differs is kept");
    }

    #[test]
    fn a_sequence_players_properties_choose_its_sequence_how_it_plays_and_what_it_tells() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let candidate = |name: &str| {
            (Candidate { entity: Entity::PLACEHOLDER, name: name.into(), icon: icons::CUBE, colour: theme::TEXT, kind: String::new() }, String::new())
        };
        let info = |name: &str| EventInfo { name: name.into(), tooltip: String::new() };
        let events = BTreeMap::from([("Lamp".to_owned(), vec![info("turn_on"), info("turn_off"), info("show"), info("hide")])]);
        let files = Files { objects: vec![candidate("Lamp")], events, sequences: vec!["Cutscenes/Intro.sequence.ron".into()], ..default() };
        let call = CallValue { object: Some("Lamp".into()), event: "turn_off".into() }.call();
        assert_eq!((call.object.name(), call.event.as_str()), ("Lamp", "turn_off"), "kept as the level saves it");
        assert_eq!(CallValue::of_call(&call), CallValue { object: Some("Lamp".into()), event: "turn_off".into() });
        let placed = PlacedSequence { sequence: "Cutscenes/Intro.sequence.ron".into(), when_finished: vec![call], ..default() };
        let object = RefCell::new(LevelObjectData::new("Cutscene", Transform::IDENTITY, ObjectKind::SequencePlayer(placed)));
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.sequence_player(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let has = |texts: &[(String, egui::Rect)], text: &str| texts.iter().any(|(t, _)| t == text);
        let shown = panel_frame_input(&ctx, "", default(), &files, draw).2;
        for row in ["SEQUENCE PLAYER", "Sequence", "Intro.sequence.ron", "Play on Start", "Loop", "When Finished", "Event", "Turn Off"] {
            assert!(has(&shown, row), "{row}: {shown:?}");
        }
        crate::asset_picker::open_picker_of(&ctx, "event when_finished,0");
        panel_frame_input(&ctx, "", default(), &files, draw);
        let texts = panel_frame_input(&ctx, "", default(), &files, draw).2;
        let at = texts.iter().find(|(t, _)| t == "Turn On").unwrap_or_else(|| panic!("{texts:?}")).1.center();
        click_in_panel(&ctx, &files, "", at, draw);
        let ObjectKind::SequencePlayer(placed) = &object.borrow().kind else { unreachable!() };
        assert_eq!(placed.when_finished.iter().map(|c| (c.object.name().to_owned(), c.event.clone())).collect::<Vec<_>>(), [("Lamp".to_owned(), "turn_on".to_owned())]);
    }

    #[test]
    fn class_object_fields_pick_objects_of_their_class_and_follow_renames() {
        use crate::object_picker::ObjectPick;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .add_actor::<Bulb>()
            .add_actor::<Switch>();
        let world = app.world_mut();
        let named = |name: &str, class: Option<&str>, fields: &[(&str, &str)]| {
            let mut data = LevelObjectData { name: name.into(), ..cube() };
            if let Some(class) = class {
                let mut actor = ActorData::new(class);
                fields.iter().for_each(|(field, value)| actor.set(field, value).unwrap());
                data = data.with_actor(actor);
            }
            data
        };
        let bulb = spawn_object(world, &named("Hall Bulb", Some("Bulb"), &[]));
        let sofa = spawn_object(world, &named("Sofa", None, &[]));
        let switch = spawn_object(world, &named("Switch", Some("Switch"), &[("bulb", r#""Gone""#), ("bulbs", r#"["Hall Bulb"]"#)]));
        world.resource_mut::<EditorState>().selected.set([switch]);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let draw = |world: &mut World, events: Vec<egui::Event>| {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 1400.0)));
            let input = egui::RawInput { events, screen_rect, ..default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| details_tab(ui, world));
            });
        };
        let field = |world: &World, name: &str| object_data(world.entity(switch)).unwrap().actor.unwrap().fields.get(name).cloned();
        let text = |name: &str| Some(Value::String(name.into()));
        draw(world, vec![]);
        draw(world, vec![]);

        // The eyedropper of a Bulb field takes only Bulbs; of an Actor field, any.
        crate::object_picker::start_eyedropper_of(&ctx, "class.bulb");
        draw(world, vec![]);
        let choices = |world: &World| world.resource::<EditorState>().object_pick.as_ref().map(|p| (p.kind.clone(), p.choices.clone()));
        assert_eq!(choices(world), Some(("Bulb".into(), vec![bulb])));
        crate::object_picker::start_eyedropper_of(&ctx, "class.target");
        draw(world, vec![]);
        let (kind, mut any) = choices(world).unwrap();
        any.sort();
        let mut all = vec![bulb, sofa, switch];
        all.sort();
        assert_eq!((kind.as_str(), any), ("Object", all));

        // What it picks is the field's, by name; something else isn't taken.
        let pick = |world: &mut World, picker: &str, picked: Entity| {
            let pick = ObjectPick { picker: picker.into(), owner: Some(switch), picked: Some(picked), shown: true, ..default() };
            world.resource_mut::<EditorState>().object_pick = Some(pick);
            draw(world, vec![]);
        };
        pick(world, "class.bulb", sofa);
        assert_eq!(field(world, "bulb"), text("Gone"), "a Sofa isn't a Bulb");
        pick(world, "class.bulb", bulb);
        assert_eq!(field(world, "bulb"), text("Hall Bulb"));
        pick(world, "class.target", sofa);
        assert_eq!(field(world, "target"), text("Sofa"));
        // Each element of an array of Bulbs has a picker of its own, also only for Bulbs.
        let element = array_field::array_id("class.bulbs", egui::Id::new(switch)).with(("element", 0usize));
        let element = format!("class.bulbs {element:?}");
        crate::object_picker::start_eyedropper_of(&ctx, &element);
        draw(world, vec![]);
        assert_eq!(choices(world), Some(("Bulb".into(), vec![bulb])), "an element's eyedropper");
        pick(world, &element, sofa);
        assert_eq!(field(world, "bulbs"), Some(Value::Seq(vec![Value::String("Hall Bulb".into())])), "a Sofa isn't a Bulb");

        // Renamed in the Outliner: what names it follows.
        crate::references::rename_object(world, bulb, "Kitchen Bulb");
        assert_eq!(field(world, "bulb"), text("Kitchen Bulb"));
        assert_eq!(field(world, "bulbs"), Some(Value::Seq(vec![Value::String("Kitchen Bulb".into())])), "in an array too");
        assert_eq!(field(world, "target"), text("Sofa"), "names of others stay");

        // Renamed in Details' name box: on Enter, not while typing.
        world.resource_mut::<EditorState>().selected.set([sofa]);
        draw(world, vec![]);
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("object name", sofa))));
        draw(world, vec![]);
        let key = |key, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: default() };
        draw(world, vec![key(egui::Key::End, true), egui::Event::Text(" 2".into())]);
        assert_eq!(world.get::<Name>(sofa).unwrap().as_str(), "Sofa", "not while typing");
        assert_eq!(field(world, "target"), text("Sofa"));
        draw(world, vec![key(egui::Key::Enter, true)]);
        draw(world, vec![]);
        assert_eq!(world.get::<Name>(sofa).unwrap().as_str(), "Sofa 2");
        assert_eq!(field(world, "target"), text("Sofa 2"));
    }

    #[test]
    fn class_array_elements_keep_their_kind() {
        let float = |x: f64| Value::Number(Number::new(x));
        let whole = |x: i64| Value::Number(Number::Integer(x));
        // Whole numbers stay whole; a decimal in a level is rounded.
        assert_eq!(i64::list(&Value::Seq(vec![whole(3), float(2.6)])), [3, 3]);
        assert_eq!(7_i64.value(), whole(7));
        assert_eq!(f64::list(&Value::Seq(vec![whole(1), float(0.5)])), [1.0, 0.5]);
        assert_eq!(0.5_f64.value(), float(0.5));
        // Not an array, or elements of another kind: none of them.
        assert!(String::list(&float(1.0)).is_empty());
        assert_eq!(String::list(&Value::Seq(vec![Value::String("a".into()), Value::Bool(true)])), ["a"]);
        // A paste on the array's row is read as the field's kind (`property_menu`).
        assert_eq!(property_menu::value_from_text::<Vec<f64>>("[1, 2.5]"), Some(vec![1.0, 2.5]));
        assert_eq!(property_menu::value_from_text::<Vec<i64>>("[1.5]"), None, "a whole number stays whole");
        assert_eq!(property_menu::value_from_text::<Vec<bool>>(r#"["yes"]"#), None);
        assert_eq!(class_array_id("tags"), "class.tags", "apart from Details > Tags");
    }

    #[test]
    fn a_checker_texture_pastes_into_another_texture() {
        use property_menu::Action::{Copy, Paste};
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { textures: vec!["Textures/wood.png".into()], ..default() };
        let texture_of = |object: &mut LevelObjectData| match &mut object.kind {
            ObjectKind::Primitive { texture, .. } => texture.clone(),
            _ => None,
        };
        let mut checked = cube();
        if let ObjectKind::Primitive { texture, .. } = &mut checked.kind {
            *texture = Some(nos_engine::level::BUILTIN_CHECKER.into());
        }
        let from = RefCell::new(checked);
        let to = RefCell::new(cube());
        let from_material = |panel: &mut Panel, commands: &mut Commands| panel.material(&mut from.borrow_mut(), commands);
        let to_material = |panel: &mut Panel, commands: &mut Commands| panel.material(&mut to.borrow_mut(), commands);
        let (copied, _) = on_menu(&ctx, &files, ("Texture", false), Copy, "", from_material);
        let (_, failed) = on_menu(&ctx, &files, ("Texture", false), Paste, &copied[0], to_material);
        assert_eq!(failed, None);
        assert_eq!(texture_of(&mut to.borrow_mut()).as_deref(), Some(nos_engine::level::BUILTIN_CHECKER));
    }

    #[test]
    fn the_sound_rows_picker_fits_the_panel() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let long = "Sounds/Ambience/Some/Deep/Folder/a_long_recording_of_footsteps_walking_about_upstairs.ogg";
        let files = Files { sounds: vec![long.into()], ..default() };
        let source = SoundSource { sound: long.into(), ..default() };
        let hum = RefCell::new(LevelObjectData::new("Hum", Transform::default(), ObjectKind::Sound(source)));
        let sound = |panel: &mut Panel, commands: &mut Commands| panel.sound(&mut hum.borrow_mut(), Entity::PLACEHOLDER, commands);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 900.0));
        let input = || egui::RawInput { screen_rect: Some(screen), ..default() };
        panel_frame_input(&ctx, "", input(), &files, sound);
        let (_, _, texts) = panel_frame_input(&ctx, "", input(), &files, sound);
        let name = texts.iter().find(|(t, _)| t.starts_with("a_long_recording")).unwrap_or_else(|| panic!("{texts:?}")).1;
        assert!(name.right() < 360.0 - 20.0, "{name:?}");
    }

    /// What Properties and Level Settings change while playing goes on Stop.
    #[test]
    fn whats_changed_while_playing_goes_on_stop() {
        let mut app = nos_engine::testing::test_app_with(60.0, build);
        app.init_resource::<EditorState>().init_resource::<CurrentLevel>();
        let model = |path: &str| ObjectKind::Model { path: path.into(), animated: false, autoplay: None };
        let world = app.world_mut();
        let lamp = spawn_object(world, &LevelObjectData::new("Lamp", Transform::default(), ObjectKind::Empty));
        let sofa = spawn_object(world, &LevelObjectData::new("Sofa", Transform::default(), model("Meshes/sofa.glb")));
        app.update();
        app.update();
        // A part of the lamp, moved twice.
        let shade = app.world_mut().spawn((Name::new("Shade"), Transform::from_xyz(0.0, 0.5, 0.0), ChildOf(lamp))).id();
        for x in [1.0, 2.0] {
            set_part_transform(app.world_mut(), shade, Transform::from_xyz(x, 0.0, 0.0));
            assert_eq!(app.world().get::<Transform>(shade).unwrap().translation.x, x);
        }
        let data = |app: &App, e| object_data(app.world().entity(e)).unwrap();
        let (lamp_before, sofa_before) = (data(&app, lamp), data(&app, sofa));
        let wind = app.world().resource::<NosEnvironment>().wind.strength;

        let mut changed = lamp_before.clone();
        changed.transform = (&Transform::from_xyz(1.0, 2.0, 3.0)).into();
        changed.name = "Torch".into();
        set_object(app.world_mut(), lamp, &changed);
        assert_eq!(data(&app, lamp), changed, "shows at once");
        // A model's file: refused, as the object would be made anew.
        set_object(app.world_mut(), sofa, &LevelObjectData { kind: model("Meshes/chair.glb"), ..sofa_before.clone() });
        assert!(app.world().get_entity(sofa).is_ok() && !app.world().resource::<EditorState>().toasts.is_empty());
        app.world_mut().resource_mut::<NosEnvironment>().wind.strength = 2.5;
        app.update();

        nos_engine::testing::stop(&mut app);
        assert_eq!((data(&app, lamp), data(&app, sofa)), (lamp_before, sofa_before));
        assert_eq!(app.world().resource::<NosEnvironment>().wind.strength, wind);
        assert_eq!(*app.world().get::<Transform>(shade).unwrap(), Transform::from_xyz(0.0, 0.5, 0.0));
        // Changed while editing, they stay.
        set_part_transform(app.world_mut(), shade, Transform::from_xyz(3.0, 0.0, 0.0));
        app.world_mut().resource_mut::<NosEnvironment>().wind.strength = 1.5;
        app.update();
        assert_eq!(app.world().resource::<NosEnvironment>().wind.strength, 1.5);
        assert_eq!(app.world().get::<Transform>(shade).unwrap().translation.x, 3.0);
    }

    /// Attached To changed in Properties: the object stays where it is, its transform
    /// from what it's on now (Unreal's `KeepWorldTransform`); let go of, from the level.
    #[test]
    fn attached_in_properties_it_stays_where_it_is() {
        let mut app = nos_engine::testing::test_app_with(60.0, build);
        app.init_resource::<EditorState>().init_resource::<CurrentLevel>();
        let world = app.world_mut();
        let table = spawn_object(world, &LevelObjectData::new("Table", Transform::from_xyz(2.0, 0.0, 0.0), ObjectKind::Empty));
        let lamp = spawn_object(world, &LevelObjectData::new("Lamp", Transform::from_xyz(2.5, 1.0, 0.0), ObjectKind::Empty));
        app.update();
        let data = |app: &App, e| object_data(app.world().entity(e)).unwrap();
        let on_table = LevelObjectData { attach: Some(LevelAttach::to("Table")), ..data(&app, lamp) };
        set_object(app.world_mut(), lamp, &on_table);
        app.update();
        let lamp = app.world().resource::<EditorState>().selected.main().unwrap_or(lamp);
        assert_eq!(app.world().get::<ChildOf>(lamp).map(ChildOf::parent), Some(table));
        assert_eq!(data(&app, lamp).transform.translation, [0.5, 1.0, 0.0], "from the table");
        // Its transform changed too: as given.
        let moved = LevelObjectData { attach: None, transform: (&Transform::from_xyz(0.0, 3.0, 0.0)).into(), ..data(&app, lamp) };
        set_object(app.world_mut(), lamp, &moved);
        app.update();
        let lamp = app.world().resource::<EditorState>().selected.main().unwrap_or(lamp);
        assert_eq!(data(&app, lamp).transform.translation, [0.0, 3.0, 0.0]);
        assert!(app.world().get::<ChildOf>(lamp).is_none());
    }

    #[test]
    fn a_model_given_another_file_is_rebuilt_and_stays_selected() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()));
        app.init_asset::<Scene>();
        let world = app.world_mut();
        world.init_resource::<EditorState>();
        let model = |path: &str| ObjectKind::Model { path: path.into(), animated: false, autoplay: None };
        let sofa = spawn_object(world, &LevelObjectData::new("Sofa", Transform::default(), model("Meshes/sofa.glb")));
        let order = *world.get::<ListOrder>(sofa).unwrap();
        world.resource_mut::<EditorState>().selected.set([sofa]);
        let mut data = object_data(world.entity(sofa)).unwrap();
        data.kind = model("Meshes/chair.glb");
        set_object(world, sofa, &data);
        assert!(world.get_entity(sofa).is_err(), "built again");
        let main = world.resource::<EditorState>().selected.main().unwrap();
        assert_eq!(object_data(world.entity(main)).map(|d| d.kind), Some(model("Meshes/chair.glb")));
        assert_eq!(world.get::<ListOrder>(main), Some(&order), "its place in the Outliner kept");
        assert!(world.resource::<EditorState>().toasts.is_empty(), "no \"can't change that way\"");
    }

    #[test]
    fn shape_physics_rendering_and_volume_rows_have_the_menu_too() {
        use property_menu::Action::{CopyAll, PasteAll};
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(cube());
        let shape = |panel: &mut Panel, _: &mut Commands| panel.shape(&mut object.borrow_mut());
        assert_eq!(on_section(&ctx, "Shape", CopyAll, "", shape), vec!["Shape=\"Cube\"\nSize=(1.0,1.0,1.0)".to_owned()]);
        on_section(&ctx, "Shape", PasteAll, "Shape=Sphere\nRadius=2.0", shape);
        let kind = object.borrow().kind.clone();
        let ObjectKind::Primitive { shape: sphere, .. } = kind else { panic!() };
        assert_eq!(sphere, Shape::Sphere { radius: 2.0 }, "the kind by name, then its size");

        let physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut object.borrow_mut(), commands);
        let copied = on_section(&ctx, "Physics", CopyAll, "", physics);
        assert_eq!(copied, vec!["Simulate physics=false\nFootsteps=\"\"".to_owned()]);
        on_section(&ctx, "Physics", PasteAll, "Simulate physics=true\nMade of=Metal", physics);
        let prop = object.borrow().physics.clone().expect("simulates");
        assert_eq!((prop.friction, prop.bounciness), (0.35, 0.1));

        let rendering = |panel: &mut Panel, _: &mut Commands| panel.rendering(&mut object.borrow_mut());
        on_section(&ctx, "Rendering", PasteAll, "Blob shadow=true\nHidden in game=true", rendering);
        assert!(object.borrow().blob_shadow.is_some() && object.borrow().hidden_in_game);

        // The Sound section, its parts in per cent as shown.
        let hum = RefCell::new(LevelObjectData::new("Hum", Transform::default(), ObjectKind::Sound(SoundSource::default())));
        let sound = |panel: &mut Panel, commands: &mut Commands| panel.sound(&mut hum.borrow_mut(), Entity::PLACEHOLDER, commands);
        let copied = on_section(&ctx, "Sound", CopyAll, "", sound).concat();
        assert!(copied.starts_with("Sound=\"\"\nVolume=100.0\nPitch=1.0\n"), "{copied}");
        assert!(copied.contains("Everywhere=false\nShape=\"Sphere\"\nRadius=1.0\nFalloff=12.0\nCurve=Natural\nThrough walls=35.0"), "{copied}");
        on_section(&ctx, "Sound", PasteAll, "Volume=50\nEverywhere=true\nGroup=Music", sound);
        let ObjectKind::Sound(source) = hum.borrow().kind.clone() else { panic!() };
        assert_eq!((source.volume, source.attenuation, source.group.as_str()), (0.5, None, "Music"));

        let volume = |panel: &mut Panel, _: &mut Commands| panel.collision_volume(&mut object.borrow_mut());
        on_section(&ctx, "Collision Volume", PasteAll, "Shape=Sphere\nRadius=3.0", volume);
        assert_eq!(object.borrow().volume.as_ref().map(|v| v.shape.clone()), Some(VolumeShape::Sphere { radius: 3.0 }));
    }

    #[test]
    fn a_rows_name_drags_its_number_and_units_are_shown() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut barrel = cube();
        barrel.physics = Some(PhysicsProp { mass: 10.0, ..default() });
        let object = RefCell::new(barrel);
        let physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut object.borrow_mut(), commands);
        // The first frame finds out which rows have one number.
        let (_, _, texts) = panel_frame_with(&ctx, "", vec![], physics);
        let find = |text: &str| texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).1;
        // Units after the numbers.
        find("10.0 kg");
        assert_eq!(texts.iter().filter(|(t, _)| t == "0.0 m/s").count(), 3, "Starts with, in m/s");
        let drag = |from: egui::Pos2, by: f32| {
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: default() };
            panel_frame_with(&ctx, "", vec![egui::Event::PointerMoved(from)], physics);
            panel_frame_with(&ctx, "", vec![button(from, true)], physics);
            for step in 1..=4 {
                let at = from + egui::vec2(by * step as f32 / 4.0, 0.0);
                panel_frame_with(&ctx, "", vec![egui::Event::PointerMoved(at)], physics);
            }
            panel_frame_with(&ctx, "", vec![button(from + egui::vec2(by, 0.0), false)], physics);
        };
        // Mass: 0.5 kg a point, as its box.
        drag(find("Mass"), 20.0);
        assert_eq!(object.borrow().physics.as_ref().map(|p| p.mass), Some(20.0));
        // Friction's slider: its whole range (1.5) in 200 points.
        let friction = object.borrow().physics.as_ref().unwrap().friction;
        drag(find("Friction"), 40.0);
        let now = object.borrow().physics.as_ref().unwrap().friction;
        assert!((now - (friction + 0.3)).abs() < 0.001, "{friction} to {now}");
        // A vector's name: each box is dragged on its own.
        drag(find("Starts with"), 40.0);
        assert_eq!(object.borrow().physics.as_ref().map(|p| p.start_speed), Some([0.0; 3]));
    }

    /// Collision > Physics Material takes one of the game's physics materials (Unreal's
    /// Phys Material Override), pasted too, and nothing else; Made of offers them beside
    /// the ready-made ones: choosing one makes the object of it, a ready-made one clears it
    /// and fills in friction and bounciness.
    #[test]
    fn a_physics_material_is_chosen_in_collision_and_in_made_of() {
        use property_menu::Action::PasteAll;
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { physics_materials: vec!["Physics/Oak.physmat.ron".into(), "Physics/Tile.physmat.ron".into(), "Physics/Wood.physmat.ron".into()], ..default() };
        let mut barrel = cube();
        barrel.physics = Some(PhysicsProp { friction: 0.5, bounciness: 0.15, ..default() });
        let object = RefCell::new(barrel);
        let collision = |panel: &mut Panel, commands: &mut Commands| panel.collision(&mut object.borrow_mut(), commands);
        let frame = |clipboard: &str, draw: &dyn Fn(&mut Panel, &mut Commands)| panel_frame_input(&ctx, clipboard, egui::RawInput::default(), &files, draw);
        let texts = frame("", &collision).2;
        assert!(texts.iter().any(|(t, _)| t == "Physics Material") && texts.iter().any(|(t, _)| t == "None"), "{texts:?}");
        let paste = |text: &str| {
            property_menu::open_section_menu_of(&ctx, "Collision");
            frame("", &collision);
            property_menu::choose_in_open_menu(&ctx, PasteAll);
            frame(text, &collision).1
        };
        assert_eq!(paste("Physics Material=\"Physics/Tile.physmat.ron\""), None);
        assert_eq!(object.borrow().collision.physics_material, "Physics/Tile.physmat.ron");
        assert!(paste("Physics Material=\"Textures/wood.png\"").is_some(), "not a physics material: can't paste");
        assert_eq!(object.borrow().collision.physics_material, "Physics/Tile.physmat.ron");
        object.borrow_mut().collision.physics_material.clear();

        // Made of: Wood (ready-made, by its friction and bounciness), then the game's Oak. The
        // game's are marked with their icon, so its Wood isn't taken for the ready-made one.
        let game = |name: &str| format!("{}  {name}", ContentKind::PhysicsMaterial.icon());
        let physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut object.borrow_mut(), commands);
        let find = |texts: &[(String, egui::Rect)], text: &str| texts.iter().rev().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).1.center();
        let texts = frame("", &physics).2;
        click_in_panel(&ctx, &files, "", find(&texts, "Wood"), physics);
        let texts = frame("", &physics).2;
        assert!(texts.iter().any(|(t, _)| t == "The game's physics materials") && texts.iter().any(|(t, _)| t == "Metal"), "{texts:?}");
        let said = |text: &str| texts.iter().filter(|(t, _)| *t == text).count();
        assert!(said("Wood") == 2 && said(&game("Wood")) == 1, "the ready-made Wood (closed box and list) and the game's: {texts:?}");
        click_in_panel(&ctx, &files, "", find(&texts, &game("Oak")), physics);
        assert_eq!(object.borrow().collision.physics_material, "Physics/Oak.physmat.ron", "made of it");
        let texts = frame("", &physics).2;
        assert!(texts.iter().any(|(t, _)| *t == game("Oak")), "shown by its name and icon: {texts:?}");
        click_in_panel(&ctx, &files, "", find(&texts, &game("Oak")), physics);
        let texts = frame("", &physics).2;
        click_in_panel(&ctx, &files, "", find(&texts, "Metal"), physics);
        let object = object.borrow();
        assert_eq!((object.collision.physics_material.as_str(), object.physics.as_ref().map(|p| p.friction)), ("", Some(0.35)), "a ready-made one");
    }

    #[test]
    fn made_of_none_of_them_is_pasted_as_leave_it() {
        use property_menu::Action::{CopyAll, PasteAll};
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        // Friction and bounciness of no material: Made of is copied empty.
        let mut odd = cube();
        odd.physics = Some(PhysicsProp { friction: 0.2, bounciness: 0.4, ..default() });
        let odd = RefCell::new(odd);
        let physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut odd.borrow_mut(), commands);
        let copied = on_section(&ctx, "Physics", CopyAll, "", physics).concat();
        assert!(copied.contains("Made of=\"\"\n"), "{copied}");
        // Pasted into wood: no toast, still wood, the rest pasted.
        let mut wood = cube();
        wood.physics = Some(PhysicsProp { friction: 0.5, bounciness: 0.15, ..default() });
        let wood = RefCell::new(wood);
        let physics = |panel: &mut Panel, commands: &mut Commands| panel.physics(&mut wood.borrow_mut(), commands);
        property_menu::open_section_menu_of(&ctx, "Physics");
        panel_frame(&ctx, "", physics);
        property_menu::choose_in_open_menu(&ctx, PasteAll);
        let (_, failed, _) = panel_frame_with(&ctx, "Made of=\"\"\nMass=5.0", vec![], physics);
        assert_eq!(failed, None);
        let prop = wood.borrow().physics.clone().unwrap();
        assert_eq!((prop.friction, prop.bounciness, prop.mass), (0.5, 0.15, 5.0));
    }

    #[test]
    fn scale_padlock_leaves_paste_and_reset_as_they_are() {
        use property_menu::Action;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(PRESERVE_SCALE_RATIO), true));
        let mut object = cube();
        object.transform.translation = [0.0; 3];
        let with = |object: &mut LevelObjectData, scale: [f32; 3], action: Action, clipboard: &str| {
            object.transform.scale = scale;
            property_menu::open_menu_of(&ctx, "Scale");
            transform_frame(&ctx, object, "");
            property_menu::choose_in_open_menu(&ctx, action);
            transform_frame(&ctx, object, clipboard);
            object.transform.scale
        };
        // Unreal sets the value as it is; the padlock is for an edit of one axis.
        assert_eq!(with(&mut object, [1.0, 2.0, 1.0], Action::Reset, ""), [1.0; 3]);
        assert_eq!(with(&mut object, [1.0; 3], Action::Paste, "(1.0,2.0,1.0)"), [1.0, 2.0, 1.0]);
        object.transform.scale = [1.0; 3];
        property_menu::open_section_menu_of(&ctx, "Transform");
        transform_frame(&ctx, &mut object, "");
        property_menu::choose_in_open_menu(&ctx, Action::PasteAll);
        transform_frame(&ctx, &mut object, "Scale=(1.0,3.0,1.0)");
        assert_eq!(object.transform.scale, [1.0, 3.0, 1.0]);

        // The reset arrow too, with one axis off its default (the only arrow shown).
        let arrow = icons::ARROW_COUNTER_CLOCKWISE;
        let (_, texts) = transform_frame_with(&ctx, &mut object, "", vec![]);
        let at = texts.iter().find(|(t, _)| t == arrow).expect("Scale's reset arrow").1;
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
        for events in [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
            transform_frame_with(&ctx, &mut object, "", events);
        }
        assert_eq!(object.transform.scale, [1.0; 3]);
        assert!(ctx.data(|d| d.get_temp::<bool>(egui::Id::new(PRESERVE_SCALE_RATIO))) == Some(true), "still locked");
    }

    #[test]
    fn transform_rows_take_part_in_its_copy_all_and_paste_all() {
        use property_menu::Action;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut first = cube();
        first.transform.scale = [1.0, 2.0, 1.0];
        first.static_geometry = true;
        // Copy All on the title: every row, Mobility included.
        property_menu::open_section_menu_of(&ctx, "Transform");
        transform_frame(&ctx, &mut first, "");
        property_menu::choose_in_open_menu(&ctx, Action::CopyAll);
        let mut copied = Vec::new();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            property_menu::start_frame(ctx, || None);
            egui::CentralPanel::default().show(ctx, |ui| {
                let files = Files::default();
                Panel { ui, find: String::new(), files: &files, shown: 0, pass: Pass::Sections }.transform(&mut first);
            });
            property_menu::end_frame(ctx);
        });
        for command in output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                copied.push(text);
            }
        }
        let all = "Location=(5.0,1.0,0.0)\nRotation=(0.0,0.0,0.0)\nScale=(1.0,2.0,1.0)\nMobility=Static";
        assert_eq!(copied, vec![all.to_owned()]);

        // Paste All into another: Location in metres, Rotation in degrees, Mobility.
        let mut other = cube();
        other.physics = Some(PhysicsProp::default());
        property_menu::open_section_menu_of(&ctx, "Transform");
        transform_frame(&ctx, &mut other, "");
        property_menu::choose_in_open_menu(&ctx, Action::PasteAll);
        let pasted = "Location=(1.0,2.0,3.0)\nRotation=(0.0,90.0,0.0)\nScale=(2.0,2.0,2.0)\nMobility=Static";
        assert_eq!(transform_frame(&ctx, &mut other, pasted), None);
        assert_eq!((other.transform.translation, other.transform.scale), ([1.0, 2.0, 3.0], [2.0; 3]));
        let (yaw, _, _) = Transform::from(&other.transform).rotation.to_euler(EulerRot::YXZ);
        assert!((yaw.to_degrees() - 90.0).abs() < 0.01, "{yaw}");
        assert_eq!((other.static_geometry, other.physics), (true, None), "Static turns physics off, as clicking it");

        // Locked in the Outliner: its values stay, Mobility doesn't.
        let mut locked = cube();
        locked.locked = true;
        property_menu::open_section_menu_of(&ctx, "Transform");
        transform_frame(&ctx, &mut locked, "");
        property_menu::choose_in_open_menu(&ctx, Action::PasteAll);
        assert_eq!(transform_frame(&ctx, &mut locked, pasted), None);
        assert_eq!((locked.transform.translation, locked.static_geometry), ([5.0, 1.0, 0.0], true));
    }

    #[test]
    fn class_fields_are_pasted_as_their_own_kind() {
        use property_menu::Action;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        // The field's row with its menu open, then the frame after `action` is
        // chosen there: what it gives to set.
        let paste = |current: Value, default: Value, action: Action, clipboard: &str| {
            let frame = || {
                let mut result = None;
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    property_menu::start_frame(ctx, || Some(clipboard.to_owned()));
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(300.0, 20.0));
                        result = class_field_menu(ui, "hinge", rect, &current, &default, true, &FieldInfo::NONE);
                    });
                    property_menu::end_frame(ctx);
                });
                result
            };
            property_menu::open_menu_of(&ctx, "hinge");
            frame();
            property_menu::choose_in_open_menu(&ctx, action);
            frame()
        };
        let float = |n: f64| Value::Number(Number::new(n));
        assert_eq!(paste(float(0.49), float(0.5), Action::Paste, "0.25"), Some(float(0.25)));
        assert_eq!(paste(float(0.49), float(0.5), Action::Reset, ""), Some(float(0.5)));
        let whole = Value::Number(Number::Integer(3));
        assert_eq!(paste(whole.clone(), whole.clone(), Action::Paste, "5"), Some(Value::Number(Number::Integer(5))));
        assert_eq!(paste(whole.clone(), whole, Action::Paste, "2.5"), None, "a whole number stays whole");
        let words = Value::String("Sounds/Doors/Open".into());
        assert_eq!(paste(words.clone(), words, Action::Paste, "Sounds/Doors/Creak"), Some(Value::String("Sounds/Doors/Creak".into())));
        assert_eq!(paste(Value::Bool(true), Value::Bool(false), Action::Paste, "false"), Some(Value::Bool(false)));
        assert_eq!(paste(Value::Bool(true), Value::Bool(false), Action::Paste, "0.3"), None);
    }

    #[test]
    fn volumes_of_others() {
        let before = cube();
        let after = cube().with_volume(CollisionVolume::sphere(2.0));
        let (mut lamp, mut other) = (lamp("L", 1.0, 5.0), cube().with_volume(CollisionVolume::cuboid(Vec3::ONE)));
        copy_changes_to(&mut lamp, &before, &after, false);
        assert_eq!(lamp.volume, after.volume, "any object can have one");
        copy_changes_to(&mut other, &before, &after, false);
        assert_eq!(other.volume, Some(CollisionVolume::cuboid(Vec3::ONE)), "keeps its own");
        let mut untouched = cube().with_volume(CollisionVolume::cuboid(Vec3::ONE));
        copy_changes_to(&mut untouched, &after, &after, false);
        assert_eq!(untouched.volume, Some(CollisionVolume::cuboid(Vec3::ONE)), "not edited: kept");
    }

    /// An app that reads screen effects' shaders as the engine does, with
    /// `sources` loaded as those files (there are none here).
    fn effect_shaders(sources: &[(&'static str, String)]) -> App {
        let mut app = nos_engine::testing::screen_effect_app();
        let effects = sources.iter().map(|(path, _)| ScreenEffect { shader: (*path).into(), ..default() }).collect();
        app.world_mut().spawn((Camera3d::default(), ScreenEffects(effects)));
        app.update();
        for (path, source) in sources {
            load_effect_shader(&mut app, path, source);
        }
        app
    }

    /// `source` loaded as the file `path` (again, if it was), then checked.
    fn load_effect_shader(app: &mut App, path: &'static str, source: &str) {
        let handle = app.world().resource::<AssetServer>().get_handle::<Shader>(path).expect("asked for");
        app.world_mut().resource_mut::<Assets<Shader>>().insert(handle.id(), Shader::from_wgsl(source.to_owned(), path));
        app.update();
        app.update();
    }

    /// A screen effect's shader with these fields in its `Settings`.
    fn effect_source(settings: &str) -> String {
        format!(
            "#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput\n\
             #import nos::screen_effect::screen_colour\n\
             struct Settings {{\n{settings}\n}}\n\
             @group(0) @binding(3) var<uniform> settings: Settings;\n\
             @fragment\n\
             fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {{\n return screen_colour(in.uv);\n}}\n"
        )
    }

    #[test]
    fn post_process_materials_show_each_shaders_settings_and_keep_only_what_differs() {
        use property_menu::Action::{Paste, Reset};
        use std::cell::RefCell;
        let tape = effect_source(
            " /// Snow over the picture.\n noise: f32, // = 0.45\n tint: vec3<f32>,\n speed: f32, // = 2\n \
             centre: vec2<f32>, // = 0.5, 0.5\n glow: vec4<f32>, // colour = 1, 0.5, 0, 1",
        );
        let app = effect_shaders(&[("Shaders/Tape.wgsl", tape), ("Shaders/Bad.wgsl", "struct Settings { a: i32 }".to_owned())]);
        let shaders = vec!["Shaders/Tape.wgsl".to_owned(), "Shaders/Grey.wgsl".to_owned(), "Shaders/Bad.wgsl".to_owned()];
        let files = Files { shaders, effects: Some(app.world().resource::<EffectShaders>()), ..default() };
        let tape = ScreenEffect { shader: "Shaders/Tape.wgsl".into(), ..default() };
        let camera = SecurityCamera { effects: vec![tape], ..default() };
        let object = RefCell::new(LevelObjectData::new("Cam", Transform::default(), ObjectKind::Camera(camera)));
        let entity = Entity::from_raw(3);
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.post_process(&mut object.borrow_mut(), entity, commands);
        let effects = || match &object.borrow().kind {
            ObjectKind::Camera(camera) => camera.effects.clone(),
            _ => unreachable!(),
        };
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let frame = |clipboard: &str| panel_frame_input(&ctx, clipboard, default(), &files, draw).2;
        frame("");
        let texts: Vec<String> = frame("").into_iter().map(|(t, _)| t).collect();
        for shown in ["SCREEN EFFECTS", "Effects", "1 item", "[0]", "Tape.wgsl", "Weight", "Noise", "Speed", "Tint", "Centre", "Glow"] {
            assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
        }
        // Tint's three boxes, Centre's two (0.5 each), Glow a swatch (no boxes).
        let boxes = |value: &str| texts.iter().filter(|t| *t == value).count();
        assert_eq!((boxes("0.0"), boxes("0.5")), (3, 2), "{texts:?}");

        // A setting changed is kept; at its default again, it isn't.
        let choose = |row: &str, action, clipboard: &str| {
            property_menu::open_menu_of(&ctx, row);
            frame("");
            property_menu::choose_in_open_menu(&ctx, action);
            frame(clipboard);
        };
        choose("Noise", Paste, "0.2");
        assert_eq!(effects()[0].values, [("noise".to_owned(), 0.2)]);
        choose("Speed", Paste, "2");
        assert_eq!(effects()[0].values.len(), 1, "pasted as its default: not kept");
        choose("Noise", Reset, "");
        assert!(effects()[0].values.is_empty());

        // Vectors and colours: as many numbers as they have, kept only when changed.
        choose("Centre", Paste, "[0.25, 0.75]");
        assert_eq!(effects()[0].vectors, [("centre".to_owned(), [0.25, 0.75, 0.0, 0.0])]);
        choose("Centre", Paste, "[1, 2, 3]");
        assert_eq!(effects()[0].vectors[0].1, [0.25, 0.75, 0.0, 0.0], "three numbers aren't a vec2");
        choose("Glow", Paste, "[0.0, 0.0, 1.0, 1.0]");
        assert_eq!(effects()[0].vector("glow"), Some([0.0, 0.0, 1.0, 1.0]), "a colour as the picker shows it");
        choose("Centre", Reset, "");
        choose("Glow", Paste, "[1.0, 0.5, 0.0, 1.0]");
        assert!(effects()[0].vectors.is_empty(), "both at their defaults: {:?}", effects()[0].vectors);

        // A colour's swatch opens the colour picker; what's picked is kept.
        let glow = array_field::array_id("post_process_materials", egui::Id::new(entity)).with(("element", 0usize)).with(("setting", "glow"));
        colour_picker::open_of(&ctx, &format!("effect setting {}", glow.short_debug_format()));
        frame("");
        frame("");
        let mut pick = colour_picker::current(&ctx).expect("Glow's swatch opened the colour picker");
        pick.set_rgb([0.0, 1.0, 0.0]);
        colour_picker::store(&ctx, Some(pick));
        frame("");
        assert_eq!(effects()[0].vector("glow"), Some([0.0, 1.0, 0.0, 1.0]), "alpha kept");
        colour_picker::store(&ctx, None);
        choose("Glow", Reset, "");
        assert!(effects()[0].vectors.is_empty());
        choose("Weight", Paste, "0.25");
        assert_eq!(effects()[0].weight, 0.25);
        choose("Weight", Paste, "3");
        assert_eq!(effects()[0].weight, 1.0, "0 to 1");

        // Another shader, chosen in the picker's list: its own settings, from their defaults.
        choose("Noise", Paste, "0.3");
        let element = array_field::array_id("post_process_materials", egui::Id::new(entity)).with(("element", 0usize));
        crate::asset_picker::open_picker_of(&ctx, &format!("shader {}", element.short_debug_format()));
        frame("");
        let texts = frame("");
        let grey = texts.iter().find(|(t, _)| t == "Grey.wgsl").expect("in the list").1.center();
        click_in_panel(&ctx, &files, "", grey, draw);
        assert_eq!(effects()[0], ScreenEffect { shader: "Shaders/Grey.wgsl".into(), ..default() });
        let texts: Vec<String> = frame("").into_iter().map(|(t, _)| t).collect();
        assert!(texts.iter().any(|t| t == "Reading its settings..."), "not loaded: {texts:?}");

        // One that can't be read says why.
        choose("[0]", Paste, r#"(shader: "Shaders/Bad.wgsl", weight: 0.5)"#);
        assert_eq!(effects()[0].weight, 0.5);
        let texts: Vec<String> = frame("").into_iter().map(|(t, _)| t).collect();
        assert!(texts.iter().any(|t| t.contains("Not drawn") && t.contains("isn't f32")), "{texts:?}");

        // In a narrow Details the picker gives way: the element's dropdown,
        // the array's buttons and reset arrow stay on the panel.
        for width in [360.0, 300.0] {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0))), ..default() };
            panel_frame_input(&ctx, "", input.clone(), &files, draw);
            let texts = panel_frame_input(&ctx, "", input, &files, draw).2;
            let buttons = [icons::CARET_DOWN, icons::PLUS, icons::TRASH, icons::ARROW_COUNTER_CLOCKWISE];
            let shown: Vec<&(String, egui::Rect)> = texts.iter().filter(|(t, _)| buttons.contains(&t.as_str())).collect();
            assert!(shown.iter().filter(|(t, _)| t == icons::CARET_DOWN).count() >= 3, "fold, picker and element dropdown: {texts:?}");
            for (icon, rect) in shown {
                assert!(rect.right() <= width, "{icon:?} at {rect:?} past the panel's {width}");
            }
        }

        // Other selected cameras take the change.
        let (before, after) = (object.borrow().clone(), {
            let mut after = object.borrow().clone();
            if let ObjectKind::Camera(c) = &mut after.kind {
                c.effects[0].weight = 0.25;
            }
            after
        });
        let mut other = LevelObjectData::new("Other", Transform::default(), ObjectKind::Camera(SecurityCamera { fov: 40.0, ..default() }));
        copy_changes_to(&mut other, &before, &after, false);
        let ObjectKind::Camera(other) = &other.kind else { unreachable!() };
        assert_eq!((other.fov, other.effects.len(), other.effects[0].weight), (40.0, 1, 0.25));
    }

    #[test]
    fn a_shader_saved_with_a_mistake_says_so_over_the_settings_still_drawn() {
        use std::cell::RefCell;
        let mut app = effect_shaders(&[("Shaders/Grey.wgsl", effect_source(" /// How grey.\n amount: f32, // = 1"))]);
        // Saved again with a semicolon missing (hot reload).
        let broken = "struct Settings { amount: f32 }\n@fragment fn fragment() -> @location(0) vec4<f32> { return vec4(1.0) }";
        load_effect_shader(&mut app, "Shaders/Grey.wgsl", broken);
        let files = Files { shaders: vec!["Shaders/Grey.wgsl".to_owned()], effects: Some(app.world().resource::<EffectShaders>()), ..default() };
        let grey = ScreenEffect { shader: "Shaders/Grey.wgsl".into(), ..default() };
        let camera = SecurityCamera { effects: vec![grey], ..default() };
        let object = RefCell::new(LevelObjectData::new("Cam", Transform::default(), ObjectKind::Camera(camera)));
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.post_process(&mut object.borrow_mut(), Entity::from_raw(5), commands);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        panel_frame_input(&ctx, "", default(), &files, draw);
        let texts: Vec<String> = panel_frame_input(&ctx, "", default(), &files, draw).2.into_iter().map(|(t, _)| t).collect();
        let said = "Not compiled, the last version that worked is drawn: line 2: ";
        assert!(texts.iter().any(|t| t.contains(said)), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Amount"), "the drawn version's settings: {texts:?}");
    }

    #[test]
    fn a_post_process_volume_shows_its_materials_settings_and_box() {
        use property_menu::Action::Paste;
        use std::cell::RefCell;
        let app = effect_shaders(&[("Shaders/Grey.wgsl", effect_source(" /// How grey.\n amount: f32, // = 1"))]);
        let files = Files { shaders: vec!["Shaders/Grey.wgsl".to_owned()], effects: Some(app.world().resource::<EffectShaders>()), ..default() };
        let grey = ScreenEffect { shader: "Shaders/Grey.wgsl".into(), ..default() };
        let volume = PostProcessVolume { effects: vec![grey], ..default() };
        let object = RefCell::new(LevelObjectData::new("Post Process Volume", Transform::default(), ObjectKind::PostProcessVolume(volume)));
        let entity = Entity::from_raw(4);
        let draw = |panel: &mut Panel, commands: &mut Commands| {
            let mut object = object.borrow_mut();
            panel.post_process(&mut object, entity, commands);
            panel.post_process_volume(&mut object);
        };
        let volume = || match &object.borrow().kind {
            ObjectKind::PostProcessVolume(volume) => volume.clone(),
            _ => unreachable!(),
        };
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let frame = |clipboard: &str| panel_frame_input(&ctx, clipboard, default(), &files, draw).2;
        frame("");
        let texts: Vec<String> = frame("").into_iter().map(|(t, _)| t).collect();
        for shown in [
            "SCREEN EFFECTS", "Effects", "Grey.wgsl", "Weight", "Amount",
            "EFFECT VOLUME", "Priority", "Blend Radius", "Blend Weight", "Enabled", "Everywhere",
            "PICTURE", "Colour levels", "Dither", "Exposure", "Toe", "Shoulder", "Bloom", "Bloom threshold", "Ambient occlusion", "Occlusion radius",
            "Volumetric fog", "Fog brightness", "Fog scattering", "Fog distance",
            "BOX", "Size",
        ] {
            assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
        }
        let choose = |row: &str, clipboard: &str| {
            property_menu::open_menu_of(&ctx, row);
            frame("");
            property_menu::choose_in_open_menu(&ctx, Paste);
            frame(clipboard);
        };
        choose("Priority", "2");
        choose("Blend Radius", "3.5");
        choose("Amount", "0.4");
        let edited = volume();
        assert_eq!((edited.priority, edited.blend_radius), (2.0, 3.5));
        assert_eq!(edited.effects[0].values, [("amount".to_owned(), 0.4)]);

        // Other selected volumes take what was edited, and keep the rest.
        let before = LevelObjectData { kind: ObjectKind::PostProcessVolume(PostProcessVolume::default()), ..object.borrow().clone() };
        let after = LevelObjectData { kind: ObjectKind::PostProcessVolume(PostProcessVolume { unbound: true, ..default() }), ..before.clone() };
        let mut other = LevelObjectData::new("Other", Transform::default(), ObjectKind::PostProcessVolume(PostProcessVolume { priority: 5.0, ..default() }));
        copy_changes_to(&mut other, &before, &after, false);
        assert_eq!(other.kind, ObjectKind::PostProcessVolume(PostProcessVolume { priority: 5.0, unbound: true, ..default() }));

        // Each of the picture's settings by itself.
        let picture = |picture| LevelObjectData { kind: ObjectKind::PostProcessVolume(PostProcessVolume { picture, ..default() }), ..before.clone() };
        let glowing = PictureSettings { bloom: Some(2.0), ..default() };
        let mut other = picture(PictureSettings { exposure: Some(1.0), ..default() });
        copy_changes_to(&mut other, &before, &picture(glowing), false);
        assert_eq!(other, picture(PictureSettings { exposure: Some(1.0), ..glowing }));
        for setting in PictureSetting::ALL {
            let mut set = PictureSettings::default();
            set.set(setting, Some(setting.range().1));
            let mut other = picture(PictureSettings::default());
            copy_changes_to(&mut other, &before, &picture(set), false);
            assert_eq!(other, picture(set), "{setting:?}");
        }
        let coarse = PictureSettings { color_levels: Some(15.0), dither: Some(false), ..default() };
        let mut other = picture(PictureSettings { exposure: Some(1.0), ..default() });
        copy_changes_to(&mut other, &before, &picture(coarse), false);
        assert_eq!(other, picture(PictureSettings { exposure: Some(1.0), ..coarse }), "colour levels and dither");
    }

    /// Level Settings drawn once in a headless egui: its texts.
    fn level_settings_texts(game: &mut GameClasses, project: &ProjectSettings, playing: bool) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let (mut env, mut rules) = (NosEnvironment::default(), WorldRules::default());
        let classes = ["Hero".to_owned(), "Screen".to_owned()];
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let choices = GameChoices { project, classes: &classes, playing };
                    world_settings(ui, &mut env, &mut rules, game, &choices);
                });
            });
            texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        texts
    }

    /// Level Settings > Game, first: each class the level's own (its list) or
    /// the project's, shown greyed; drawing it changes nothing.
    #[test]
    fn level_settings_game_shows_the_levels_own_or_the_projects_classes() {
        let mut project = ProjectSettings::default();
        project.levels.player_class = "Hero".into();
        let mut game = GameClasses { hud_class: Some("Screen".into()), ..default() };
        let texts = level_settings_texts(&mut game, &project, false);
        let at = |text: &str| texts.iter().position(|t| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}"));
        assert!(at("GAME") < at("WORLD"), "{texts:?}");
        assert!(at("Rules class") < at("Player class") && at("Player class") < at("HUD class"));
        assert!(at("Hero") > at("Player class"), "the project's player class");
        assert!(at("Screen") > at("HUD class"), "the level's own");
        assert!(at("None") > at("Rules class"), "no rules class anywhere");
        assert_eq!(game, GameClasses { hud_class: Some("Screen".into()), ..default() });
        // While playing it's greyed, as it was when play started.
        let texts = level_settings_texts(&mut game, &project, true);
        assert!(texts.iter().any(|t| t == "Chosen when Play starts."), "{texts:?}");
    }

    #[test]
    fn every_picture_setting_has_a_row() {
        let rows: Vec<PictureSetting> = PICTURE_ROWS.iter().chain(&FOG_ROWS).map(|row| row.setting).collect();
        assert_eq!(rows, PictureSetting::ALL);
    }

    /// Level Settings has no picture (Unreal 5's World Settings has none): it's
    /// in Effect Volumes, where it says.
    #[test]
    fn level_settings_has_no_picture() {
        let texts = level_settings_texts(&mut GameClasses::default(), &ProjectSettings::default(), false);
        for gone in ["PICTURE", "VOLUMETRIC FOG", "Colour levels", "Dither", "Exposure", "Volumetric fog"] {
            assert!(!texts.iter().any(|t| t == gone), "{gone} in {texts:?}");
        }
        assert!(texts.iter().any(|t| t.contains("is in Effect Volumes")), "{texts:?}");
        for row in WORLD_ROWS {
            assert!(texts.iter().any(|t| t == row), "{row} is a row of Level Settings: {texts:?}");
        }
    }

    #[test]
    fn a_lights_fog_glow_has_a_row_and_goes_over_to_other_lights() {
        let bright = |glow: f32| {
            let mut lamp = lamp("Lamp", 1.0, 5.0);
            let ObjectKind::PointLight { fog_glow, .. } = &mut lamp.kind else { unreachable!() };
            *fog_glow = glow;
            lamp
        };
        let (color, mode) = ([1.0; 3], LightMobility::Dynamic);
        let kind = ObjectKind::SpotLight { color, intensity: 3.0, range: 9.0, angle: 20.0, mode, shadows: true, fog_glow: 1.0, fades_evenly: false, fade_curve: nos_engine::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: nos_engine::render::SPOT_SHADOW_OFFSET, shadow_offset_on_slopes: nos_engine::render::SPOT_SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: nos_engine::render::WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
        let mut spot = LevelObjectData::new("Spot", Transform::IDENTITY, kind);
        copy_changes_to(&mut spot, &bright(1.0), &bright(4.0), false);
        assert!(matches!(spot.kind, ObjectKind::SpotLight { fog_glow: 4.0, intensity: 3.0, .. }), "{:?}", spot.kind);

        use std::cell::RefCell;
        let object = RefCell::new(bright(4.0));
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let draw = |panel: &mut Panel, _: &mut Commands| panel.light(&mut object.borrow_mut());
        let frame = || panel_frame_input(&ctx, "0.5", default(), &default(), draw).2;
        frame();
        assert!(frame().iter().any(|(text, _)| text == "Fog glow"));
        property_menu::open_menu_of(&ctx, "Fog glow");
        frame();
        property_menu::choose_in_open_menu(&ctx, property_menu::Action::Paste);
        frame();
        assert_eq!(*object.borrow(), bright(0.5));
    }

    #[test]
    fn a_lights_warmth_has_rows_and_goes_over_to_other_lights() {
        let warm = |on: bool, kelvin: f32| {
            let mut lamp = lamp("Lamp", 1.0, 5.0);
            let ObjectKind::PointLight { warmth, colour_from_warmth, .. } = &mut lamp.kind else { unreachable!() };
            (*warmth, *colour_from_warmth) = (kelvin, on);
            lamp
        };
        assert_eq!(warm(false, WHITE_WARMTH), lamp("Lamp", 1.0, 5.0), "white and off, as a new light");
        let (color, mode) = ([1.0; 3], LightMobility::Dynamic);
        let kind = ObjectKind::SpotLight { color, intensity: 3.0, range: 9.0, angle: 20.0, mode, shadows: true, fog_glow: 1.0, fades_evenly: false, fade_curve: nos_engine::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: nos_engine::render::SPOT_SHADOW_OFFSET, shadow_offset_on_slopes: nos_engine::render::SPOT_SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
        let mut spot = LevelObjectData::new("Spot", Transform::IDENTITY, kind);
        copy_changes_to(&mut spot, &warm(false, WHITE_WARMTH), &warm(true, 2700.0), false);
        assert!(matches!(spot.kind, ObjectKind::SpotLight { warmth: 2700.0, colour_from_warmth: true, intensity: 3.0, .. }), "{:?}", spot.kind);

        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        for on in [false, true] {
            let object = RefCell::new(warm(on, 2700.0));
            let draw = |panel: &mut Panel, _: &mut Commands| panel.light(&mut object.borrow_mut());
            let frame = || panel_frame_input(&ctx, "1900", default(), &default(), draw).2;
            frame();
            let rows = frame();
            for name in ["Colour from warmth", "Warmth"] {
                assert!(rows.iter().any(|(text, _)| text == name), "{name}, greyed out or not");
            }
            property_menu::open_menu_of(&ctx, "Warmth");
            frame();
            property_menu::choose_in_open_menu(&ctx, property_menu::Action::Paste);
            frame();
            assert_eq!(*object.borrow(), warm(on, 1900.0), "pasted");
        }
    }

    #[test]
    fn how_a_light_fades_and_shines_has_rows_greyed_where_they_do_nothing() {
        use std::cell::RefCell;
        let set = |light: &mut LevelObjectData, (evenly, baked): (bool, bool), [curve, shines, bounces]: [f32; 3]| {
            let (ObjectKind::PointLight { mode, fades_evenly, fade_curve, shine, bounce, .. }
            | ObjectKind::SpotLight { mode, fades_evenly, fade_curve, shine, bounce, .. }) = &mut light.kind
            else {
                unreachable!()
            };
            *mode = if baked { LightMobility::Baked } else { LightMobility::Dynamic };
            (*fades_evenly, *fade_curve, *shine, *bounce) = (evenly, curve, shines, bounces);
        };
        let point = lamp("Lamp", 1.0, 5.0);
        let (color, mode) = ([1.0; 3], LightMobility::Dynamic);
        let kind = ObjectKind::SpotLight { color, intensity: 3.0, range: 9.0, angle: 20.0, mode, shadows: true, fog_glow: 1.0, fades_evenly: false, fade_curve: FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: nos_engine::render::SPOT_SHADOW_OFFSET, shadow_offset_on_slopes: nos_engine::render::SPOT_SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
        let spot = LevelObjectData::new("Spot", Transform::IDENTITY, kind);
        let mut after = point.clone();
        set(&mut after, (false, true), [8.0, 0.5, 3.0]);
        let mut other = spot.clone();
        copy_changes_to(&mut other, &point, &after, false);
        let mut wanted = spot.clone();
        set(&mut wanted, (false, false), [8.0, 0.5, 3.0]);
        assert_eq!(other, wanted, "over to the other lights selected");

        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        use LightingMethod::{PerPixel, PerVertex};
        for lighting in [PerVertex, PerPixel] {
            let files = Files { lighting, ..default() };
            let object = RefCell::new(point.clone());
            let draw = |panel: &mut Panel, _: &mut Commands| panel.light(&mut object.borrow_mut());
            let frame = || panel_frame_input(&ctx, "1.5", default(), &files, draw).2;
            frame();
            for name in ["Fade curve", "Shine", "Bounce"] {
                assert!(frame().iter().any(|(text, _)| text == name), "{name}, greyed out or not");
                property_menu::open_menu_of(&ctx, name);
                frame();
                property_menu::choose_in_open_menu(&ctx, property_menu::Action::Paste);
                frame();
            }
            let mut wanted = point.clone();
            set(&mut wanted, (false, true), [1.5; 3]);
            assert_eq!(*object.borrow(), wanted, "{lighting:?}: pasted");
        }

        let (baked, dynamic, both) = (LightMobility::Baked, LightMobility::Dynamic, LightMobility::Both);
        for (lighting, is_point, mode, evenly, used) in [
            (PerVertex, true, baked, false, [true, false, true]),
            (PerVertex, false, both, false, [true, false, true]),
            (PerVertex, true, dynamic, true, [true, false, false]),
            (PerPixel, true, baked, false, [false, true, true]),
            (PerPixel, true, dynamic, true, [true, true, true]),
            (PerPixel, false, baked, true, [true, true, false]),
        ] {
            assert_eq!(light_settings_used(lighting, is_point, mode, evenly), used, "{lighting:?}, {is_point}, {mode:?}, {evenly}");
        }
    }

    #[test]
    fn a_lights_shadow_settings_have_rows_greyed_where_they_do_nothing() {
        use std::cell::RefCell;
        let set = |light: &mut LevelObjectData, (size, offset, on_slopes, in_fog): (f32, f32, f32, bool)| {
            let (ObjectKind::PointLight { bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, .. }
            | ObjectKind::SpotLight { bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, .. }) = &mut light.kind
            else {
                unreachable!()
            };
            (*bulb_size, *shadow_offset, *shadow_offset_on_slopes, *shadows_in_fog) = (size, offset, on_slopes, in_fog);
        };
        let point = lamp("Lamp", 1.0, 5.0);
        let (color, mode) = ([1.0; 3], LightMobility::Dynamic);
        let kind = ObjectKind::SpotLight { color, intensity: 3.0, range: 9.0, angle: 20.0, mode, shadows: true, fog_glow: 1.0, fades_evenly: false, fade_curve: FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: SPOT_SHADOW_OFFSET, shadow_offset_on_slopes: SPOT_SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
        let spot = LevelObjectData::new("Spot", Transform::IDENTITY, kind);
        let mut after = point.clone();
        set(&mut after, (0.2, 0.1, 3.0, false));
        let (mut other, mut wanted) = (spot.clone(), spot.clone());
        copy_changes_to(&mut other, &point, &after, false);
        set(&mut wanted, (0.2, 0.1, 3.0, false));
        assert_eq!(other, wanted, "over to the other lights selected");
        // Only what changed: a spot light keeps its own usual offsets.
        set(&mut after, (0.2, SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES, true));
        let mut other = spot.clone();
        copy_changes_to(&mut other, &point, &after, false);
        set(&mut wanted, (0.2, SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES, true));
        assert_eq!(other, wanted);

        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(point.clone());
        let draw = |panel: &mut Panel, _: &mut Commands| panel.light(&mut object.borrow_mut());
        let texts = || panel_frame_input(&ctx, "", default(), &default(), draw).2;
        let shown = |name: &str| texts().iter().any(|(text, at)| text == name && at.top() > 0.0);
        texts();
        assert!(shown("Bulb size") && shown("Shadows in fog") && shown("Advanced"));
        assert!(!shown("Shadow offset"), "folded away");
        // Folded, Copy All and Paste All take them along.
        let copied = on_section(&ctx, "Point / tube light", property_menu::Action::CopyAll, "", draw).concat();
        assert!(copied.contains("Shadow offset=0.04") && copied.contains("Shadow offset on slopes=1"), "{copied}");
        on_section(&ctx, "Point / tube light", property_menu::Action::PasteAll, "Bulb size=0.2\nShadow offset=0.1\nShadow offset on slopes=3.0\nShadows in fog=false", draw);
        set(&mut after, (0.2, 0.1, 3.0, false));
        assert_eq!(*object.borrow(), after, "pasted");
        // Opened with a click, or by what's searched for.
        let found = |find: &str| {
            let (world, mut queue) = (World::new(), CommandQueue::default());
            let (files, _commands) = (Files::default(), Commands::new(&mut queue, &world));
            let ctx = egui::Context::default();
            ctx.set_fonts(theme::fonts());
            let mut output = None;
            for _ in 0..2 {
                output = Some(ctx.run(default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        Panel { ui, find: find.to_owned(), files: &files, shown: 0, pass: Pass::Sections }.light(&mut object.borrow_mut());
                    });
                }));
            }
            let is_it = |shape: &egui::epaint::ClippedShape| matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == "Shadow offset" && t.pos.y > 0.0);
            output.unwrap().shapes.iter().any(is_it)
        };
        assert!(found("shadow offset") && found("slopes") && !found("warmth"));
        // A search leaves it as it was.
        let searching = |panel: &mut Panel, _: &mut Commands| {
            panel.find = "slopes".to_owned();
            panel.light(&mut object.borrow_mut());
        };
        let there = (0..2).map(|_| panel_frame_input(&ctx, "", default(), &default(), searching).2).next_back().unwrap();
        assert!(there.iter().any(|(text, at)| text == "Shadow offset on slopes" && at.top() > 0.0));
        texts();
        assert!(shown("Advanced") && !shown("Shadow offset on slopes"), "folded again");
        let at = texts().iter().find(|(text, _)| text == "Advanced").unwrap().1.center();
        click_in_panel(&ctx, &default(), "", at, draw);
        std::thread::sleep(std::time::Duration::from_millis(1));
        assert!((0..30).any(|_| shown("Shadow offset on slopes")), "opened");

        let files = |lighting, real_time_shadows, volumetric_fog| Files { lighting, real_time_shadows, volumetric_fog, ..default() };
        let (vertex, pixel) = (LightingMethod::PerVertex, LightingMethod::PerPixel);
        for (files, shadows, glow, used) in [
            (files(vertex, true, true), true, 1.0, [false; 3]),
            (files(pixel, true, true), true, 1.0, [true; 3]),
            (files(pixel, true, false), true, 1.0, [true, true, false]),
            (files(pixel, true, true), true, 0.0, [true, true, false]),
            (files(pixel, true, true), false, 1.0, [true, false, false]),
            (files(pixel, false, true), true, 1.0, [true, false, false]),
        ] {
            let now = ShadowSettingsUsed::new(&files, shadows, glow);
            assert_eq!([now.bulb_size, now.offsets, now.in_fog], used, "{:?}, {shadows}, {glow}", files.lighting);
        }

        // Fog in an Effect Volume that's on.
        let mut world = World::new();
        world.insert_resource(NosEnvironment::default());
        assert!(!has_volumetric_fog(&mut world));
        let mut volume = PostProcessVolume::default();
        volume.picture.volumetric_fog = Some(0.1);
        let volume = world.spawn(LevelObject(ObjectKind::PostProcessVolume(volume))).id();
        assert!(has_volumetric_fog(&mut world));
        if let ObjectKind::PostProcessVolume(volume) = &mut world.get_mut::<LevelObject>(volume).unwrap().0 {
            volume.enabled = false;
        }
        assert!(!has_volumetric_fog(&mut world));
    }

    #[test]
    fn how_bright_things_glow_and_how_lights_fade_have_rows_and_go_over_to_others() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let glowing = |glow: bool, brightness: f32| {
            let mut cube = cube();
            let ObjectKind::Primitive { glow: g, glow_brightness, .. } = &mut cube.kind else { unreachable!() };
            (*g, *glow_brightness) = (glow, brightness);
            cube
        };
        let model = LevelObjectData::new("Sign", default(), ObjectKind::Model { path: "a.glb".into(), animated: false, autoplay: None });
        // A model may have glowing parts of its own.
        for (object, has) in [(glowing(false, 1.0), false), (glowing(true, 1.0), true), (model.clone(), true)] {
            let object = RefCell::new(object);
            let draw = |panel: &mut Panel, commands: &mut Commands| panel.material(&mut object.borrow_mut(), commands);
            panel_frame_input(&ctx, "", default(), &default(), draw);
            let rows = panel_frame_input(&ctx, "", default(), &default(), draw).2;
            assert_eq!(rows.iter().any(|(text, _)| text == "Glow brightness"), has);
        }
        let mut other = glowing(true, 1.0);
        copy_changes_to(&mut other, &glowing(true, 2.0), &glowing(true, 5.0), false);
        assert_eq!(other, glowing(true, 5.0));
        let mut brighter = model.clone();
        brighter.look.glow_brightness = 3.0;
        let mut other = model.clone();
        copy_changes_to(&mut other, &model, &brighter, false);
        assert_eq!(other, brighter);

        let mut even = lamp("Lamp", 1.0, 5.0);
        let ObjectKind::PointLight { fades_evenly, .. } = &mut even.kind else { unreachable!() };
        *fades_evenly = true;
        let mut other = lamp("Lamp", 1.0, 5.0);
        copy_changes_to(&mut other, &lamp("Lamp", 1.0, 5.0), &even, false);
        assert_eq!(other, even);
        let object = RefCell::new(even);
        let draw = |panel: &mut Panel, _: &mut Commands| panel.light(&mut object.borrow_mut());
        panel_frame_input(&ctx, "", default(), &default(), draw);
        assert!(panel_frame_input(&ctx, "", default(), &default(), draw).2.iter().any(|(text, _)| text == "Fades evenly"));
    }

    #[test]
    fn texture_layers_have_rows_say_whats_wrong_and_go_over_to_others() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let ground = LevelObjectData::new("Ground", default(), ObjectKind::Model { path: "a.glb".into(), animated: false, autoplay: None });
        let mut painted = ground.clone();
        painted.look.layers.green = TextureLayer { texture: Some("dirt.png".into()), tiling: [3.0, 4.0] };
        painted.look.layers.mask = Some("paths.png".into());
        let problem = TextureLayersProblem("nothing painted".into());
        for (object, problem, has) in [(ground.clone(), None, false), (painted.clone(), Some(&problem), true), (lamp("Lamp", 1.0, 5.0), None, false)] {
            let light = !matches!(object.kind, ObjectKind::Model { .. });
            let object = RefCell::new(object);
            let draw = |panel: &mut Panel, commands: &mut Commands| panel.texture_layers(&mut object.borrow_mut(), problem, commands);
            panel_frame_input(&ctx, "", default(), &default(), draw);
            let rows = panel_frame_input(&ctx, "", default(), &default(), draw).2;
            let shows = |row: &str| rows.iter().any(|(text, _)| text.contains(row));
            assert_eq!((shows("Painted green"), shows("Mask")), (!light, !light));
            assert_eq!((shows("Green tiling"), shows("nothing painted")), (has, has), "{rows:?}");
            assert!(!shows("Red tiling"), "only for a layer with a texture");
        }
        // Only what was edited.
        let mut other = ground.clone();
        other.look.layers.red.texture = Some("moss.png".into());
        let mut wanted = painted.clone();
        wanted.look.layers.red.texture = Some("moss.png".into());
        copy_changes_to(&mut other, &ground, &painted, false);
        assert_eq!(other, wanted);
    }

    #[test]
    fn copies_have_a_section_for_each_mesh_and_go_over_to_others() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let meadow = LevelObjectData::new("Meadow", default(), ObjectKind::Model { path: "a.glb".into(), animated: false, autoplay: None });
        let kind = |mesh: &str, count, cut_out| nos_engine::copies::CopyKind { mesh: mesh.into(), count, cut_out };
        let found = ModelCopies(vec![kind("Grass", 6000, true), kind("Pine", 70, false)]);
        let mut thin = meadow.clone();
        thin.copies = vec![CopySettings { mesh: "Grass".into(), hide: Some(HideDistance { from: 10.0, gone: 20.0 }), ..default() }];
        let mut apart = meadow.clone();
        apart.copies = ["Grass", "Pine"].map(|mesh| CopySettings { mesh: mesh.into(), together: false, ..default() }).into();
        // Set to what's the default today, in an order of their own (by hand, or the
        // file's material was another then).
        let mut as_usual = meadow.clone();
        as_usual.copies = [("Pine", true), ("Grass", false)].map(|(mesh, solid)| CopySettings { mesh: mesh.into(), solid: Some(solid), ..default() }).into();
        for (object, found, [grass, solid, distances]) in [
            (meadow.clone(), None, [false; 3]),
            (meadow.clone(), Some(&found), [true, true, false]),
            (thin.clone(), Some(&found), [true; 3]),
            (apart, Some(&found), [true, false, false]),
            (as_usual.clone(), Some(&found), [true, true, false]),
        ] {
            let was = object.clone();
            let object = RefCell::new(object);
            let draw = |panel: &mut Panel, _: &mut Commands| panel.copies(&mut object.borrow_mut(), found, None);
            panel_frame_input(&ctx, "", default(), &default(), draw);
            let rows = panel_frame_input(&ctx, "", default(), &default(), draw).2;
            let shows = |row: &str| rows.iter().any(|(text, _)| text.contains(row));
            let has_grass = shows("COPIES OF GRASS") && shows("6000 in") && shows("COPIES OF PINE") && shows("Draw together");
            assert_eq!((has_grass, shows("Solid"), shows("None beyond")), (grass, solid, distances), "{rows:?}");
            assert_eq!(*object.borrow(), was, "only looked at: nothing is set");
        }
        // Solid is written when it's clicked, and gone when it's back to the default.
        let object = RefCell::new(meadow.clone());
        let draw = |panel: &mut Panel, _: &mut Commands| panel.copies(&mut object.borrow_mut(), Some(&found), None);
        panel_frame_input(&ctx, "", default(), &default(), draw);
        let rows = panel_frame_input(&ctx, "", default(), &default(), draw).2;
        let named = |name: &str| rows.iter().filter(|(text, _)| text == name).map(|(_, rect)| *rect).collect::<Vec<_>>();
        let labels = ["Thin out far away", "Leaves of their own", "Sway of their own"];
        let widest = rows.iter().filter(|(text, _)| labels.contains(&text.as_str())).map(|(_, rect)| rect.right()).fold(0.0, f32::max);
        let solid_of_grass = egui::pos2(widest + 16.0, named("Solid")[0].center().y);
        for set in [Some(true), None] {
            click_in_panel(&ctx, &default(), "", solid_of_grass, draw);
            let now = set.map(|on| CopySettings { mesh: "Grass".into(), solid: Some(on), ..default() });
            assert_eq!(object.borrow().copies, Vec::from_iter(now));
        }
        // Only what was edited, of that mesh.
        let pine = CopySettings { mesh: "Pine".into(), solid: Some(false), ..default() };
        let mut other = meadow.clone();
        other.copies = vec![CopySettings { mesh: "Grass".into(), casts_shadow: false, ..default() }, pine.clone()];
        copy_changes_to(&mut other, &meadow, &thin, false);
        assert_eq!(other.copies, [CopySettings { casts_shadow: false, ..thin.copies[0].clone() }, pine]);
        let mut far = meadow.clone();
        far.hide_beyond = Some(50.0);
        copy_changes_to(&mut other, &meadow, &far, false);
        assert_eq!(other.hide_beyond, Some(50.0));

        // The two distances stay in order, the edited one leading.
        let hide = |from, gone| HideDistance { from, gone };
        for (was, edited, kept) in [
            (hide(10.0, 20.0), hide(25.0, 20.0), hide(25.0, 25.0)),
            (hide(10.0, 20.0), hide(10.0, 5.0), hide(5.0, 5.0)),
            (hide(10.0, 20.0), hide(12.0, 20.0), hide(12.0, 20.0)),
            (hide(30.0, 20.0), hide(30.0, 20.0), hide(30.0, 20.0)),
        ] {
            let mut now = edited;
            keep_in_order(&mut now, was);
            assert_eq!(now, kept);
        }
    }

    #[test]
    fn how_things_sway_has_rows_and_goes_over_to_others() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let with = |sway: Sway| LevelObjectData { look: Look { sway, ..default() }, ..cube() };
        let on = Sway { distance: 0.2, speed: 1.5, painted: true };
        let problem = SwayProblem(vec![None, Some("Grass".into())]);
        // Nothing but how far until it sways, and what's wrong only then.
        for (object, kinds, swings, red) in [(cube(), None, false, false), (with(on), None, true, false), (with(on), Some(&problem), true, true)] {
            let object = RefCell::new(object);
            let was = object.borrow().clone();
            let draw = |panel: &mut Panel, _: &mut Commands| panel.sway(&mut object.borrow_mut(), kinds);
            panel_frame_input(&ctx, "", default(), &default(), draw);
            let rows = panel_frame_input(&ctx, "", default(), &default(), draw).2;
            let shows = |row: &str| rows.iter().any(|(text, _)| text.contains(row));
            assert_eq!((shows("Sways"), shows("Swings"), shows("As painted"), shows("Doesn't sway")), (true, swings, swings, red), "{rows:?}");
            assert_eq!(*object.borrow(), was, "only looked at: nothing is set");
        }
        let lamp = RefCell::new(lamp("Lamp", 1.0, 5.0));
        let draw = |panel: &mut Panel, _: &mut Commands| panel.sway(&mut lamp.borrow_mut(), None);
        assert!(!panel_frame_input(&ctx, "", default(), &default(), draw).2.iter().any(|(text, _)| text == "Sways"), "a light has nothing to sway");

        // Only what was edited.
        let mut other = with(Sway { distance: 0.5, speed: 3.0, painted: false });
        copy_changes_to(&mut other, &with(on), &with(Sway { distance: 0.7, ..on }), false);
        assert_eq!(other.look.sway, Sway { distance: 0.7, speed: 3.0, painted: false });
        let meadow = |sway: Option<Sway>| LevelObjectData {
            copies: Vec::from_iter(sway.map(|sway| CopySettings { mesh: "Grass".into(), sway: Some(sway), ..default() })),
            ..LevelObjectData::new("Meadow", default(), ObjectKind::Model { path: "a.glb".into(), animated: false, autoplay: None })
        };
        let mut other = meadow(None);
        copy_changes_to(&mut other, &meadow(None), &meadow(Some(on)), false);
        assert_eq!(other, meadow(Some(on)));
        let mut other = meadow(Some(Sway { distance: 0.5, ..on }));
        copy_changes_to(&mut other, &meadow(Some(on)), &meadow(Some(Sway { speed: 2.0, ..on })), false);
        assert_eq!(other, meadow(Some(Sway { distance: 0.5, speed: 2.0, ..on })));
        copy_changes_to(&mut other, &meadow(Some(on)), &meadow(None), false);
        assert_eq!(other, meadow(None));
    }

    #[test]
    fn how_leaves_are_shown_has_rows_and_goes_over_to_others() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let with = |leaves: Leaves| LevelObjectData { look: Look { leaves, ..default() }, ..cube() };
        let crown = Leaves { lit_as: LitAs::Crown, both_sides: true, full_far_away: false };
        for (object, rows) in [(cube(), true), (lamp("Lamp", 1.0, 5.0), false)] {
            let object = RefCell::new(object);
            let was = object.borrow().clone();
            let draw = |panel: &mut Panel, _: &mut Commands| panel.leaves(&mut object.borrow_mut());
            panel_frame_input(&ctx, "", default(), &default(), draw);
            let shown = panel_frame_input(&ctx, "", default(), &default(), draw).2;
            for row in ["Lit as", "Itself", "Show both sides", "Stay full far away"] {
                assert_eq!(shown.iter().any(|(text, _)| text == row), rows, "{row}: {shown:?}");
            }
            assert_eq!(*object.borrow(), was, "only looked at: nothing is set");
        }
        let mut other = with(Leaves { full_far_away: true, ..default() });
        copy_changes_to(&mut other, &cube(), &with(crown), false);
        assert_eq!(other.look.leaves, Leaves { full_far_away: true, ..crown }, "only what was edited");

        // Copies': ticked they start as the object's, and go over to others.
        let meadow = |leaves: Option<Leaves>| LevelObjectData {
            copies: Vec::from_iter(leaves.map(|leaves| CopySettings { mesh: "Grass".into(), leaves: Some(leaves), ..default() })),
            look: Look { leaves: crown, ..default() },
            ..LevelObjectData::new("Meadow", default(), ObjectKind::Model { path: "a.glb".into(), animated: false, autoplay: None })
        };
        let object = RefCell::new(meadow(None));
        let found = ModelCopies(vec![nos_engine::copies::CopyKind { mesh: "Grass".into(), count: 6000, cut_out: true }]);
        let draw = |panel: &mut Panel, _: &mut Commands| panel.copies(&mut object.borrow_mut(), Some(&found), None);
        panel_frame_input(&ctx, "", default(), &default(), draw);
        let rows = panel_frame_input(&ctx, "", default(), &default(), draw).2;
        let row = |name: &str| rows.iter().find(|(text, _)| text == name).map(|(_, rect)| *rect).unwrap();
        let widest = rows.iter().filter(|(text, _)| ["Thin out far away", "Leaves of their own"].contains(&text.as_str())).fold(0.0, |w: f32, (_, r)| w.max(r.right()));
        click_in_panel(&ctx, &default(), "", egui::pos2(widest + 16.0, row("Leaves of their own").center().y), draw);
        assert_eq!(*object.borrow(), meadow(Some(crown)));
        let ground = Leaves { lit_as: LitAs::Ground, ..crown };
        let mut other = meadow(Some(Leaves::default()));
        copy_changes_to(&mut other, &meadow(Some(crown)), &meadow(Some(ground)), false);
        assert_eq!(other.copies, meadow(Some(Leaves { lit_as: LitAs::Ground, ..default() })).copies);
        copy_changes_to(&mut other, &meadow(Some(crown)), &meadow(None), false);
        assert!(other.copies.is_empty());
    }

    /// Copies get a sway of their own when its box is ticked, and lose it again.
    #[test]
    fn copies_sway_of_their_own_is_ticked() {
        use std::cell::RefCell;
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(LevelObjectData::new("Meadow", default(), ObjectKind::Model { path: "a.glb".into(), animated: false, autoplay: None }));
        let found = ModelCopies(vec![nos_engine::copies::CopyKind { mesh: "Grass".into(), count: 6000, cut_out: true }]);
        let problem = SwayProblem(vec![Some("Grass".into())]);
        let draw = |panel: &mut Panel, _: &mut Commands| panel.copies(&mut object.borrow_mut(), Some(&found), Some(&problem));
        panel_frame_input(&ctx, "", default(), &default(), draw);
        for set in [Some(Sway { distance: 0.1, ..default() }), None] {
            let rows = panel_frame_input(&ctx, "", default(), &default(), draw).2;
            let row = |name: &str| rows.iter().find(|(text, _)| text == name).map(|(_, rect)| *rect);
            assert_eq!(rows.iter().any(|(text, _)| text.contains("Doesn't sway")), set.is_none());
            let widest = row("Leaves of their own").unwrap().right();
            click_in_panel(&ctx, &default(), "", egui::pos2(widest + 16.0, row("Sway of their own").unwrap().center().y), draw);
            let sway = object.borrow().copies.first().and_then(|copies| copies.sway);
            assert_eq!(sway, set);
        }
        assert!(object.borrow().copies.is_empty(), "nothing left to save");
    }

    #[test]
    fn others_only_take_over_what_was_edited() {
        let (before, mut after) = (lamp("A", 1.0, 5.0), lamp("A", 2.0, 5.0));
        after.transform.translation[1] = 3.0;
        after.transform.scale[1] = 2.0;
        let mut other = lamp("B", 7.0, 9.0);
        other.transform.scale = [4.0; 3];
        copy_changes_to(&mut other, &before, &after, false);
        let mut expected = lamp("B", 2.0, 9.0);
        expected.transform.translation = [1.0, 3.0, 0.0];
        expected.transform.scale = [4.0, 2.0, 4.0];
        assert_eq!(other, expected);
        // A cube only moves along.
        let mut other = cube();
        copy_changes_to(&mut other, &before, &after, false);
        assert_eq!(other.transform.translation, [5.0, 4.0, 0.0]);
        assert_eq!(other.kind, cube().kind);
    }

    #[test]
    fn models_of_others_take_the_new_file() {
        let model = |path: &str, autoplay: Option<&str>| ObjectKind::Model { path: path.into(), animated: true, autoplay: autoplay.map(Into::into) };
        let before = LevelObjectData::new("A", Transform::default(), model("a.glb", Some("Walk")));
        let mut after = before.clone();
        after.kind = model("b.glb", None);
        let mut other = LevelObjectData::new("C", Transform::default(), model("c.glb", Some("Run")));
        copy_changes_to(&mut other, &before, &after, false);
        assert_eq!(other.kind, model("b.glb", None), "the file, and no clip of the old one");
        // Another setting edited: its own file stays.
        let mut other = LevelObjectData::new("C", Transform::default(), model("c.glb", Some("Run")));
        let mut moved = before.clone();
        moved.transform.translation[0] = 1.0;
        copy_changes_to(&mut other, &before, &moved, false);
        assert_eq!(other.kind, model("c.glb", Some("Run")));
    }

    #[test]
    fn tags_of_others() {
        let tags = |list: &[&str]| list.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let before = LevelObjectData { tags: tags(&["Door", "Old"]), ..cube() };
        let after = LevelObjectData { tags: tags(&["Door", "Locked"]), ..cube() };
        // Keeps its own, loses the one taken off, gets the one added.
        for (other, expected) in [
            (tags(&["Old", "Pickup"]), tags(&["Pickup", "Locked"])),
            (tags(&["Locked"]), tags(&["Locked"])),
            (tags(&[]), tags(&["Locked"])),
        ] {
            let mut other = LevelObjectData { tags: other, ..lamp("B", 1.0, 1.0) };
            copy_changes_to(&mut other, &before, &after, false);
            assert_eq!(other.tags, expected);
        }
        // The same tags as the main one: its array as it is now (an element moved,
        // duplicated, an empty one added); others only get the one added.
        let after = LevelObjectData { tags: tags(&["Old", "Door", "Door", ""]), ..cube() };
        let mut same = LevelObjectData { tags: tags(&["Door", "Old"]), ..lamp("B", 1.0, 1.0) };
        copy_changes_to(&mut same, &before, &after, false);
        assert_eq!(same.tags, after.tags);
        let mut own = LevelObjectData { tags: tags(&["Pickup"]), ..lamp("B", 1.0, 1.0) };
        copy_changes_to(&mut own, &before, &after, false);
        assert_eq!(own.tags, tags(&["Pickup", ""]));
    }

    #[test]
    fn physics_of_others() {
        let mut after = cube();
        after.physics = Some(PhysicsProp::default());
        let (mut other, mut light) = (cube().with_static(), lamp("A", 1.0, 1.0));
        copy_changes_to(&mut other, &cube(), &after, false);
        copy_changes_to(&mut light, &cube(), &after, false);
        assert!(other.physics.is_some() && !other.static_geometry);
        assert!(light.physics.is_none());

        let before = after.clone();
        after.physics.as_mut().unwrap().friction = 0.1;
        other.physics.as_mut().unwrap().mass = 99.0;
        copy_changes_to(&mut other, &before, &after, false);
        let expected = PhysicsProp { mass: 99.0, friction: 0.1, ..default() };
        assert_eq!(other.physics, Some(expected));
        // One without physics doesn't get it from a change of friction.
        let mut other = cube();
        copy_changes_to(&mut other, &before, &after, false);
        assert_eq!(other.physics, None);
    }

    #[test]
    fn classes_of_others() {
        let door = |fields: &[(&str, &str)]| {
            let mut door = ActorData::new("Door");
            fields.iter().for_each(|(name, value)| door.set(name, value).unwrap());
            door
        };
        let (before, after) = (door(&[("speed", "1")]), door(&[("speed", "2")]));
        let edit = |old: Option<&ActorData>| actor_changes(old, Some(&before), Some(&after));
        // The other door stays locked, and a switch stays a switch.
        let expected = door(&[("locked", "true"), ("speed", "2")]);
        assert_eq!(edit(Some(&door(&[("locked", "true")]))), Some(expected));
        let switch = ActorData::new("Switch");
        assert_eq!(edit(Some(&switch)), Some(switch.clone()));
        assert_eq!(edit(None), None);
        // Choosing or removing a class does it to all.
        assert_eq!(actor_changes(None, None, Some(&after)), Some(after.clone()));
        assert_eq!(actor_changes(Some(&switch), Some(&before), None), None);
    }
}
