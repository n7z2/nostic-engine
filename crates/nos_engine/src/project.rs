//! The game's own settings, the same for every player: `project.ron` beside its
//! `assets/` folder (Unreal: Project Settings, kept in `Config/Default*.ini`).
//!
//! The editor's Project Settings window (Edit > Project Settings) shows them and
//! saves the file at each change ([`ProjectSettings::save`]); it can also be
//! written by hand. A missing file, or a missing line in it, means the default.
//!
//! The folder `project.ron` is in is the project, as Unreal's is its `.uproject`
//! file's: the engine's own editor and game exes open one with `--project folder`
//! ([`open_project_in_args`]), so a game's folder holds its settings, `assets/`,
//! C++ and `Binaries/`, and nothing of the engine's.

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{level::EnvironmentData, material::MaterialQuality, render::{lighting::{LightingMethod, ShadowQuality}, picture::EffectQuality}, settings::WindowMode};
pub use crate::collision::ProjectCollision;

/// The project file's name, in the folder that holds `assets/`.
pub const PROJECT_FILE: &str = "project.ron";

/// The command line's flag for the project to open, its folder (or its
/// `project.ron`) after it. Unreal: `UnrealEditor.exe Game.uproject`.
pub const PROJECT_FLAG: &str = "--project";

/// The project this program has open: one, from its start to its end, as
/// everything read from it (settings, assets, C++) is.
static OPENED: OnceLock<PathBuf> = OnceLock::new();

/// The folder of the project [`open_project`] opened; none if it opened none (a
/// finished game beside its exe, a crate run with its own `assets/`).
pub fn opened_project() -> Option<&'static Path> {
    OPENED.get().map(PathBuf::as_path)
}

/// The running game's folder: where its `project.ron`, `assets/`, C++ and
/// `Binaries/` are. Unreal: `FPaths::ProjectDir`.
pub fn project_dir() -> PathBuf {
    let assets = crate::asset_root();
    assets.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The project at `path` (its folder, or its `project.ron`), whole, from where
/// the program was started; why it can't be opened, in words: it isn't there,
/// has no `project.ron`, or one that can't be read (opened anyway, its settings
/// would be the defaults, and be saved over it).
pub fn find_project(path: &Path) -> Result<PathBuf, String> {
    let whole = std::path::absolute(path).map_err(|e| format!("\"{}\" isn't a folder: {e}", path.display()))?;
    let names_file = whole.file_name().is_some_and(|name| name == PROJECT_FILE) && !whole.is_dir();
    let folder = if names_file { whole.parent().map(Path::to_path_buf).unwrap_or_default() } else { whole };
    if !folder.is_dir() {
        return Err(format!("There's no project folder {}", folder.display()));
    }
    let file = folder.join(PROJECT_FILE);
    if !file.is_file() {
        return Err(format!(
            "{} isn't a project: it has no {PROJECT_FILE} (its settings; a file with only () in it is enough to start one)",
            folder.display()
        ));
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("Couldn't read {}: {e}", file.display()))?;
    ProjectSettings::from_ron(&text).map_err(|e| format!("Couldn't read {}: {e}", file.display()))?;
    Ok(folder)
}

/// Opens the project at `path` ([`find_project`]) for this program: its
/// settings, `assets/`, C++ and the editor's own files for it are read from
/// there from now on. Called before the app is made, as everything after reads
/// from it; a program opens one, so a second, other one is refused. Gives its
/// folder. Unreal: the `.uproject` on the command line, `FPaths::SetProjectFilePath`.
pub fn open_project(path: &Path) -> Result<PathBuf, String> {
    let folder = find_project(path)?;
    let opened = OPENED.get_or_init(|| folder.clone());
    if *opened != folder {
        return Err(format!("Couldn't open {}: {} is open already", folder.display(), opened.display()));
    }
    Ok(folder)
}

/// The path after the command line's [`PROJECT_FLAG`] (the last one, if there
/// are several, so one can be added to a script's); none without it.
pub fn project_in_args(args: &[String]) -> Result<Option<PathBuf>, String> {
    let Some(at) = args.iter().rposition(|arg| arg == PROJECT_FLAG) else { return Ok(None) };
    match args.get(at + 1).filter(|path| !path.trim().is_empty() && !path.starts_with("--")) {
        Some(path) => Ok(Some(PathBuf::from(path))),
        None => Err(format!("{PROJECT_FLAG} needs the project's folder after it: {PROJECT_FLAG} my_game")),
    }
}

/// Opens the project the command line names ([`project_in_args`],
/// [`open_project`]), if it names one: whether it did.
pub fn open_project_in_args(args: &[String]) -> Result<bool, String> {
    let Some(path) = project_in_args(args)? else { return Ok(false) };
    open_project(&path).map(|_| true)
}

/// Smallest and largest [`ProjectRendering::render_scale`].
pub const RENDER_SCALE_RANGE: (f32, f32) = (0.1, 1.0);

/// Everything in `project.ron`, by section like Unreal's Project Settings.
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    pub description: ProjectDescription,
    pub levels: ProjectLevels,
    pub input: ProjectInput,
    pub rendering: ProjectRendering,
    pub screen: ProjectScreen,
    pub collision: ProjectCollision,
    pub sound: ProjectSound,
    /// The walker the levels' navigation meshes are made for; not written while
    /// it's a character's, so older projects' files stay as they are.
    #[serde(skip_serializing_if = "crate::nav::ProjectNavigation::is_default")]
    pub navigation: crate::nav::ProjectNavigation,
    /// What Export Game puts in the game it makes; not written while it's as a
    /// new project has it.
    #[serde(skip_serializing_if = "crate::export::ProjectExport::is_default")]
    pub export: crate::export::ProjectExport,
}

