//! The player's own choices for the screen, kept per player over the project's
//! defaults (Unreal: `UGameUserSettings`, saved in `GameUserSettings.ini`; Unity:
//! `Screen`, `QualitySettings`, `PlayerPrefs`).
//!
//! The project gives the defaults (`project.ron`, sections `screen` and
//! `rendering`); a player's file (`user_settings.ron` in their own app-data
//! folder) keeps what they chose. Game code changes them through the `settings`
//! group (`ctx.settings()`, C++ `settings`): set what's wanted, then `apply` it
//! (which also saves, as Unreal's `ApplySettings`). Guide:
//! `docs/manual/ActorContext.md`, "settings". Their sound volumes and the game's
//! own values kept for them are in a second file beside it ([`game_settings`]).
//!
//! A standalone game ([`crate::render::NosPresentPlugin`]) puts all of it on its
//! window; in the editor's Play only the render scale, tone mapping, bloom,
//! ambient occlusion and volumetric fog are used (the editor's own window keeps
//! its size, as Unreal's Play in viewport does).

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use bevy::{
    prelude::*,
    window::{Monitor, PresentMode, PrimaryMonitor, PrimaryWindow, VideoModeSelection, WindowCreated},
};
use ron::extensions::Extensions;
use serde::{Deserialize, Serialize};

use crate::{
    actor::StopSet,
    input_actions::PlayerKeys,
    material::MaterialQuality,
    project::{clamp_render_scale, ProjectSettings},
    render::picture::EffectQuality,
    EngineMode,
};

mod game_settings;

pub use game_settings::{PlayerValues, PlayerVolumes, GAME_SETTINGS_FILE};
use game_settings::GameSettingsFile;

/// The player's file, in their own folder for the game.
pub const USER_SETTINGS_FILE: &str = "user_settings.ron";

/// Smallest and largest screen resolution, each way, in pixels.
pub const RESOLUTION_RANGE: (u32, u32) = (64, 16384);

/// Smallest and largest frame rate limit other than 0 (none).
pub const FRAME_RATE_LIMIT_RANGE: (f32, f32) = (5.0, 1000.0);

/// How the game's window covers the screen. Unreal: `EWindowMode`; Unity:
/// `FullScreenMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowMode {
    /// A window with a frame, `screen_resolution` big. Unreal: `Windowed`.
    #[default]
    Windowed,
    /// No frame, covering the whole monitor at its own resolution; the render
    /// scale sets how many pixels are drawn. Unreal: `WindowedFullscreen`.
    Borderless,
    /// The monitor switched to `screen_resolution` (one of its
    /// `supported_resolutions`), the game alone on it. Unreal: `Fullscreen`.
    Fullscreen,
}

impl WindowMode {
    /// Its number in the C API: 0, 1, 2.
    pub fn index(self) -> u32 {
        match self {
            WindowMode::Windowed => 0,
            WindowMode::Borderless => 1,
            WindowMode::Fullscreen => 2,
        }
    }

    pub fn from_index(index: u32) -> Option<Self> {
        [WindowMode::Windowed, WindowMode::Borderless, WindowMode::Fullscreen].get(index as usize).copied()
    }
}

/// One set of screen choices: the project's defaults, what the player chose, or
/// what's in use.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenSettings {
    /// In real pixels (not the system's scaled points, like Unreal's). For a
    /// window, its inside; for full screen, the monitor's mode. Borderless uses
    /// the monitor's own.
    pub resolution: UVec2,
    pub window_mode: WindowMode,
    /// Frames a second at most, 5 to 1000; 0 for no limit. Unreal: `FrameRateLimit`.
    pub frame_rate_limit: f32,
    /// Wait for the screen between frames (no tearing). Unreal: `bUseVSync`.
    pub vsync: bool,
    /// The 3D picture's size as a share of the screen's, 0.1 to 1.
    pub render_scale: f32,
    /// Lit per pixel: light brighter than the screen fitted in, or cut off.
    /// Unreal: the Tonemapper show flag.
    pub tone_mapping: bool,
    /// Lit per pixel: how the glow around bright things is drawn, off too.
    /// Unreal: `r.BloomQuality`, in its Post Processing quality.
    pub bloom_quality: EffectQuality,
    /// Lit per pixel: how the darkening of corners is drawn, off too. Unreal:
    /// `r.AmbientOcclusionLevels`, in its Post Processing quality.
    pub ambient_occlusion_quality: EffectQuality,
    /// Lit per pixel: how finely volumetric fog is worked out, off too. Unreal:
    /// `r.VolumetricFog` and its grid's size, in its Shadows quality.
    pub volumetric_fog_quality: EffectQuality,
    /// How finely materials are drawn, either lighting method: what their By Quality
    /// blocks choose by. Unreal: `r.MaterialQualityLevel`, in its Shading quality.
    pub material_quality: MaterialQuality,
}

impl Default for ScreenSettings {
    fn default() -> Self {
        Self {
            resolution: UVec2::new(1600, 900),
            window_mode: WindowMode::Windowed,
            frame_rate_limit: 0.0,
            vsync: true,
            render_scale: 1.0,
            tone_mapping: true,
            bloom_quality: EffectQuality::Medium,
            ambient_occlusion_quality: EffectQuality::Medium,
            volumetric_fog_quality: EffectQuality::Medium,
            material_quality: MaterialQuality::High,
        }
    }
}

/// A resolution kept in [`RESOLUTION_RANGE`].
pub fn clamp_resolution(size: UVec2) -> UVec2 {
    size.clamp(UVec2::splat(RESOLUTION_RANGE.0), UVec2::splat(RESOLUTION_RANGE.1))
}

/// A frame rate limit: 0 (none), or 5 to 1000 a second; nonsense becomes 0.
pub fn clamp_frame_rate_limit(fps: f32) -> f32 {
    if fps.is_finite() && fps > 0.0 {
        fps.clamp(FRAME_RATE_LIMIT_RANGE.0, FRAME_RATE_LIMIT_RANGE.1)
    } else {
        0.0
    }
}

impl ScreenSettings {
    /// The project's defaults: its `screen` section and its render scale.
    pub fn from_project(project: &ProjectSettings) -> Self {
        let screen = &project.screen;
        Self {
            resolution: UVec2::new(screen.resolution.0, screen.resolution.1),
            window_mode: screen.window_mode,
            frame_rate_limit: screen.frame_rate_limit,
            vsync: screen.vsync,
            render_scale: project.rendering.render_scale,
            tone_mapping: project.rendering.tone_mapping,
            bloom_quality: project.rendering.bloom_quality,
            ambient_occlusion_quality: project.rendering.ambient_occlusion_quality,
            volumetric_fog_quality: project.rendering.volumetric_fog_quality,
            material_quality: project.rendering.material_quality,
        }
        .clamped()
    }

    /// Every value in its range.
    pub fn clamped(mut self) -> Self {
        self.resolution = clamp_resolution(self.resolution);
        self.frame_rate_limit = clamp_frame_rate_limit(self.frame_rate_limit);
        self.render_scale = clamp_render_scale(self.render_scale);
        self
    }
}

/// What's in a player's file: only what they chose; a missing line is the
/// project's default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct PlayerFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    resolution: Option<(u32, u32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_mode: Option<WindowMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame_rate_limit: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vsync: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    render_scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tone_mapping: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bloom_quality: Option<EffectQuality>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ambient_occlusion_quality: Option<EffectQuality>,
    #[serde(skip_serializing_if = "Option::is_none")]
    volumetric_fog_quality: Option<EffectQuality>,
    #[serde(skip_serializing_if = "Option::is_none")]
    material_quality: Option<MaterialQuality>,
}

impl PlayerFile {
    fn from_settings(s: &ScreenSettings) -> Self {
        Self {
            resolution: Some((s.resolution.x, s.resolution.y)),
            window_mode: Some(s.window_mode),
            frame_rate_limit: Some(s.frame_rate_limit),
            vsync: Some(s.vsync),
            render_scale: Some(s.render_scale),
            tone_mapping: Some(s.tone_mapping),
            bloom_quality: Some(s.bloom_quality),
            ambient_occlusion_quality: Some(s.ambient_occlusion_quality),
            volumetric_fog_quality: Some(s.volumetric_fog_quality),
            material_quality: Some(s.material_quality),
        }
    }

    fn over(self, defaults: &ScreenSettings) -> ScreenSettings {
        ScreenSettings {
            resolution: self.resolution.map_or(defaults.resolution, |(w, h)| UVec2::new(w, h)),
            window_mode: self.window_mode.unwrap_or(defaults.window_mode),
            frame_rate_limit: self.frame_rate_limit.unwrap_or(defaults.frame_rate_limit),
            vsync: self.vsync.unwrap_or(defaults.vsync),
            render_scale: self.render_scale.unwrap_or(defaults.render_scale),
            tone_mapping: self.tone_mapping.unwrap_or(defaults.tone_mapping),
            bloom_quality: self.bloom_quality.unwrap_or(defaults.bloom_quality),
            ambient_occlusion_quality: self.ambient_occlusion_quality.unwrap_or(defaults.ambient_occlusion_quality),
            volumetric_fog_quality: self.volumetric_fog_quality.unwrap_or(defaults.volumetric_fog_quality),
            material_quality: self.material_quality.unwrap_or(defaults.material_quality),
        }
        .clamped()
    }
}

/// The player's settings (Unreal: `UGameUserSettings`): the screen's they chose,
/// what's in use, and the project's defaults; their sound volumes, chosen and in
/// use; the game's own values kept for them; and the keys they chose in place of
/// the game's (set through the `input` group). Game code uses the `settings`
/// group; the engine reads [`UserSettings::applied`] and
/// [`UserSettings::applied_volumes`].
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct UserSettings {
    chosen: ScreenSettings,
    applied: ScreenSettings,
    defaults: ScreenSettings,
    chosen_volumes: PlayerVolumes,
    applied_volumes: PlayerVolumes,
    values: PlayerValues,
    /// The keys the player chose in place of the game's.
    player_keys: PlayerKeys,
    /// Where `save` writes the screen's; nowhere when `None` (tests, the editor).
    file: Option<PathBuf>,
    /// `--window`'s size: a window that size until game code applies settings;
    /// never chosen or saved.
    window_override: Option<UVec2>,
}

impl UserSettings {
    /// The project's defaults with the player's file over them, in use from the
    /// start, and the player's [`GAME_SETTINGS_FILE`] beside it. No file, or one
    /// that can't be read (said in the log), is the defaults.
    pub fn new(defaults: ScreenSettings, file: Option<PathBuf>) -> Self {
        let defaults = defaults.clamped();
        let chosen = match file.as_deref().map(|path| (path, std::fs::read_to_string(path))) {
            Some((path, Ok(text))) => Self::from_ron(&text, &defaults).unwrap_or_else(|e| {
                // Outside `warn!`, which skips its arguments when nothing logs.
                let aside = set_aside_broken(path);
                warn!("{}: {e}; using the project's screen settings{aside}", path.display());
                defaults.clone()
            }),
            // Not there yet is the defaults; there but not read (not UTF-8, locked
            // for a moment) is kept aside as a broken one, so saving loses nothing.
            Some((path, Err(e))) if e.kind() != std::io::ErrorKind::NotFound => {
                let aside = set_aside_broken(path);
                warn!("{}: {e}; using the project's screen settings{aside}", path.display());
                defaults.clone()
            }
            _ => defaults.clone(),
        };
        let game = file.as_deref().map(game_file_beside).map_or_else(GameSettingsFile::default, |path| {
            GameSettingsFile::read(&path).unwrap_or_else(|e| {
                let aside = set_aside_broken(&path);
                warn!("{}: {e}; using full volumes and none of the game's values{aside}", path.display());
                GameSettingsFile::default()
            })
        });
        Self {
            applied: chosen.clone(),
            chosen,
            defaults,
            applied_volumes: game.volumes.clone(),
            chosen_volumes: game.volumes,
            values: game.values,
            player_keys: game.keys,
            file,
            window_override: None,
        }
    }

    /// The running game's: the project's defaults, the player's file
    /// ([`UserSettings::player_file`], or the one after `--user-settings`), and
    /// `--window 1280x720` over both: a window that size for this run, until game
    /// code applies settings, never saved (Unreal: `-ResX=1280 -ResY=720 -windowed`).
    pub fn load(project: &ProjectSettings, args: &[String]) -> Self {
        let file = arg_after(args, USER_SETTINGS_FLAG).map(PathBuf::from).or_else(|| Self::player_file(project));
        let mut settings = Self::new(ScreenSettings::from_project(project), file);
        if let Some(size) = window_size_arg(args) {
            settings.window_override = Some(size);
            settings.applied.window_mode = WindowMode::Windowed;
            settings.applied.resolution = size;
        }
        settings
    }

    /// The editor's: the project's defaults, no player's file. Play changes them
    /// and Stop puts them back; nothing is saved (`save` gives false), so the
    /// game's players' files are never touched.
    pub fn for_editor(project: &ProjectSettings) -> Self {
        Self::new(ScreenSettings::from_project(project), None)
    }

    /// The player's own file for this game: `%LOCALAPPDATA%\<project name>\user_settings.ron`
    /// on Windows (Unreal: `%LOCALAPPDATA%\<Project>\Saved\Config\Windows\GameUserSettings.ini`
    /// for a packaged game), `$XDG_CONFIG_HOME` or `~/.config` elsewhere.
    pub fn player_file(project: &ProjectSettings) -> Option<PathBuf> {
        Some(player_folder(project)?.join(USER_SETTINGS_FILE))
    }

    fn from_ron(text: &str, defaults: &ScreenSettings) -> Result<ScreenSettings, String> {
        let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
        let file: PlayerFile = options.from_str(text).map_err(|e| e.to_string())?;
        Ok(file.over(defaults))
    }

    /// What the player chose, maybe not applied yet (Unreal: `GetScreenResolution`
    /// and the like give these too).
    pub fn chosen(&self) -> &ScreenSettings {
        &self.chosen
    }

    /// What's in use: what the engine draws and shows with.
    pub fn applied(&self) -> &ScreenSettings {
        &self.applied
    }

    /// The project's.
    pub fn defaults(&self) -> &ScreenSettings {
        &self.defaults
    }