/// Project Settings > Sound: the game's sound groups, each with its own
/// volume, which a sound names in its Group (`SoundSource::group`), and the
/// group of a sound that names none. Unreal: Sound Class assets (Volume,
/// Reverb, Apply Ambient Volumes, Is UI Sound) and Project Settings > Audio's Default Sound
/// Class. A game without groups plays every sound as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSound {
    /// The group of a sound whose Group is empty (Unreal: Default Sound Class).
    pub default_group: String,
    pub groups: Vec<ProjectSoundGroup>,
}

/// A sound group of [`ProjectSound`] (Unreal: `USoundClass`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSoundGroup {
    /// What sounds and game code call it ("Ambience").
    pub name: String,
    /// Its sounds' volume, 0 to 1, before what's set while playing
    /// ([`SoundVolumes`](crate::sound::SoundVolumes)). Unreal: the Sound
    /// Class's Volume.
    pub volume: f32,
    /// Its sounds echo in a sound zone's room (off for music and the
    /// interface). Unreal: the Sound Class's Reverb.
    pub reverb: bool,
    /// Its sounds that play everywhere (wind, rain) are outside: a sound
    /// zone's Outside quiets them while the player is in it. Sounds placed
    /// in the level follow where they are anyway. Unreal: Apply Ambient
    /// Volumes.
    pub outdoors: bool,
    /// Its sounds start and go on while the game is paused by its own code
    /// (`world.set_paused`): a menu's clicks, its music. Those of the other
    /// groups wait. While a tool holds the game ([`crate::pause::set_held`])
    /// they all do. Unreal: the Sound Class's Is UI Sound. Left out of the file when
    /// it's off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plays_while_paused: bool,
    /// While one of its sounds is heard, the groups it names go quieter, and
    /// come back after its last one ends: a stinger's group ducking the
    /// music. Unreal: the Sound Class's Passive Sound Mix Modifiers, a Sound
    /// Mix's class adjusters with its fade in and fade out times. Left out of
    /// the file while it ducks nothing.
    #[serde(skip_serializing_if = "SoundDucking::is_off")]
    pub ducking: SoundDucking,
}

impl Default for ProjectSoundGroup {
    fn default() -> Self {
        Self {
            name: String::new(),
            volume: 1.0,
            reverb: true,
            outdoors: false,
            plays_while_paused: false,
            ducking: SoundDucking::default(),
        }
    }
}

/// How a sound group ducks others while its sounds are heard
/// ([`ProjectSoundGroup::ducking`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundDucking {
    /// The groups it turns down, by name; none: it ducks nothing. Never itself.
    pub groups: Vec<String>,
    /// What they go down to, 0 to 1, times their volume. Where two groups
    /// duck the same one, the lower wins.
    pub volume: f32,
    /// Seconds they take to go down as one of its sounds is heard.
    pub fade_in: f32,
    /// Seconds they take to come back after its last one ends.
    pub fade_out: f32,
}

impl Default for SoundDucking {
    fn default() -> Self {
        Self { groups: Vec::new(), volume: 0.3, fade_in: 0.1, fade_out: 1.0 }
    }
}

impl SoundDucking {
    /// It names no group (a nameless one doesn't count).
    pub fn is_off(&self) -> bool {
        self.groups.iter().all(|g| g.trim().is_empty())
    }
}

impl ProjectSound {
    /// The name of the group a sound naming `name` plays in: `name` (spaces
    /// around it left out), or the default group when it's empty.
    pub fn group_name<'a>(&'a self, name: &'a str) -> &'a str {
        match name.trim() {
            "" => self.default_group.trim(),
            name => name,
        }
    }

    /// The group called `name` (empty: the default group), if the game lists
    /// one. Unreal: a sound's `GetSoundClass`, else the Default Sound Class.
    pub fn find_group(&self, name: &str) -> Option<&ProjectSoundGroup> {
        let name = self.group_name(name);
        self.groups.iter().find(|g| g.name.trim() == name)
    }

    /// The settings a sound naming `name` plays with: its group's, or for a
    /// group the game doesn't list, full volume with reverb (as a sound in no
    /// group, its name kept).
    pub fn group(&self, name: &str) -> ProjectSoundGroup {
        let found = self.find_group(name).cloned();
        found.unwrap_or_else(|| ProjectSoundGroup { name: self.group_name(name).to_owned(), ..default() })
    }

    /// Every group's name, in order, each once (a nameless one left out).
    pub fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for group in &self.groups {
            let name = group.name.trim();
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_owned());
            }
        }
        names
    }
}

/// A group's volume kept between 0 and 1; nonsense becomes 1.
pub fn clamp_group_volume(volume: f32) -> f32 {
    if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 1.0 }
}

/// Project Settings > Input: the keys the game ships with, as mapping contexts
/// of input actions (Unreal: Input Mapping Context assets, and Enhanced Input's
/// Default Mapping Contexts in Project Settings). The engine makes them as play
/// starts, before any class's `on_begin`
/// ([`InputActions::add_project_input`](crate::input_actions::InputActions::add_project_input));
/// game code then reads its actions by name, and may still bind, unbind and turn
/// contexts on and off (`input.bind_key`, `input.add_context`), a players'
/// options menu rebinding on top of these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectInput {
    pub contexts: Vec<ProjectInputContext>,
    /// The key that opens the game's console while playing, by name (`InputKey`'s:
    /// "Backquote", the key left of 1, at first); "" for no console. Unreal: Input >
    /// Console Keys.
    #[serde(skip_serializing_if = "is_default_console_key")]
    pub console_key: String,
}

/// The key left of 1, as it's named.
pub const DEFAULT_CONSOLE_KEY: &str = "Backquote";

fn is_default_console_key(key: &str) -> bool {
    key == DEFAULT_CONSOLE_KEY
}

impl Default for ProjectInput {
    fn default() -> Self {
        Self { contexts: Vec::new(), console_key: DEFAULT_CONSOLE_KEY.to_owned() }
    }
}

/// A mapping context of [`ProjectInput`]: a named set of keys bound to actions
/// (Unreal: `UInputMappingContext`, with its entry in Default Mapping Contexts).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectInputContext {
    /// What game code calls it (`input.add_context("Player")`).
    pub name: String,
    /// Where a key is bound in several contexts that are on, the highest has it.
    /// Only counts with [`on_at_start`](Self::on_at_start) (Unreal: Priority
    /// beside Add Immediately): game code turning a context on later gives its
    /// own priority (`input.add_context(name, priority)`), so the editor greys
    /// it out when On at Start is off.
    pub priority: i32,
    /// On as play starts (Unreal: Add Immediately); off, game code turns it on
    /// with `input.add_context`.
    pub on_at_start: bool,
    /// Its keys, in order.
    pub bindings: Vec<ProjectKeyBinding>,
}

impl Default for ProjectInputContext {
    fn default() -> Self {
        Self { name: String::new(), priority: 0, on_at_start: true, bindings: Vec::new() }
    }
}

/// One key of a [`ProjectInputContext`] (Unreal: `FEnhancedActionKeyMapping`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectKeyBinding {
    /// The input action it's bound to ("Jump"), as game code reads it.
    pub action: String,
    /// A key, mouse button or mouse axis by name, as
    /// [`InputKey::from_name`](crate::input_actions::InputKey::from_name) reads
    /// it: "E", "Space", "Shift", "MouseLeft", "MouseXY". Empty: none yet (an
    /// action listed without a key, Unreal's None key), which binds nothing.
    pub key: String,
    /// What it adds to the action's value while held, x y z (for a mouse axis,
    /// times how far it moved). Unreal: the mapping's Negate, Swizzle and Scalar
    /// modifiers. Left out of the file when it's 1 0 0, a plain press.
    #[serde(skip_serializing_if = "is_plain_press")]
    pub value: [f32; 3],
}

/// A [`ProjectKeyBinding::value`] of a key that's simply pressed.
pub const PLAIN_PRESS: [f32; 3] = [1.0, 0.0, 0.0];

/// Whether it's High, the default Material Quality ([`ProjectRendering::material_quality`]).
fn is_high(quality: &MaterialQuality) -> bool {
    *quality == MaterialQuality::High
}

/// Whether it's the project's own default texels a metre ([`ProjectRendering`]).
fn is_default_lightmap_texels(texels: &f32) -> bool {
    *texels == crate::bake::BakeSettings::default().lightmap_texels_per_metre
}

fn is_plain_press(value: &[f32; 3]) -> bool {
    *value == PLAIN_PRESS
}

impl Default for ProjectKeyBinding {
    fn default() -> Self {
        Self { action: String::new(), key: String::new(), value: PLAIN_PRESS }
    }
}

impl ProjectKeyBinding {
    /// `key` bound to `action` with `value`.
    pub fn new(action: &str, key: &str, value: [f32; 3]) -> Self {
        Self { action: action.into(), key: key.into(), value }
    }
}

/// Project Settings > Description: what the game is called, its version, who makes
/// it and its icon, on its window and in its exported program's Windows details
/// (Unreal: `UGeneralProjectSettings`, and Platforms > Windows > Game Icon). The
/// lines after `name` aren't written while they're as a new project has them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectDescription {
    /// The game's name, also its folder for each player's own files (Unreal:
    /// Project Name). Empty: the name of the folder holding `project.ron`.
    pub name: String,
    /// The game's version, numbers with dots between ("1.2", up to 4 of them; text
    /// after a number is kept in the text the program shows). Unreal: Project Version.
    #[serde(skip_serializing_if = "is_default_version")]
    pub version: String,
    /// Who makes the game. Unreal: Company Name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub company: String,
    /// The game's copyright line ("© 2027 Someone"). Unreal: Copyright Notice.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub copyright: String,
    /// The game's icon: a square picture in `assets/` (PNG, JPEG, TGA or BMP; 256 by
    /// 256 is the largest Windows shows), on its window and its exported program
    /// (`crate::game_icon`). Empty: the system's own. Unreal: Platforms > Windows >
    /// Game Icon.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

/// [`ProjectDescription::version`] of a new project, as Unreal's.
pub const DEFAULT_VERSION: &str = "1.0.0.0";

fn is_default_version(version: &str) -> bool {
    version == DEFAULT_VERSION
}

impl Default for ProjectDescription {
    fn default() -> Self {
        Self { name: String::new(), version: DEFAULT_VERSION.into(), company: String::new(), copyright: String::new(), icon: String::new() }
    }
}

/// Project Settings > Levels: which level opens first (Unreal: Maps & Modes'
/// Game Default Map and Editor Startup Map, `UGameMapsSettings`). Paths in the
/// game's `assets/`, as the editor's asset pickers give them
/// (`levels/Apartment.level.ron`); empty for none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectLevels {
    /// The level the game opens when it starts (a `--level file` on its command
    /// line comes first). Unreal: Game Default Map.
    pub start_level: String,
    /// The level the editor opens when there's none from the last session (a
    /// `--level file` comes first); empty: the start level. Unreal: Editor
    /// Startup Map.
    pub editor_start_level: String,
    /// The classes a level's game runs with when its Level Settings > Game
    /// doesn't choose its own ([`GameClasses`](crate::actor::game_classes::GameClasses)):
    /// the one that holds its rules, a Player object's without one of its
    /// own, the one that shows what's over the view. Empty for none. Unreal:
    /// Maps & Modes' Default GameMode, with its Default Pawn Class and HUD Class.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rules_class: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub player_class: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hud_class: String,
}