    /// Where [`UserSettings::save`] writes the screen's.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Where [`UserSettings::save`] writes the volumes and the game's values:
    /// [`GAME_SETTINGS_FILE`] beside [`UserSettings::file`].
    pub fn game_file(&self) -> Option<PathBuf> {
        self.file.as_deref().map(game_file_beside)
    }

    /// The sound volumes the player chose, maybe not applied yet.
    pub fn chosen_volumes(&self) -> &PlayerVolumes {
        &self.chosen_volumes
    }

    /// The sound volumes in use: what the engine plays with.
    pub fn applied_volumes(&self) -> &PlayerVolumes {
        &self.applied_volumes
    }

    /// Changes the volumes chosen, kept in range; used once applied.
    pub fn choose_volumes(&mut self, change: impl FnOnce(&mut PlayerVolumes)) {
        change(&mut self.chosen_volumes);
        self.chosen_volumes = std::mem::take(&mut self.chosen_volumes).clamped();
    }

    /// The game's own values kept for the player.
    pub fn values(&self) -> &PlayerValues {
        &self.values
    }

    /// The game's own values, to change; kept for later runs once saved.
    pub fn values_mut(&mut self) -> &mut PlayerValues {
        &mut self.values
    }

    /// The keys the player chose in place of the game's, played from the start
    /// of play (the input group changes them: `input.bind_player_key`).
    pub fn player_keys(&self) -> &PlayerKeys {
        &self.player_keys
    }

    /// The player's keys, to change; kept for later runs once saved. While
    /// playing, the input group changes them and what's played together.
    pub fn player_keys_mut(&mut self) -> &mut PlayerKeys {
        &mut self.player_keys
    }

    /// Changes what's chosen, kept in range; nothing is used until applied.
    pub fn choose(&mut self, change: impl FnOnce(&mut ScreenSettings)) {
        change(&mut self.chosen);
        self.chosen = self.chosen.clone().clamped();
    }

    /// Puts what's chosen (the screen's and the volumes) in use and saves it.
    /// Unreal: `ApplySettings`.
    pub fn apply(&mut self) {
        self.applied = self.chosen.clone();
        self.applied_volumes = self.chosen_volumes.clone();
        self.window_override = None;
        self.save();
    }

    /// Writes what's chosen to the player's files: the screen's, and beside it
    /// the volumes, the game's values and the player's keys; false unless both were written (a
    /// failure is said in the log). Unreal: `SaveSettings`.
    pub fn save(&self) -> bool {
        let Some(path) = &self.file else { return false };
        let pretty = ron::ser::PrettyConfig::new().extensions(Extensions::IMPLICIT_SOME);
        let written = ron::ser::to_string_pretty(&PlayerFile::from_settings(&self.chosen), pretty)
            .map_err(|e| e.to_string())
            .and_then(|text| write_safely(path, &text));
        if let Err(e) = &written {
            warn!("{}: can't save the player's settings: {e}", path.display());
        }
        let game_path = game_file_beside(path);
        let game = GameSettingsFile {
            volumes: self.chosen_volumes.clone(),
            values: self.values.clone(),
            keys: self.player_keys.clone(),
        };
        let game_written = game.write(&game_path);
        if let Err(e) = &game_written {
            warn!("{}: can't save the player's settings: {e}", game_path.display());
        }
        written.is_ok() && game_written.is_ok()
    }

    /// Chooses the project's screen defaults and full volumes again, not applied
    /// yet; the game's values and the player's keys stay (it sets its own back,
    /// and `input.reset_player_keys` the keys). Unreal: `SetToDefaults`.
    pub fn reset_to_defaults(&mut self) {
        self.chosen = self.defaults.clone();
        self.chosen_volumes = PlayerVolumes::default();
    }
}

/// Writes `text` into `path` (its folder made) through a file beside it put in
/// its place, so a crash or a full disk never leaves half a file.
pub(crate) fn write_safely(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut beside = path.as_os_str().to_owned();
    beside.push(".tmp");
    let beside = PathBuf::from(beside);
    let written = std::fs::File::create(&beside).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    // Replaces the file that's there (on Windows too: MoveFileEx's replace).
    let result = written.and_then(|()| std::fs::rename(&beside, path)).map_err(|e| e.to_string());
    if result.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    result
}

/// What a player's file that can't be read is renamed to, beside it.
pub const BROKEN_SUFFIX: &str = ".broken";

/// A player's file that can't be read put aside as `<name>.broken` (over an
/// older one), so saving the defaults doesn't lose what was in it; what became
/// of it, for the log line.
fn set_aside_broken(path: &Path) -> String {
    let mut aside = path.as_os_str().to_owned();
    aside.push(BROKEN_SUFFIX);
    let aside = PathBuf::from(aside);
    match std::fs::rename(path, &aside) {
        Ok(()) => format!(" (the file kept as {})", aside.display()),
        Err(e) => format!(" (the file couldn't be kept aside: {e})"),
    }
}

/// [`GAME_SETTINGS_FILE`] in the folder of the screen's file `file`.
fn game_file_beside(file: &Path) -> PathBuf {
    file.with_file_name(GAME_SETTINGS_FILE)
}

/// The player's own folder for this game, where their settings and saves are kept:
/// `%LOCALAPPDATA%\<project name>` on Windows (Unreal: `%LOCALAPPDATA%\<Project>\Saved`
/// for a packaged game), in `$XDG_CONFIG_HOME` or `~/.config` elsewhere. None if
/// the system says no folder for its user.
pub fn player_folder(project: &ProjectSettings) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join(folder_name(&project.name())))
}

/// The command line's flag for another player's settings file, after it.
pub const USER_SETTINGS_FLAG: &str = "--user-settings";

/// Characters a folder name keeps at most (Windows paths stay short enough).
pub const FOLDER_NAME_MAX: usize = 100;

/// A name made safe as one folder name: characters Windows doesn't allow
/// (`<>:"/\|?*` and control characters) become `_`, it's cut to
/// [`FOLDER_NAME_MAX`] characters, dots and spaces at the end go, a name Windows
/// keeps for devices (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`,
/// also with an extension, as `nul.txt`) gets a `_` in front, and nothing, `.`
/// or `..` becomes "Game".
pub fn folder_name(name: &str) -> String {
    let safe: String =
        name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let safe: String = safe.trim().chars().take(FOLDER_NAME_MAX).collect();
    let safe = safe.trim_end_matches(['.', ' ']).to_string();
    if safe.is_empty() || safe.chars().all(|c| c == '.') {
        return "Game".to_string();
    }
    if is_device_name(&safe) {
        let mut kept = format!("_{safe}");
        kept.truncate(kept.char_indices().nth(FOLDER_NAME_MAX).map_or(kept.len(), |(i, _)| i));
        return kept.trim_end_matches(['.', ' ']).to_string();
    }
    safe
}

/// Whether Windows keeps the name for a device: its part before the first dot
/// (spaces at its end don't count) is `CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`
/// or `LPT1`-`LPT9`, in any case.
pub(crate) fn is_device_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    match base.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        _ => match base.as_bytes() {
            [a, b, c, digit] => matches!(&[*a, *b, *c], b"COM" | b"LPT") && matches!(digit, b'1'..=b'9'),
            _ => false,
        },
    }
}

fn arg_after(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

/// Whether this run works by itself, with nobody at it: `--unattended`, or one
/// that takes a picture and quits (`--screenshot`, the editor's
/// `--ui-screenshot`). Its window stays hidden and never has the keyboard or the
/// mouse, and it makes no sound, so it doesn't disturb whoever is using the
/// computer. Unreal: `FApp::IsUnattended` (`-unattended`), with `-nosound` and
/// `-RenderOffscreen`.
pub fn is_unattended() -> bool {
    unattended_arg(&std::env::args().collect::<Vec<_>>())
}

pub(crate) fn unattended_arg(args: &[String]) -> bool {
    args.iter().any(|a| matches!(a.as_str(), "--unattended" | "--screenshot" | "--ui-screenshot"))
}

/// Whether an [unattended](is_unattended) run's window is shown, with
/// `--show-window`: on the screen (drawn to it as a window someone uses is),
/// but still without the keyboard and the mouse, and silent. For measuring what
/// a hidden window doesn't. Unreal: an `-unattended` run without
/// `-RenderOffscreen`.
pub fn shows_window(args: &[String]) -> bool {
    args.iter().any(|a| a == "--show-window")
}

/// Whether a run that takes a picture has each render pipeline compiled in the
/// frame that first needs it: what needs one isn't drawn until it's there, so
/// the walls would be missing from a picture taken as their light is baked
/// (lit, they need other pipelines). Not with `--frame-times`: that measures
/// the frames as a player gets them, pipelines compiled in the background.
pub(crate) fn draws_all_at_once(args: &[String]) -> bool {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    (has("--screenshot") || has("--ui-screenshot")) && !has("--frame-times")
}

/// What an unattended run's window is given: never full screen, which would
/// take the focus (and change the monitor's mode), but as big.
fn without_full_screen(settings: &ScreenSettings, monitor: Option<&Monitor>) -> ScreenSettings {
    let resolution = match (settings.window_mode, monitor) {
        (WindowMode::Borderless, Some(monitor)) => monitor.physical_size(),
        _ => settings.resolution,
    };
    ScreenSettings { window_mode: WindowMode::Windowed, resolution, ..settings.clone() }
}

/// The size after `--window`, like `1280x720`, in pixels.
pub fn window_size_arg(args: &[String]) -> Option<UVec2> {
    let value = arg_after(args, "--window")?;
    let range = RESOLUTION_RANGE.0..=RESOLUTION_RANGE.1;
    match value.split_once('x').map(|(w, h)| (w.parse::<u32>(), h.parse::<u32>())) {
        Some((Ok(w), Ok(h))) if range.contains(&w) && range.contains(&h) => Some(UVec2::new(w, h)),
        _ => {
            warn!("--window {value}: expected something like 1280x720");
            None
        }
    }
}

/// The main monitor's own resolution, in pixels; zero if there's none (no
/// screen, as in tests). Unreal: `UGameUserSettings::GetDesktopResolution`.
pub fn desktop_resolution(world: &mut World) -> UVec2 {
    let mut monitors = world.query_filtered::<&Monitor, With<PrimaryMonitor>>();
    monitors.iter(world).next().map_or(UVec2::ZERO, Monitor::physical_size)
}

/// The resolutions the main monitor can be switched to for full screen, at
/// least 640 x 480, smallest first. Unreal:
/// `UKismetSystemLibrary::GetSupportedFullscreenResolutions`.
pub fn supported_resolutions(world: &mut World) -> Vec<UVec2> {
    let mut monitors = world.query_filtered::<&Monitor, With<PrimaryMonitor>>();
    monitors.iter(world).next().map_or_else(Vec::new, resolutions_of)
}

fn resolutions_of(monitor: &Monitor) -> Vec<UVec2> {
    let mut sizes: Vec<UVec2> = monitor
        .video_modes
        .iter()
        .map(|mode| mode.physical_size)
        .filter(|size| size.x >= 640 && size.y >= 480)
        .collect();
    sizes.sort_by_key(|size| (size.x * size.y, size.x));
    sizes.dedup();
    sizes
}

/// A window's size that fits on a monitor of `desktop` pixels: as asked, or
/// made smaller (same shape) to fill at most 90% of it each way.
pub fn fit_window(size: UVec2, desktop: UVec2) -> UVec2 {
    if desktop.min_element() == 0 || (size.x <= desktop.x && size.y <= desktop.y) {
        return size;
    }
    let shrink = (desktop.as_vec2() * 0.9 / size.as_vec2()).min_element();
    clamp_resolution((size.as_vec2() * shrink).round().as_uvec2())
}

/// Puts screen settings on a window: vsync, and its mode; and its size and
/// place only if the mode or resolution changed since `before` (what was put on
/// it last), so a window the player moved stays put.
pub fn put_on_window(window: &mut Window, settings: &ScreenSettings, before: Option<&ScreenSettings>, monitor: Option<&Monitor>) {
    use bevy::window::WindowMode as Mode;
    window.present_mode = if settings.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
    let resized = before.is_none_or(|b| b.window_mode != settings.window_mode || b.resolution != settings.resolution);
    if !resized {
        return;
    }
    let on = MonitorSelection::Primary;
    match settings.window_mode {
        WindowMode::Windowed => {
            window.mode = Mode::Windowed;
            let size = fit_window(settings.resolution, monitor.map_or(UVec2::ZERO, Monitor::physical_size));
            window.resolution.set_physical_resolution(size.x, size.y);
            window.position = WindowPosition::Centered(on);
        }
        WindowMode::Borderless => window.mode = Mode::BorderlessFullscreen(on),
        WindowMode::Fullscreen => {
            // The monitor's fastest mode at that size, else the one it's in.
            let video = monitor.and_then(|monitor| {
                let same_size = monitor.video_modes.iter().filter(|m| m.physical_size == settings.resolution);
                same_size.max_by_key(|m| (m.refresh_rate_millihertz, m.bit_depth)).copied()
            });
            window.mode = Mode::Fullscreen(on, video.map_or(VideoModeSelection::Current, VideoModeSelection::Specific));
        }
    }
}

/// Loads the player's settings, and opens the window at `--window`'s size in
/// pixels once it's there.
pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<UserSettings>() {
            let project = app.world().get_resource::<ProjectSettings>().cloned().unwrap_or_default();
            let args: Vec<String> = std::env::args().collect();
            app.insert_resource(UserSettings::load(&project, &args));
        }
        if !app.world().contains_resource::<WindowArg>() {
            app.insert_resource(WindowArg(window_size_arg(&std::env::args().collect::<Vec<_>>())));
        }
        // Already there with a window; added for apps without one (tests).
        app.add_event::<WindowCreated>()
            .add_systems(Update, size_new_window.in_set(WindowSizeSet))
            .add_systems(OnEnter(EngineMode::Playing), remember_settings)
            .add_systems(OnExit(EngineMode::Playing), restore_settings.in_set(StopSet::Cleanup));
    }
}

/// Where `--window`'s size is put on a new window. A standalone game's
/// [`apply_to_window`] runs after it, so what it puts there (the same size,
/// fitted to the monitor) is what stays, every time.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct WindowSizeSet;