impl ProjectLevels {
    /// The project's class for `which` when a level chooses none of its own;
    /// empty for none.
    pub fn default_class(&self, which: crate::actor::game_classes::GameClass) -> &str {
        use crate::actor::game_classes::GameClass;
        match which {
            GameClass::Rules => &self.rules_class,
            GameClass::Player => &self.player_class,
            GameClass::Hud => &self.hud_class,
        }
    }

    /// [`Self::default_class`], to change: Project Settings > Levels > Default
    /// Classes.
    pub fn default_class_mut(&mut self, which: crate::actor::game_classes::GameClass) -> &mut String {
        use crate::actor::game_classes::GameClass;
        match which {
            GameClass::Rules => &mut self.rules_class,
            GameClass::Player => &mut self.player_class,
            GameClass::Hud => &mut self.hud_class,
        }
    }
}

/// Project Settings > Screen: what a player starts with, until they choose
/// otherwise (`settings` in game code; Unreal: `DefaultGameUserSettings.ini`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectScreen {
    /// Width and height in pixels: a window's inside, or the monitor's mode in
    /// full screen. Borderless uses the monitor's own.
    pub resolution: (u32, u32),
    pub window_mode: WindowMode,
    /// Frames a second at most; 0 for no limit.
    pub frame_rate_limit: f32,
    pub vsync: bool,
}

impl Default for ProjectScreen {
    fn default() -> Self {
        Self { resolution: (1600, 900), window_mode: WindowMode::Windowed, frame_rate_limit: 0.0, vsync: true }
    }
}

/// Project Settings > Rendering: the render scale a player starts with, how
/// textures and models are made ready (the engine's
/// [`NosRenderSettings`](crate::render::NosRenderSettings), Unreal: Project
/// Settings > Rendering and the texture groups' filters), and the colour depth a
/// new level starts with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectRendering {
    /// How placed lights light surfaces (Unreal: Project Settings > Rendering's
    /// lighting methods): per vertex, the PS2 way and the default, or per pixel
    /// as real-time lights. A level may choose otherwise in Level Settings.
    pub lighting_method: LightingMethod,
    /// How real-time shadows are drawn when lit per pixel (Unreal: the shadow
    /// quality scalability group): Off, Low, Medium (the default) or High.
    /// Which lights cast them is each light's own Shadows switch.
    pub shadow_quality: ShadowQuality,
    /// Lit per pixel, whether light brighter than the screen can show is fitted
    /// in (on, the default) or cut off, with the levels' exposure and tone
    /// curve. What a player starts with (game code:
    /// `settings.set_tone_mapping_enabled`). Unreal: the Tonemapper show flag,
    /// `r.Tonemapper.Quality`.
    pub tone_mapping: bool,
    /// Lit per pixel, how the glow around bright things is drawn: Off, Low,
    /// Medium (the default) or High. What a player starts with (game code:
    /// `settings.set_bloom_quality`). Unreal: `r.BloomQuality`.
    pub bloom_quality: EffectQuality,
    /// Lit per pixel, how the darkening of corners and of places where things
    /// touch is drawn: Off, Low, Medium (the default) or High. What a player
    /// starts with (game code: `settings.set_ambient_occlusion_quality`).
    /// Unreal: `r.AmbientOcclusionLevels`.
    pub ambient_occlusion_quality: EffectQuality,
    /// Lit per pixel, how finely volumetric fog is worked out, in levels that
    /// have some: Off, Low, Medium (the default) or High. What a player starts
    /// with (game code: `settings.set_volumetric_fog_quality`). Unreal:
    /// `r.VolumetricFog`, `r.VolumetricFog.GridPixelSize`, `GridSizeZ`.
    pub volumetric_fog_quality: EffectQuality,
    /// How finely materials are drawn, either lighting method: Low, Medium or High (the
    /// default), what their By Quality blocks choose by. What a player starts with (game
    /// code: `settings.set_material_quality`). Unreal: `r.MaterialQualityLevel`, in its
    /// Shading quality. Written only when not the default.
    #[serde(skip_serializing_if = "is_high")]
    pub material_quality: MaterialQuality,
    /// Lit per pixel, how many texels a metre an object's lightmap gets when
    /// lighting is baked, unless the object has its own (Properties > Rendering >
    /// Lightmap Resolution; [`crate::lightmap::LightmapResolution`]). More is
    /// sharper baked shadows, a longer bake and more memory. Unreal has a
    /// resolution per Static Mesh instead (Light Map Resolution, 64 by default).
    /// Written only when not the default, so projects saved before keep their file.
    #[serde(skip_serializing_if = "is_default_lightmap_texels")]
    pub lightmap_texels_per_metre: f32,
    /// The 3D picture's size as a share of the screen's, 0.1 to 1 (Unreal: Manual
    /// Screen Percentage, `r.ScreenPercentage`, divided by 100). 1, the default,
    /// draws at the screen's own size; less gives the PS2's big pixels, sharp
    /// (0.4 at 1080p is about a PS2's 448 lines). Widgets keep their size.
    pub render_scale: f32,
    /// Texture pixels shown as sharp blocks up close instead of blurred (Unreal:
    /// a texture group's Nearest filter). On by default, the PS2 look.
    pub force_nearest_textures: bool,
    /// Smaller copies of textures for the distance, so fine detail doesn't
    /// sparkle (Unreal: a texture's Mip Gen Settings). On by default.
    pub mipmaps: bool,
    /// Models' own materials (glTF from Blender) swapped for the engine's
    /// per-vertex lit one as they're loaded. On by default; off keeps Bevy's
    /// standard material, a modern surface to compare with.
    pub convert_gltf_materials: bool,
    /// Levels per colour channel a new level starts with (an Effect Volume's
    /// Colour levels): 31 is the PS2's 16-bit colour, 0 none.
    pub new_level_color_levels: f32,
    /// Whether a new level starts with ordered dither (an Effect Volume's
    /// Dither).
    pub new_level_dither: bool,
}