/// `--window`'s size, read once at the start.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub(crate) struct WindowArg(pub Option<UVec2>);

/// `--window`'s size in pixels: the window is made in the system's points (it
/// doesn't know its monitor's scale yet), and set right once it's there.
fn size_new_window(
    arg: Res<WindowArg>,
    mut created: EventReader<WindowCreated>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    for event in created.read() {
        if let (Some(size), Ok(mut window)) = (arg.0, windows.get_mut(event.window)) {
            window.resolution.set_physical_resolution(size.x, size.y);
        }
    }
}

/// A standalone game's window follows the applied settings: when it's made,
/// and each time others are applied. ([`crate::render::NosPresentPlugin`] adds it.)
pub(crate) fn apply_to_window(
    settings: Res<UserSettings>,
    mut created: EventReader<WindowCreated>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    monitors: Query<&Monitor, With<PrimaryMonitor>>,
    mut ready: Local<bool>,
    mut on_window: Local<Option<ScreenSettings>>,
) {
    let Ok((entity, mut window)) = windows.single_mut() else { return };
    if created.read().any(|e| e.window == entity) {
        *ready = true;
        *on_window = None;
    }
    if !*ready || on_window.as_ref() == Some(settings.applied()) {
        return;
    }
    let monitor = monitors.iter().next();
    if is_unattended() {
        let before = on_window.as_ref().map(|b| without_full_screen(b, monitor));
        put_on_window(&mut window, &without_full_screen(settings.applied(), monitor), before.as_ref(), monitor);
    } else {
        put_on_window(&mut window, settings.applied(), on_window.as_ref(), monitor);
    }
    *on_window = Some(settings.applied().clone());
}

/// Before the window is made: its mode, so a full screen game doesn't open as a
/// window first.
pub(crate) fn set_up_window(world: &mut World) {
    let Some(mut settings) = world.get_resource::<UserSettings>().map(|s| s.applied().clone()) else { return };
    if is_unattended() {
        settings = without_full_screen(&settings, None);
    }
    let mut windows = world.query_filtered::<&mut Window, With<PrimaryWindow>>();
    if let Ok(mut window) = windows.single_mut(world) {
        use bevy::window::WindowMode as Mode;
        window.present_mode = if settings.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
        window.mode = match settings.window_mode {
            WindowMode::Windowed => Mode::Windowed,
            WindowMode::Borderless => Mode::BorderlessFullscreen(MonitorSelection::Primary),
            WindowMode::Fullscreen => Mode::Fullscreen(MonitorSelection::Primary, VideoModeSelection::Current),
        };
    }
}

/// One frame's time at most `limit` frames a second; none for no limit.
fn frame_period(limit: f32) -> Option<Duration> {
    let limit = clamp_frame_rate_limit(limit);
    (limit > 0.0).then(|| Duration::try_from_secs_f32(1.0 / limit).ok()).flatten()
}

/// At the end of a frame, how long to wait, and the next frame's deadline. The
/// deadline moves on by one frame's time each frame, so a wait that overshoots
/// a little is made up by the next; a frame that was late by more than a whole
/// frame starts afresh.
pub fn frame_pace(limit: f32, deadline: Option<Instant>, now: Instant) -> (Option<Duration>, Option<Instant>) {
    let Some(period) = frame_period(limit) else { return (None, None) };
    match deadline {
        None => (None, Some(now + period)),
        Some(due) if due > now => (Some(due - now), Some(due + period)),
        Some(due) if now - due < period => (None, Some(due + period)),
        Some(_) => (None, Some(now + period)),
    }
}

/// The frame rate limit: waits at the end of a frame that came too soon.
pub(crate) fn limit_frame_rate(settings: Res<UserSettings>, mut deadline: Local<Option<Instant>>) {
    let (wait, next) = frame_pace(settings.applied().frame_rate_limit, *deadline, Instant::now());
    if let Some(wait) = wait {
        std::thread::sleep(wait);
    }
    *deadline = next;
}

/// The settings as they were when Play started, put back at Stop (the editor).
#[derive(Resource)]
struct SettingsBeforePlay(UserSettings);

fn remember_settings(mut commands: Commands, settings: Option<Res<UserSettings>>) {
    if let Some(settings) = settings {
        commands.insert_resource(SettingsBeforePlay(settings.clone()));
    }
}