impl Default for ProjectRendering {
    fn default() -> Self {
        let level = crate::render::NosEnvironment::default();
        Self {
            lighting_method: LightingMethod::PerVertex,
            shadow_quality: ShadowQuality::Medium,
            tone_mapping: true,
            bloom_quality: EffectQuality::Medium,
            ambient_occlusion_quality: EffectQuality::Medium,
            volumetric_fog_quality: EffectQuality::Medium,
            material_quality: MaterialQuality::High,
            lightmap_texels_per_metre: crate::bake::BakeSettings::default().lightmap_texels_per_metre,
            render_scale: 1.0,
            force_nearest_textures: true,
            mipmaps: true,
            convert_gltf_materials: true,
            new_level_color_levels: level.color_levels,
            new_level_dither: level.dither,
        }
    }
}

/// Largest [`ProjectRendering::new_level_color_levels`], as Level Settings'.
pub const COLOR_LEVELS_MAX: f32 = 255.0;

impl ProjectRendering {
    /// Gives `level` (a new one, before it's first saved) the project's colour
    /// levels and dither: an Effect Volume set to Everywhere with them, when
    /// they aren't the engine's own. The editor's New Level uses it; a tool
    /// making levels may too. Unreal has no such setting: its new levels start
    /// from a template level's objects.
    pub fn new_level_look(&self, level: &mut crate::level::Level) {
        let mut environment = EnvironmentData {
            color_levels: Some(self.new_level_color_levels),
            dither: Some(self.new_level_dither),
            ..default()
        };
        if let Some(volume) = environment.old_picture() {
            let place = Transform::from_xyz(0.0, volume.size[1] / 2.0, 0.0);
            let object = crate::level::LevelObjectData::new("Effect Volume", place, crate::level::ObjectKind::PostProcessVolume(volume));
            level.objects.push(object);
        }
    }
}

/// `render_scale` kept between 0.1 and 1; nonsense becomes 1.
pub fn clamp_render_scale(scale: f32) -> f32 {
    if scale.is_finite() { scale.clamp(RENDER_SCALE_RANGE.0, RENDER_SCALE_RANGE.1) } else { 1.0 }
}

/// Colour levels kept between 0 (none) and [`COLOR_LEVELS_MAX`], whole;
/// nonsense becomes the default (the PS2's, `NosEnvironment`'s).
pub fn clamp_color_levels(levels: f32) -> f32 {
    if levels.is_finite() {
        levels.round().clamp(0.0, COLOR_LEVELS_MAX)
    } else {
        ProjectRendering::default().new_level_color_levels
    }
}

impl ProjectSettings {
    /// The running game's `project.ron`, beside its `assets/` folder.
    pub fn file() -> PathBuf {
        project_dir().join(PROJECT_FILE)
    }

    /// The game's name: [`ProjectDescription::name`], or the project folder's.
    pub fn name(&self) -> String {
        if !self.description.name.trim().is_empty() {
            return self.description.name.trim().to_string();
        }
        let folder = project_dir().file_name().map(|n| n.to_string_lossy().to_string());
        folder.filter(|n| !n.is_empty()).unwrap_or_else(|| "Game".to_string())
    }

    /// [`ProjectDescription::icon`] as a file in the running game's `assets/`; none
    /// if it isn't set.
    pub fn icon(&self) -> Option<PathBuf> {
        asset_file(&self.description.icon)
    }

    /// [`ProjectLevels::start_level`] as a file in the running game's `assets/`;
    /// none if it isn't set. Unreal: `UGameMapsSettings::GetGameDefaultMap`.
    pub fn start_level(&self) -> Option<PathBuf> {
        asset_file(&self.levels.start_level)
    }

    /// [`ProjectLevels::editor_start_level`] as a file in `assets/`, else the
    /// start level; none if neither is set.
    pub fn editor_start_level(&self) -> Option<PathBuf> {
        asset_file(&self.levels.editor_start_level).or_else(|| self.start_level())
    }

    pub fn from_ron(text: &str) -> Result<Self, String> {
        let mut settings: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        let rendering = &mut settings.rendering;
        rendering.render_scale = clamp_render_scale(rendering.render_scale);
        rendering.new_level_color_levels = clamp_color_levels(rendering.new_level_color_levels);
        for group in &mut settings.sound.groups {
            group.volume = clamp_group_volume(group.volume);
            let ducking = &mut group.ducking;
            ducking.volume = clamp_group_volume(ducking.volume);
            for seconds in [&mut ducking.fade_in, &mut ducking.fade_out] {
                *seconds = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
            }
        }
        Ok(settings)
    }

    /// As the file is written: every setting, a section on each line.
    pub fn to_ron(&self) -> String {
        // Lines end with \n on every system, as the repository keeps text files.
        let pretty =
            ron::ser::PrettyConfig::new().struct_names(false).indentor("    ".to_string()).new_line("\n".to_string());
        let body = ron::ser::to_string_pretty(self, pretty).unwrap_or_default();
        format!("{FILE_HEADER}{body}\n")
    }

    /// Writes the settings to `path` (the editor's Project Settings window
    /// saves at each change, as Unreal writes `Config/Default*.ini`).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(path, self.to_ron()).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The file's settings; the defaults when there's none, or it can't be read
    /// (said in the log).
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_ron(&text).unwrap_or_else(|e| {
                warn!("{}: {e}; using the default project settings", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }
}

/// The comment at the top of a saved `project.ron`.
const FILE_HEADER: &str = "// The game's project settings, the same for every player. The editor's\n\
// Project Settings window (Edit > Project Settings) saves this file; a missing\n\
// line is the default.\n";

/// `relative` (a path in `assets/`, `/` between folders) as a file there; none
/// if it's empty.
fn asset_file(relative: &str) -> Option<PathBuf> {
    let relative = relative.trim();
    (!relative.is_empty()).then(|| crate::asset_root().join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_lines_are_the_defaults() {
        assert_eq!(ProjectSettings::from_ron("()").unwrap(), ProjectSettings::default());
        assert_eq!(ProjectSettings::default().rendering.render_scale, 1.0, "off by default");
        // Navigation: a character's own size, the step it walks up and its steepest slope.
        let walker = ProjectSettings::from_ron("(navigation: (walker_radius: 0.5))").unwrap().navigation;
        let character = crate::character::Character::default();
        assert_eq!((walker.walker_radius, walker.walker_height, walker.step_height), (0.5, character.height, character.step_height));
        assert_eq!(walker.max_slope_degrees, character.max_slope_degrees);
        assert!(!ProjectSettings::default().to_ron().contains("navigation"), "not written as it is by default");
        let low = ProjectSettings::from_ron("(rendering: (render_scale: 0.4))").unwrap();
        assert_eq!(low.rendering.render_scale, 0.4);
        let named = ProjectSettings::from_ron("(description: (name: \"Apartment\"), screen: (window_mode: Borderless))").unwrap();
        assert_eq!(named.name(), "Apartment");
        assert_eq!(named.screen, ProjectScreen { window_mode: WindowMode::Borderless, ..default() });
        assert!(!ProjectSettings::default().name().is_empty(), "the folder's name without one");
        // Description: version 1.0.0.0, no company, copyright or icon, none of them written.
        assert_eq!((named.description.version.as_str(), named.description.icon.as_str()), (DEFAULT_VERSION, ""));
        assert_eq!(named.icon(), None);
        let written = named.to_ron();
        for left_out in ["version", "company", "copyright", "icon"] {
            assert!(!written.contains(left_out), "{left_out} isn't written as a new project has it:\n{written}");
        }

        let keys = ProjectSettings::from_ron("(input: (contexts: [(name: \"Hands\", bindings: [(action: \"Use\", key: \"E\")])]))").unwrap();
        let hands = &keys.input.contexts[0];
        assert!(hands.on_at_start && hands.priority == 0, "on at start, priority 0");
        assert_eq!(hands.bindings, [ProjectKeyBinding::new("Use", "E", PLAIN_PRESS)]);
        assert!(ProjectSettings::default().input.contexts.is_empty(), "no keys of its own");
    }

    #[test]
    fn the_lightmap_resolution_is_written_only_when_set() {
        let mut rendering = ProjectRendering::default();
        assert_eq!(rendering.lightmap_texels_per_metre, 16.0);
        assert!(!ron::to_string(&rendering).unwrap().contains("lightmap"), "projects saved before keep their file");
        rendering.lightmap_texels_per_metre = 32.0;
        let text = ron::to_string(&rendering).unwrap();
        assert!(text.contains("lightmap_texels_per_metre:32.0"), "{text}");
        assert_eq!(ron::from_str::<ProjectRendering>(&text).unwrap(), rendering);
    }

    #[test]
    fn render_scale_is_kept_in_range() {
        let read = |v: &str| ProjectSettings::from_ron(&format!("(rendering: (render_scale: {v}))")).unwrap();
        assert_eq!(read("0.01").rendering.render_scale, 0.1);
        assert_eq!(read("3.0").rendering.render_scale, 1.0);
        assert_eq!(clamp_render_scale(f32::NAN), 1.0);
        assert!(ProjectSettings::from_ron("(rendering: (render_scale: \"big\"))").is_err());
    }

    #[test]
    fn rendering_switches_are_on_by_default_and_kept_in_range() {
        let rendering = ProjectSettings::from_ron("()").unwrap().rendering;
        assert!(rendering.force_nearest_textures && rendering.mipmaps && rendering.convert_gltf_materials, "the PS2 look");
        assert_eq!(rendering.lighting_method, LightingMethod::PerVertex, "lit per vertex by default");
        let level = crate::render::NosEnvironment::default();
        assert_eq!((rendering.new_level_color_levels, rendering.new_level_dither), (level.color_levels, level.dither));

        let read = |text: &str| ProjectSettings::from_ron(&format!("(rendering: ({text}))")).unwrap().rendering;
        assert!(!read("force_nearest_textures: false").force_nearest_textures);
        assert_eq!(read("lighting_method: PerPixel").lighting_method, LightingMethod::PerPixel);
        assert_eq!(rendering.shadow_quality, ShadowQuality::Medium, "Bevy's own shadow maps by default");
        assert_eq!(read("shadow_quality: Off").shadow_quality, ShadowQuality::Off);
        assert!(rendering.tone_mapping && rendering.bloom_quality == EffectQuality::Medium, "on when lit per pixel, as Unreal's");
        assert_eq!(read("tone_mapping: false, bloom_quality: Off").bloom_quality, EffectQuality::Off);
        assert_eq!(rendering.ambient_occlusion_quality, EffectQuality::Medium, "on too");
        assert_eq!(read("ambient_occlusion_quality: Off").ambient_occlusion_quality, EffectQuality::Off);
        assert_eq!(rendering.volumetric_fog_quality, EffectQuality::Medium, "for levels that have fog");
        assert_eq!(read("volumetric_fog_quality: Low").volumetric_fog_quality, EffectQuality::Low);
        assert_eq!(read("new_level_color_levels: 900.0").new_level_color_levels, COLOR_LEVELS_MAX);
        assert_eq!(read("new_level_color_levels: -3.0").new_level_color_levels, 0.0);
        assert_eq!(read("new_level_color_levels: 15.4").new_level_color_levels, 15.0, "whole levels");
        assert_eq!(clamp_color_levels(f32::INFINITY), level.color_levels, "the default");
    }

    #[test]
    fn a_new_level_gets_the_projects_colour_levels() {
        let rendering = ProjectRendering { new_level_color_levels: 63.0, new_level_dither: false, ..default() };
        let mut level = crate::level::Level::empty("Untitled");
        let before = level.clone();
        ProjectRendering::default().new_level_look(&mut level);
        assert_eq!(format!("{level:?}"), format!("{before:?}"), "the engine's own: no Effect Volume");
        rendering.new_level_look(&mut level);
        assert_eq!(level.objects.len(), before.objects.len() + 1);
        let added = level.objects.last().unwrap();
        let crate::level::ObjectKind::PostProcessVolume(volume) = &added.kind else { panic!("{:?}", added.kind) };
        assert!(volume.unbound, "everywhere");
        assert_eq!((volume.picture.color_levels, volume.picture.dither), (Some(63.0), Some(false)));
        let env = crate::render::world_light::environment_of(&level);
        assert_eq!((env.color_levels, env.dither), (63.0, false));
        assert_eq!(level.environment, before.environment, "nothing in Level Settings");
    }

    /// A project without default classes reads and writes as before.
    #[test]
    fn default_game_classes_are_written_only_when_chosen() {
        let old = ProjectSettings::from_ron("(levels: (start_level: \"levels/Hall.level.ron\"))").unwrap();
        assert_eq!((old.levels.rules_class.as_str(), old.levels.player_class.as_str(), old.levels.hud_class.as_str()), ("", "", ""));
        let text = ron::to_string(&old.levels).unwrap();
        assert!(!text.contains("class"), "{text}");
        let mut game = old.clone();
        game.levels.player_class = "Hero".into();
        let back = ProjectSettings::from_ron(&ron::to_string(&game).unwrap()).unwrap();
        assert_eq!(back.levels.default_class(crate::actor::game_classes::GameClass::Player), "Hero");
    }

    #[test]
    fn start_levels_are_files_in_assets() {
        let none = ProjectSettings::default();
        assert_eq!((none.start_level(), none.editor_start_level()), (None, None));

        let game = ProjectSettings::from_ron("(levels: (start_level: \"levels/Hall.level.ron\"))").unwrap();
        let hall = crate::asset_root().join("levels/Hall.level.ron");
        assert_eq!(game.start_level(), Some(hall.clone()));
        assert_eq!(game.editor_start_level(), Some(hall), "the editor's is the game's without one");

        let both = ProjectSettings {
            levels: ProjectLevels { start_level: "levels/Hall.level.ron".into(), editor_start_level: " levels/Test.level.ron ".into(), ..default() },
            ..default()
        };
        assert_eq!(both.editor_start_level(), Some(crate::asset_root().join("levels/Test.level.ron")));
    }

    #[test]
    fn saved_settings_read_back_the_same() {
        let settings = ProjectSettings {
            description: ProjectDescription {
                name: "Hall \"One\"".into(),
                version: "2.1 beta".into(),
                company: "Night Shift".into(),
                copyright: "© 2027 Night Shift".into(),
                icon: "Icons/hall.png".into(),
            },
            levels: ProjectLevels { start_level: "levels/Hall.level.ron".into(), editor_start_level: String::new(), ..default() },
            input: ProjectInput {
                contexts: vec![
                    ProjectInputContext {
                        name: "Player".into(),
                        priority: 1,
                        on_at_start: true,
                        bindings: vec![
                            ProjectKeyBinding::new("Move", "W", [0.0, 1.0, 0.0]),
                            ProjectKeyBinding::new("Jump", "Space", PLAIN_PRESS),
                        ],
                    },
                    ProjectInputContext { name: "Menu".into(), on_at_start: false, ..default() },
                ],
                console_key: "F10".into(),
            },
            rendering: ProjectRendering {
                lighting_method: LightingMethod::PerPixel,
                shadow_quality: ShadowQuality::High,
                tone_mapping: false,
                bloom_quality: EffectQuality::Low,
                ambient_occlusion_quality: EffectQuality::High,
                volumetric_fog_quality: EffectQuality::Off,
                render_scale: 0.4,
                mipmaps: false,
                new_level_color_levels: 0.0,
                ..default()
            },
            screen: ProjectScreen { window_mode: WindowMode::Fullscreen, ..default() },
            collision: ProjectCollision {
                filters: vec![crate::collision::CollisionFilter::new("Props", "Movable").with("Character", crate::collision::CollisionResponse::Ignore)],
                ..default()
            },
            sound: ProjectSound {
                default_group: "Effects".into(),
                groups: vec![
                    ProjectSoundGroup { name: "Music".into(), volume: 0.5, reverb: false, outdoors: false, plays_while_paused: true, ..default() },
                    ProjectSoundGroup {
                        name: "Stingers".into(),
                        ducking: SoundDucking { groups: vec!["Music".into()], volume: 0.25, fade_in: 0.05, fade_out: 2.0 },
                        ..default()
                    },
                ],
            },
            navigation: crate::nav::ProjectNavigation { walker_radius: 0.3, walker_height: 1.6, step_height: 0.25, max_slope_degrees: 40.0, rebuild_at_play: true },
            export: crate::export::ProjectExport {
                levels: vec!["levels/Hall.level.ron".into()],
                build: crate::export::BuildKind::Final,
                always_export: vec!["Sounds/Voice".into()],
            },
        };
        let text = settings.to_ron();
        assert!(text.starts_with("// "), "says what the file is");
        assert!(!text.contains('\r'), "the same file on every system");
        assert!(text.contains("start_level: \"levels/Hall.level.ron\""), "{text}");
        assert!(text.contains("always_export: [\n            \"Sounds/Voice\",\n        ],"), "{text}");
        assert!(text.contains("value: (0.0, 1.0, 0.0)"), "{text}");
        assert_eq!(text.matches("value:").count(), 1, "a plain press has no value line: {text}");
        assert_eq!(ProjectSettings::from_ron(&text).unwrap(), settings);

        let dir = std::env::temp_dir().join(format!("nos_engine_project_{}", std::process::id()));
        let file = dir.join("game").join(PROJECT_FILE);
        settings.save(&file).unwrap();
        assert_eq!(ProjectSettings::load(&file), settings);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trigger_filters_of_older_projects_are_read_as_collision_filters() {
        use crate::collision::{CollisionResponse, CHARACTER, MOVABLE};
        let text = "(collision: (trigger_filters: [(name: \"Pushable\", characters: true, physics_objects: true, movable_objects: false)]))";
        let project = ProjectSettings::from_ron(text).unwrap();
        let collision = &project.collision;
        let pushable = collision.filter(" Pushable ").unwrap();
        assert_eq!(pushable.response_to(CHARACTER, collision), CollisionResponse::Overlap);
        assert_eq!(pushable.response_to(MOVABLE, collision), CollisionResponse::Ignore);
        assert_eq!(collision.filter_names().last().map(String::as_str), Some("Pushable"));
        assert_eq!(ProjectSettings::from_ron(&project.to_ron()).unwrap(), project, "saved and read back");
    }

    #[test]
    fn sound_groups_are_found_by_name() {
        let text = "(sound: (default_group: \"Effects\", groups: [(name: \"Effects\"), (name: \"Wind\", volume: 3.0, outdoors: true), (name: \"Music\", reverb: false)]))";
        let sound = ProjectSettings::from_ron(text).unwrap().sound;
        let wind = sound.group(" Wind ");
        assert_eq!((wind.volume, wind.reverb, wind.outdoors), (1.0, true, true), "kept at most 1, reverb on by default");
        assert!(!sound.group("Music").reverb);
        assert!(!sound.groups.iter().any(|g| g.plays_while_paused), "off in a project from before it");
        let saved = ProjectSettings { sound: sound.clone(), ..default() }.to_ron();
        assert!(!saved.contains("plays_while_paused"), "and saving that adds no line to it: {saved}");
        assert!(sound.groups.iter().all(|g| g.ducking.is_off()) && !saved.contains("ducking"), "nor ducking, off: {saved}");
        let text = "(sound: (groups: [(name: \"Stingers\", ducking: (groups: [\"Music\"], volume: 2.0, fade_in: -1.0, fade_out: inf))]))";
        let ducking = &ProjectSettings::from_ron(text).unwrap().sound.groups[0].ducking;
        assert_eq!((ducking.volume, ducking.fade_in, ducking.fade_out), (1.0, 0.0, 0.0), "kept in range");
        assert!(SoundDucking { groups: vec![" ".into()], ..default() }.is_off(), "a nameless group is none");
        assert_eq!(sound.group("").name, "Effects", "empty is the default group");
        assert_eq!(sound.find_group(""), sound.groups.first());
        assert_eq!(sound.find_group("Voices"), None);
        let unlisted = sound.group("Voices");
        assert_eq!((unlisted.name.as_str(), unlisted.volume, unlisted.reverb, unlisted.outdoors), ("Voices", 1.0, true, false));
        assert_eq!(sound.group_names(), ["Effects", "Wind", "Music"]);
        assert_eq!(ProjectSound::default().group("").name, "", "no groups: none");
        assert_eq!(clamp_group_volume(f32::NAN), 1.0);
        assert_eq!(clamp_group_volume(-1.0), 0.0);
    }

    #[test]
    fn a_project_is_found_by_its_folder_or_its_file_or_why_not_is_said() {
        let dir = std::env::temp_dir().join(format!("nos_engine_find_project_{}", std::process::id()));
        let (game, empty, broken) = (dir.join("my game"), dir.join("empty"), dir.join("broken"));
        for folder in [&game, &empty, &broken] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(game.join(PROJECT_FILE), "()").unwrap();
        std::fs::write(broken.join(PROJECT_FILE), "(levels: (start_level: 3))").unwrap();
        assert_eq!(find_project(&game), Ok(game.clone()));
        assert_eq!(find_project(&game.join(PROJECT_FILE)), Ok(game.clone()), "its project.ron, as Unreal's .uproject");

        let nowhere = find_project(&dir.join("nowhere")).unwrap_err();
        assert!(nowhere.starts_with("There's no project folder ") && nowhere.contains("nowhere"), "{nowhere}");
        assert!(find_project(&dir.join("nowhere").join(PROJECT_FILE)).unwrap_err().starts_with("There's no project folder "));
        let not_one = find_project(&empty).unwrap_err();
        assert!(not_one.contains("isn't a project: it has no project.ron"), "{not_one}");
        let unread = find_project(&broken).unwrap_err();
        assert!(unread.starts_with("Couldn't read ") && unread.contains("1:"), "the file and the place in it: {unread}");
        assert!(find_project(Path::new("")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_project_on_the_command_line() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(project_in_args(&args(&["editor", "--level", "x"])), Ok(None));
        assert_eq!(project_in_args(&args(&["editor", "--project", "my game", "--play"])), Ok(Some("my game".into())));
        assert_eq!(project_in_args(&args(&["editor", "--project", "a", "--project", "b"])), Ok(Some("b".into())), "the last");
        for missing in [&["editor", "--project"][..], &["editor", "--project", "--play"], &["editor", "--project", ""]] {
            assert!(project_in_args(&args(missing)).unwrap_err().starts_with("--project needs the project's folder"));
        }
        assert_eq!(open_project_in_args(&args(&["editor"])), Ok(false), "nothing opened");
    }

    #[test]
    fn no_file_gives_the_defaults() {
        let nowhere = std::env::temp_dir().join("nos_engine_no_such_dir").join(PROJECT_FILE);
        assert_eq!(ProjectSettings::load(&nowhere), ProjectSettings::default());
    }
}