fn restore_settings(mut commands: Commands, before: Option<Res<SettingsBeforePlay>>) {
    if let Some(before) = before {
        commands.insert_resource(before.0.clone());
        commands.remove_resource::<SettingsBeforePlay>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::window::VideoMode;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_engine_settings_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(USER_SETTINGS_FILE)
    }

    #[test]
    fn the_projects_defaults_until_the_player_chooses() {
        let project = ProjectSettings::from_ron(
            "(screen: (resolution: (1280, 720), window_mode: Borderless, frame_rate_limit: 60.0, vsync: false), rendering: (render_scale: 0.5))",
        )
        .unwrap();
        let defaults = ScreenSettings::from_project(&project);
        assert_eq!(
            defaults,
            ScreenSettings {
                resolution: UVec2::new(1280, 720),
                window_mode: WindowMode::Borderless,
                frame_rate_limit: 60.0,
                vsync: false,
                render_scale: 0.5,
                tone_mapping: true,
                bloom_quality: EffectQuality::Medium,
                ambient_occlusion_quality: EffectQuality::Medium,
                volumetric_fog_quality: EffectQuality::Medium,
                material_quality: MaterialQuality::High,
            }
        );
        let settings = UserSettings::new(defaults.clone(), Some(temp_file("none")));
        assert_eq!((settings.chosen(), settings.applied()), (&defaults, &defaults), "no player's file yet");
        assert_eq!(ScreenSettings::from_project(&ProjectSettings::default()), ScreenSettings::default());
    }

    #[test]
    fn applied_settings_are_saved_and_read_back_over_the_defaults() {
        let file = temp_file("saved");
        let mut settings = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        settings.choose(|s| {
            s.render_scale = 0.4;
            s.window_mode = WindowMode::Borderless;
        });
        assert_eq!(settings.applied().render_scale, 1.0, "nothing used until applied");
        settings.apply();
        assert_eq!(settings.applied().render_scale, 0.4);
        assert!(file.exists(), "apply saves, as Unreal's ApplySettings");

        let changed_defaults = ScreenSettings { frame_rate_limit: 30.0, ..default() };
        let again = UserSettings::new(changed_defaults.clone(), Some(file.clone()));
        assert_eq!(again.applied().render_scale, 0.4);
        assert_eq!(again.applied().window_mode, WindowMode::Borderless);
        assert_eq!(again.applied().frame_rate_limit, 0.0, "all the player's choices are kept");

        // A file with only some lines: the rest are the project's.
        std::fs::write(&file, "(vsync: false)").unwrap();
        let partial = UserSettings::new(changed_defaults, Some(file.clone()));
        assert!(!partial.applied().vsync);
        assert_eq!(partial.applied().frame_rate_limit, 30.0);

        std::fs::write(&file, "(resolution: (64").unwrap();
        assert_eq!(UserSettings::new(ScreenSettings::default(), Some(file.clone())).applied(), &ScreenSettings::default());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// The volumes and the game's values, in their own file beside the screen's:
    /// volumes chosen, then applied and saved; values kept as set, saved with
    /// either; both read back next time. A broken one is full volumes and no
    /// values, the screen's still read.
    #[test]
    fn volumes_and_the_games_values_are_kept_beside_the_screens() {
        let file = temp_file("game");
        let beside = file.with_file_name(GAME_SETTINGS_FILE);
        let mut settings = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!(settings.game_file(), Some(beside.clone()));
        settings.choose_volumes(|v| {
            v.master = 0.5;
            v.set_group("Music", 0.25);
        });
        settings.values_mut().set_number("mouse_speed", 1.5);
        settings.values_mut().set_flag("invert_mouse", true);
        assert_eq!(settings.applied_volumes(), &PlayerVolumes::default(), "nothing heard until applied");
        assert_eq!(settings.values().number("mouse_speed"), Some(1.5), "values count at once");
        settings.choose(|s| s.vsync = false);
        settings.apply();
        assert_eq!((settings.applied_volumes().master, settings.applied_volumes().group("Music")), (0.5, 0.25));
        assert!(file.exists() && beside.exists(), "both saved");

        let again = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!(again.applied_volumes(), settings.applied_volumes());
        assert_eq!(again.chosen_volumes(), settings.applied_volumes());
        assert_eq!(again.values(), settings.values());
        assert!(!again.applied().vsync);

        // Saving keeps the values set since, the volumes chosen and not applied too.
        let mut later = again.clone();
        later.values_mut().set_number("mouse_speed", 0.5);
        later.choose_volumes(|v| v.master = 0.75);
        assert!(later.save());
        let read = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!((read.values().number("mouse_speed"), read.applied_volumes().master), (Some(0.5), 0.75));

        // Reset chooses full volumes (applied with the screen's), the values stay.
        later.reset_to_defaults();
        assert_eq!(later.chosen_volumes(), &PlayerVolumes::default());
        assert_eq!(later.applied_volumes().master, 0.5, "neither applied yet");
        assert_eq!(later.values().flag("invert_mouse"), Some(true));

        std::fs::write(&beside, "(volumes: nope").unwrap();
        let broken = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!((broken.applied_volumes(), broken.values()), (&PlayerVolumes::default(), &PlayerValues::default()));
        assert!(!broken.applied().vsync, "the screen's still read");

        let editor = UserSettings::for_editor(&ProjectSettings::default());
        assert_eq!(editor.game_file(), None, "the editor keeps none");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// A player's file that can't be read is put aside as `.broken` before the
    /// defaults are used, so saving them loses nothing; files are written whole,
    /// through a `.tmp` beside them that doesn't stay.
    #[test]
    fn broken_files_are_kept_aside_and_saves_are_whole() {
        let file = temp_file("broken");
        let beside = file.with_file_name(GAME_SETTINGS_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "(resolution: (64").unwrap();
        std::fs::write(&beside, "(volumes: (master: 0.3").unwrap();
        let mut settings = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!((settings.applied(), settings.applied_volumes()), (&ScreenSettings::default(), &PlayerVolumes::default()));
        let aside = |path: &Path| PathBuf::from(format!("{}{BROKEN_SUFFIX}", path.display()));
        settings.choose_volumes(|v| v.master = 0.5);
        settings.apply();
        let names = || std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>();
        assert_eq!(std::fs::read_to_string(aside(&file)).ok().as_deref(), Some("(resolution: (64"), "the old text kept: {:?}", names());
        assert_eq!(std::fs::read_to_string(aside(&beside)).unwrap(), "(volumes: (master: 0.3");
        assert_eq!(UserSettings::new(ScreenSettings::default(), Some(file.clone())).applied_volumes().master, 0.5, "saved anew");
        let left = names();
        assert!(left.iter().all(|name| !name.to_string_lossy().ends_with(".tmp")), "{left:?}");
        assert_eq!(left.len(), 4, "the two files and the two set aside: {left:?}");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// A screen's file that's there but can't be read as text (not UTF-8) is
    /// kept aside too, not saved over: only a missing one is simply the defaults.
    #[test]
    fn a_screen_file_that_cant_be_read_is_kept_aside() {
        let file = temp_file("unreadable");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"(vsync: \xff\xfe false)").unwrap();
        let mut settings = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!(settings.applied(), &ScreenSettings::default());
        let aside = PathBuf::from(format!("{}{BROKEN_SUFFIX}", file.display()));
        assert_eq!(std::fs::read(&aside).unwrap(), b"(vsync: \xff\xfe false)", "kept aside as it was");
        settings.choose(|s| s.vsync = false);
        settings.apply();
        assert!(!UserSettings::new(ScreenSettings::default(), Some(file.clone())).applied().vsync, "saved anew");
        assert_eq!(std::fs::read(&aside).unwrap(), b"(vsync: \xff\xfe false)", "not saved over");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// The keys the player chose are kept beside the volumes, read back next
    /// time, and left as they are by reset_to_defaults.
    #[test]
    fn the_players_keys_are_kept_with_the_volumes() {
        use crate::input_actions::InputKey;
        let file = temp_file("keys");
        let mut settings = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert!(settings.player_keys().is_empty());
        settings.player_keys_mut().bind("Player", "Move", InputKey::Key(KeyCode::ArrowUp), Vec3::Y);
        settings.player_keys_mut().unbind("Player", "Jump", Vec3::X);
        assert!(settings.save());
        let mut again = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!(again.player_keys(), settings.player_keys());
        assert_eq!(again.player_keys().key("Player", "Move", Vec3::Y), Some(Some(InputKey::Key(KeyCode::ArrowUp))));
        assert_eq!(again.player_keys().key("Player", "Jump", Vec3::X), Some(None));
        again.reset_to_defaults();
        assert_eq!(again.player_keys().rows().len(), 2, "reset_to_defaults leaves the keys");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn choices_are_kept_in_range_and_reset() {
        let mut settings = UserSettings::default();
        settings.choose(|s| {
            s.resolution = UVec2::new(10, 100_000);
            s.frame_rate_limit = -5.0;
            s.render_scale = 0.0;
        });
        assert_eq!(settings.chosen().resolution, UVec2::new(64, 16384));
        assert_eq!(settings.chosen().frame_rate_limit, 0.0);
        assert_eq!(settings.chosen().render_scale, 0.1);
        assert!(!settings.save(), "no file: nothing written");
        settings.reset_to_defaults();
        assert_eq!(settings.chosen(), &ScreenSettings::default());
    }

    #[test]
    fn runs_that_take_a_picture_are_unattended() {
        let unattended = |list: &[&str]| unattended_arg(&list.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert!(!unattended(&["game", "--window", "1280x720"]));
        assert!(unattended(&["game", "--screenshot", "out.png"]));
        assert!(unattended(&["editor", "--ui-screenshot", "out.png"]));
        assert!(unattended(&["game", "--unattended"]));
        let shown = |list: &[&str]| shows_window(&list.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert!(shown(&["editor", "--unattended", "--show-window"]) && !shown(&["editor", "--unattended"]));
    }

    #[test]
    fn a_picture_has_everything_drawn_unless_frames_are_timed() {
        let all = |list: &[&str]| draws_all_at_once(&list.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert!(all(&["game", "--screenshot", "out.png"]) && all(&["editor", "--ui-screenshot", "out.png"]));
        assert!(!all(&["editor", "--ui-screenshot", "out.png", "--frame-times", "t.csv"]), "timed as a player gets them");
        assert!(!all(&["game"]) && !all(&["game", "--unattended"]), "a player's game doesn't stop for them");
    }

    #[test]
    fn an_unattended_window_is_never_full_screen() {
        for window_mode in [WindowMode::Windowed, WindowMode::Borderless, WindowMode::Fullscreen] {
            let chosen = ScreenSettings { window_mode, resolution: UVec2::new(1280, 720), ..default() };
            let monitor = monitor();
            let given = without_full_screen(&chosen, Some(&monitor));
            assert_eq!(given.window_mode, WindowMode::Windowed);
            let size = if window_mode == WindowMode::Borderless { monitor.physical_size() } else { chosen.resolution };
            assert_eq!(given.resolution, size);
        }
    }

    #[test]
    fn the_window_argument_is_in_pixels_and_wins() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(window_size_arg(&args(&["game"])), None);
        assert_eq!(window_size_arg(&args(&["game", "--window", "1280x720"])), Some(UVec2::new(1280, 720)));
        assert_eq!(window_size_arg(&args(&["game", "--window", "big"])), None);
        assert_eq!(window_size_arg(&args(&["game", "--window", "0x0"])), None);

        let file = temp_file("args");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "(window_mode: Fullscreen, render_scale: 0.5)").unwrap();
        let path = file.to_string_lossy().to_string();
        let settings = UserSettings::load(
            &ProjectSettings::default(),
            &args(&["game", "--user-settings", &path, "--window", "1024x768"]),
        );
        assert_eq!(settings.file(), Some(file.as_path()));
        assert_eq!(settings.applied().window_mode, WindowMode::Windowed);
        assert_eq!(settings.applied().resolution, UVec2::new(1024, 768));
        assert_eq!(settings.applied().render_scale, 0.5, "the rest from the file");
        assert_eq!(settings.chosen().window_mode, WindowMode::Fullscreen, "--window isn't chosen");
        let mut settings = settings;
        settings.apply();
        let saved = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
        assert_eq!(saved.applied().resolution, UVec2::new(1600, 900), "nor saved");
        assert_eq!(settings.applied().window_mode, WindowMode::Fullscreen, "until game code applies settings");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    fn monitor() -> Monitor {
        let mode = |w, h, hz| VideoMode { physical_size: UVec2::new(w, h), bit_depth: 32, refresh_rate_millihertz: hz };
        Monitor {
            name: None,
            physical_width: 2560,
            physical_height: 1440,
            physical_position: IVec2::ZERO,
            refresh_rate_millihertz: Some(144_000),
            scale_factor: 1.5,
            video_modes: vec![
                mode(2560, 1440, 144_000),
                mode(1280, 720, 60_000),
                mode(2560, 1440, 60_000),
                mode(1920, 1080, 144_000),
                mode(1920, 1080, 60_000),
                mode(640, 400, 60_000),
            ],
        }
    }

    #[test]
    fn a_window_bigger_than_the_monitor_ends_fitted_every_time() {
        // As a standalone game: `--window` bigger than the monitor; the settings
        // put the fitted size on after `--window`'s own.
        let args: Vec<String> = ["game", "--window", "4000x3000"].map(String::from).to_vec();
        let mut app = App::new();
        app.insert_resource(UserSettings::load(&ProjectSettings::default(), &args))
            .insert_resource(WindowArg(window_size_arg(&args)))
            .add_plugins(SettingsPlugin)
            .add_systems(Update, apply_to_window.after(WindowSizeSet));
        app.world_mut().spawn((monitor(), PrimaryMonitor));
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
        app.world_mut().send_event(WindowCreated { window });
        app.update();
        let shown = app.world().get::<Window>(window).unwrap();
        let fitted = fit_window(UVec2::new(4000, 3000), UVec2::new(2560, 1440));
        assert_eq!(fitted, UVec2::new(1728, 1296));
        assert_eq!((shown.physical_width(), shown.physical_height()), (fitted.x, fitted.y));
    }

    #[test]
    fn the_monitors_resolutions() {
        let mut world = World::new();
        assert_eq!(desktop_resolution(&mut world), UVec2::ZERO, "no screen");
        assert!(supported_resolutions(&mut world).is_empty());
        world.spawn((monitor(), PrimaryMonitor));
        assert_eq!(desktop_resolution(&mut world), UVec2::new(2560, 1440));
        assert_eq!(
            supported_resolutions(&mut world),
            [UVec2::new(1280, 720), UVec2::new(1920, 1080), UVec2::new(2560, 1440)],
            "each size once, smallest first, none under 640 x 480"
        );
    }

    #[test]
    fn the_window_follows_what_is_applied() {
        use bevy::window::WindowMode as Mode;
        let mut app = App::new();
        app.add_event::<WindowCreated>()
            .insert_resource(UserSettings::default())
            .add_systems(Update, apply_to_window);
        app.world_mut().spawn((monitor(), PrimaryMonitor));
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
        let get = |app: &App| app.world().get::<Window>(window).unwrap().clone();

        app.update();
        assert_eq!(get(&app).physical_width(), Window::default().physical_width(), "not before it's made");
        app.world_mut().send_event(WindowCreated { window });
        app.update();
        let shown = get(&app);
        assert_eq!((shown.physical_width(), shown.physical_height()), (1600, 900), "in pixels");
        assert_eq!((shown.mode, shown.present_mode), (Mode::Windowed, PresentMode::AutoVsync));

        // The player moves the window; then only the render scale is applied.
        app.world_mut().get_mut::<Window>(window).unwrap().position = WindowPosition::At(IVec2::new(30, 40));
        app.world_mut().resource_mut::<UserSettings>().choose(|s| s.render_scale = 0.5);
        app.world_mut().resource_mut::<UserSettings>().apply();
        app.update();
        assert_eq!(get(&app).position, WindowPosition::At(IVec2::new(30, 40)), "left where it was");

        let mut settings = app.world_mut().resource_mut::<UserSettings>();
        settings.choose(|s| {
            s.window_mode = WindowMode::Borderless;
            s.vsync = false;
        });
        app.update();
        assert_eq!(get(&app).mode, Mode::Windowed, "chosen isn't applied");
        app.world_mut().resource_mut::<UserSettings>().apply();
        app.update();
        let shown = get(&app);
        assert_eq!((shown.mode, shown.present_mode), (Mode::BorderlessFullscreen(MonitorSelection::Primary), PresentMode::AutoNoVsync));

        let mut settings = app.world_mut().resource_mut::<UserSettings>();
        settings.choose(|s| {
            s.window_mode = WindowMode::Fullscreen;
            s.resolution = UVec2::new(1920, 1080);
        });
        settings.apply();
        app.update();
        let fastest = VideoMode { physical_size: UVec2::new(1920, 1080), bit_depth: 32, refresh_rate_millihertz: 144_000 };
        assert_eq!(get(&app).mode, Mode::Fullscreen(MonitorSelection::Primary, VideoModeSelection::Specific(fastest)));

        app.world_mut().resource_mut::<UserSettings>().choose(|s| s.resolution = UVec2::new(1000, 700));
        app.world_mut().resource_mut::<UserSettings>().apply();
        app.update();
        assert_eq!(get(&app).mode, Mode::Fullscreen(MonitorSelection::Primary, VideoModeSelection::Current), "a size the monitor hasn't");
    }

    #[test]
    fn the_frame_rate_limit_waits_out_the_rest_of_a_frame() {
        let start = Instant::now();
        let ms = |n: u64| Duration::from_millis(n);
        assert_eq!(frame_pace(0.0, None, start), (None, None), "no limit");
        let (wait, due) = frame_pace(50.0, None, start);
        assert_eq!((wait, due), (None, Some(start + ms(20))), "the first frame sets a deadline");
        let (wait, due) = frame_pace(50.0, due, start + ms(5));
        assert_eq!((wait, due), (Some(ms(15)), Some(start + ms(40))));
        // Slept 2 ms too long: the next deadline doesn't move, so it's made up.
        let (wait, due) = frame_pace(50.0, due, start + ms(27));
        assert_eq!((wait, due), (Some(ms(13)), Some(start + ms(60))));
        let (wait, due) = frame_pace(50.0, due, start + ms(65));
        assert_eq!((wait, due), (None, Some(start + ms(80))), "a little late: no wait");
        let (wait, due) = frame_pace(50.0, due, start + ms(200));
        assert_eq!((wait, due), (None, Some(start + ms(220))), "very late: afresh");
        assert_eq!(frame_pace(f32::NAN, Some(start), start), (None, None));
    }

    #[test]
    fn tiny_or_huge_frame_rate_limits_are_kept_sane() {
        assert_eq!(clamp_frame_rate_limit(1e-20), 5.0, "not a frame every 1e20 seconds");
        assert_eq!(clamp_frame_rate_limit(1e-45), 5.0);
        assert_eq!(clamp_frame_rate_limit(0.001), 5.0);
        assert_eq!(clamp_frame_rate_limit(1e9), 1000.0);
        assert_eq!(clamp_frame_rate_limit(-1.0), 0.0);
        assert_eq!(clamp_frame_rate_limit(f32::INFINITY), 0.0);
        let start = Instant::now();
        for limit in [1e-25, 1e-45, f32::MIN_POSITIVE, 0.001, 1e30] {
            let (_, due) = frame_pace(limit, None, start); // no panic
            assert!(due.unwrap() - start <= Duration::from_millis(201), "{limit}");
        }
        let file = temp_file("tiny");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "(frame_rate_limit: 1e-25)").unwrap();
        assert_eq!(UserSettings::new(ScreenSettings::default(), Some(file.clone())).applied().frame_rate_limit, 5.0);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn the_project_name_is_one_safe_folder() {
        assert_eq!(folder_name("Apartment"), "Apartment");
        assert_eq!(folder_name("a/b"), "a_b");
        assert_eq!(folder_name("..\\..\\Windows"), ".._.._Windows");
        assert_eq!(folder_name("C:\\"), "C__");
        assert_eq!(folder_name("\\server"), "_server");
        assert_eq!(folder_name("What? <Now>: \"x\" | *"), "What_ _Now__ _x_ _ _");
        assert_eq!(folder_name("tab\there"), "tab_here");
        assert_eq!(folder_name("name. . "), "name");
        for bad in ["", "  ", ".", "..", "..."] {
            assert_eq!(folder_name(bad), "Game", "{bad:?}");
        }
        // Names Windows keeps for devices, also with an extension.
        for (device, safe) in [
            ("CON", "_CON"),
            ("con", "_con"),
            ("Nul.txt", "_Nul.txt"),
            ("aux.", "_aux"),
            ("COM1", "_COM1"),
            ("lpt9.save", "_lpt9.save"),
            ("PRN .x", "_PRN .x"),
        ] {
            assert_eq!(folder_name(device), safe, "{device:?}");
        }
        for fine in ["CONSOLE", "COM0", "COM10", "LPT", "Null", "my con"] {
            assert_eq!(folder_name(fine), fine, "{fine:?}");
        }
        // Cut to 100 characters, counted as characters, not bytes.
        assert_eq!(folder_name(&"a".repeat(300)), "a".repeat(FOLDER_NAME_MAX));
        assert_eq!(folder_name(&"é".repeat(150)).chars().count(), FOLDER_NAME_MAX);
        assert_eq!(folder_name(&format!("{}. x", "b".repeat(99))), "b".repeat(99), "no dot left at the end");
        let project = ProjectSettings::from_ron("(description: (name: \"../../x\"))").unwrap();
        if let Some(file) = UserSettings::player_file(&project) {
            assert_eq!(file.parent().unwrap().file_name().unwrap(), ".._.._x");
            assert_eq!(file.file_name().unwrap(), USER_SETTINGS_FILE);
        }
    }

    #[test]
    fn the_editor_never_saves_and_stop_puts_play_changes_back() {
        let project = ProjectSettings::from_ron("(rendering: (render_scale: 0.5))").unwrap();
        let editor = UserSettings::for_editor(&project);
        assert_eq!((editor.file(), editor.applied().render_scale), (None, 0.5));

        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .insert_state(EngineMode::Editing)
            .configure_sets(OnExit(EngineMode::Playing), StopSet::Cleanup)
            .insert_resource(editor)
            .add_plugins(SettingsPlugin);
        let set_mode = |app: &mut App, mode| {
            app.world_mut().resource_mut::<NextState<EngineMode>>().set(mode);
            app.update();
        };
        set_mode(&mut app, EngineMode::Playing);
        let mut settings = app.world_mut().resource_mut::<UserSettings>();
        settings.choose(|s| s.render_scale = 0.25);
        settings.choose_volumes(|v| v.master = 0.5);
        settings.values_mut().set_flag("invert_mouse", true);
        settings.player_keys_mut().bind("Player", "Jump", crate::input_actions::InputKey::Key(KeyCode::KeyJ), Vec3::X);
        settings.apply();
        assert!(!settings.save(), "nothing written in the editor");
        app.update();
        assert_eq!(app.world().resource::<UserSettings>().applied().render_scale, 0.25, "during Play");
        set_mode(&mut app, EngineMode::Editing);
        let after = app.world().resource::<UserSettings>();
        assert_eq!((after.applied().render_scale, after.chosen().render_scale), (0.5, 0.5), "back at Stop");
        assert_eq!((after.applied_volumes().master, after.values().flag("invert_mouse")), (1.0, None), "volumes and values too");
        assert!(after.player_keys().is_empty(), "and the keys");
    }

    #[test]
    fn a_window_too_big_for_the_monitor_is_made_to_fit() {
        let laptop = UVec2::new(1366, 768);
        assert_eq!(fit_window(UVec2::new(1280, 720), laptop), UVec2::new(1280, 720));
        assert_eq!(fit_window(UVec2::new(1600, 900), laptop), UVec2::new(1229, 691), "90% of the height, same shape");
        assert_eq!(fit_window(UVec2::new(1600, 900), UVec2::ZERO), UVec2::new(1600, 900), "no monitor known");
    }
}
