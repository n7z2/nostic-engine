//! The viewport toolbar, as Unreal 5.8's: along the top of the viewport.
//!
//! Left: the Options menu (Hide Editor Shapes, FPS, Render Scale, Preview Game
//! Resolution, screenshot: Unreal's Game View and Screen Percentage in our
//! own words), the view type
//! (Perspective, Top, Bottom, Left, Right, Front, Back), the view mode (Lit,
//! Unlit, Wireframe…, and below them the Lighting Method shown, to compare
//! per-vertex and per-pixel lighting without changing the level) and Show
//! (what's drawn). Right: Move / Rotate / Scale,
//! World / Local, snapping for each with its step, and the camera's speed.
//!
//! Shortcuts as Unreal's: Alt+2 to Alt+7 for view modes; Alt+G perspective,
//! Alt+J top, Alt+H front, Alt+K left (with Shift: bottom, back, right); G game
//! view. The settings are kept in `.editor/viewport.ron`, like Unreal's
//! per-project editor settings.
//!
//! The view modes and the engine's show flags are the engine's ([`DrawMode`],
//! [`ShowFlags`]): game code can set them too.

use bevy::{
    input::mouse::AccumulatedMouseScroll,
    prelude::*,
    render::camera::ScalingMode,
};
use bevy_egui::{egui, EguiContexts};
use bevy::window::{Monitor, PrimaryMonitor};
use bevy::ecs::system::InMut;
use nos_engine::{
    detached_view::{view_detached, ViewDetached},
    game_window::OwnWindow,
    prelude::*,
    project::ProjectSettings,
    render::lighting::lighting_method_in_use,
    settings::{ScreenSettings, UserSettings, WindowMode},
};
use serde::{Deserialize, Serialize};
use transform_gizmo_egui::{config::GizmoModeKind, GizmoOrientation};

use crate::{
    camera::EditorCamera,
    gizmo::GizmoSettings,
    preferences::{Preferences, CAMERA_SPEED_RANGE, SPEED_SCALE_RANGE},
    shortcuts::{self, Command},
    theme::{self, icons},
    ui::EditorState,
};

/// Steps chosen from the snapping dropdowns, as Unreal's.
pub const MOVE_STEPS: [f32; 8] = [0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 5.0, 10.0];
pub const ROTATE_STEPS: [f32; 7] = [1.0, 5.0, 10.0, 15.0, 30.0, 45.0, 90.0];
pub const SCALE_STEPS: [f32; 5] = [0.0625, 0.125, 0.25, 0.5, 1.0];
/// Metres per second for camera speeds 1 to 8.
pub const CAMERA_SPEEDS: [f32; 8] = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
/// How far an orthographic camera stays back from what it looks at.
pub const ORTHO_BACK: f32 = 500.0;
/// The field of view the game sees through (`nos_camera`).
const GAME_FOV: f32 = 60.0;
/// The viewport's own screen percentage while editing, smallest and largest
/// (Options > Render Scale, Unreal's Screen Percentage, its override).
pub const SCREEN_PERCENTAGE_RANGE: (f32, f32) = (10.0, 100.0);

/// Moving, turning and scaling in steps: each on or off, with its step.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapping {
    pub move_on: bool,
    /// Metres.
    pub move_step: f32,
    pub rotate_on: bool,
    /// Degrees.
    pub rotate_step: f32,
    pub scale_on: bool,
    pub scale_step: f32,
}

impl Default for Snapping {
    fn default() -> Self {
        Self { move_on: false, move_step: 0.5, rotate_on: false, rotate_step: 15.0, scale_on: false, scale_step: 0.25 }
    }
}

impl Snapping {
    /// Whether the gizmo snaps while doing `kind`.
    pub fn on_for(&self, kind: GizmoModeKind) -> bool {
        match kind {
            GizmoModeKind::Translate => self.move_on,
            GizmoModeKind::Rotate => self.rotate_on,
            GizmoModeKind::Scale => self.scale_on,
            _ => false,
        }
    }
}

/// Where the viewport looks from (Unreal: viewport type).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ViewType {
    #[default]
    Perspective,
    Top,
    Bottom,
    Left,
    Right,
    Front,
    Back,
}

impl ViewType {
    pub const ALL: [ViewType; 7] = [
        ViewType::Perspective,
        ViewType::Top,
        ViewType::Bottom,
        ViewType::Left,
        ViewType::Right,
        ViewType::Front,
        ViewType::Back,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ViewType::Perspective => "Perspective",
            ViewType::Top => "Top",
            ViewType::Bottom => "Bottom",
            ViewType::Left => "Left",
            ViewType::Right => "Right",
            ViewType::Front => "Front",
            ViewType::Back => "Back",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The way an orthographic view looks, and which way is up in it. The
    /// front of a level faces +Z (Bevy looks along -Z).
    pub fn looking(self) -> Option<(Vec3, Vec3)> {
        match self {
            ViewType::Perspective => None,
            ViewType::Top => Some((Vec3::NEG_Y, Vec3::NEG_Z)),
            ViewType::Bottom => Some((Vec3::Y, Vec3::Z)),
            ViewType::Left => Some((Vec3::X, Vec3::Y)),
            ViewType::Right => Some((Vec3::NEG_X, Vec3::Y)),
            ViewType::Front => Some((Vec3::NEG_Z, Vec3::Y)),
            ViewType::Back => Some((Vec3::Z, Vec3::Y)),
        }
    }

    pub fn is_ortho(self) -> bool {
        self != ViewType::Perspective
    }
}

/// What the editor draws over the level (the editor's show flags).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorShow {
    /// Lines a metre apart on the ground, or behind an orthographic view.
    pub grid: bool,
    /// The box around each selected object.
    pub selection: bool,
    /// The box around every object.
    pub bounds: bool,
    /// The shapes of lights and how far they reach.
    pub lights: bool,
    /// How far sounds carry.
    pub sounds: bool,
    /// Sound zones and particle areas.
    pub volumes: bool,
    /// What security cameras see.
    pub cameras: bool,
    /// Empties' crosses.
    pub helpers: bool,
    /// The level's navigation mesh, where characters can find their way
    /// (Unreal's Show > Navigation, `P`).
    pub navigation: bool,
}

impl Default for EditorShow {
    fn default() -> Self {
        Self {
            grid: true,
            selection: true,
            bounds: false,
            lights: true,
            sounds: true,
            volumes: true,
            cameras: true,
            helpers: true,
            navigation: false,
        }
    }
}

/// The viewport toolbar's settings.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewportSettings {
    pub draw_mode: DrawMode,
    pub show: EditorShow,
    /// Fog, sky, particles and wind.
    pub engine_show: ShowFlags,
    pub snapping: Snapping,
    /// Degrees, from top to bottom, of the perspective view.
    pub fov: f32,
    /// Frames per second in the viewport's corner.
    pub show_fps: bool,
    /// Options > Preview Game Resolution: the picture in the game window's shape
    /// (bars around it) and at the game's render scale, as the game will show it
    /// (Unreal: the Play window's size and the game's screen percentage).
    pub preview_game: bool,
    /// Options > Render Scale > Custom (Unreal's Custom Override): draw at
    /// `screen_percentage` while editing, not sharp.
    pub screen_percentage_override: bool,
    /// The override's share of the viewport's pixels, 10 to 100 percent.
    pub screen_percentage: f32,
    /// View Mode > Lighting Method: the method shown over the level's and the
    /// project's, to compare them (`LightingMethodOverride`); `None` shows the
    /// level's. For this run only, as it's not the level's look.
    #[serde(skip)]
    pub lighting: Option<LightingMethod>,
    #[serde(skip)]
    pub view: ViewType,
    /// Metres an orthographic view shows from top to bottom.
    #[serde(skip)]
    pub ortho_height: f32,
}

impl Default for ViewportSettings {
    fn default() -> Self {
        Self {
            draw_mode: DrawMode::Lit,
            show: EditorShow::default(),
            engine_show: ShowFlags::default(),
            snapping: Snapping::default(),
            fov: GAME_FOV,
            show_fps: false,
            preview_game: false,
            screen_percentage_override: false,
            screen_percentage: 100.0,
            lighting: None,
            view: ViewType::Perspective,
            ortho_height: 20.0,
        }
    }
}

impl ViewportSettings {
    /// What the engine is told to draw: no fog or sky looking from afar.
    pub fn engine_draw(&self) -> (DrawMode, ShowFlags) {
        let mut show = self.engine_show;
        if self.view.is_ortho() {
            show.fog = false;
            show.sky = false;
        }
        (self.draw_mode, show)
    }
}

fn settings_file() -> std::path::PathBuf {
    crate::ui::editor_dir().join("viewport.ron")
}

/// Settings given on the command line (`--view-mode`, `--viewport`) are for
/// this run only, not kept.
#[derive(Resource)]
pub struct KeepSettings(bool);

pub fn load_settings(mut commands: Commands) {
    let mut settings: ViewportSettings = std::fs::read_to_string(settings_file())
        .ok()
        .and_then(|text| ron::from_str(&text).ok())
        .unwrap_or_default();
    let args = crate::screenshot::args();
    let value_after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let mut keep = true;
    if let Some(mode) = value_after("--view-mode") {
        match DrawMode::from_name(mode) {
            Some(mode) => settings.draw_mode = mode,
            None => warn!("--view-mode {mode}: not a view mode"),
        }
        keep = false;
    }
    // For screenshots: `--preview-game`, `--render-scale 50`.
    if args.iter().any(|a| a == "--preview-game") {
        settings.preview_game = true;
        keep = false;
    }
    if let Some(value) = value_after("--render-scale") {
        match value.parse::<f32>() {
            Ok(percent) => {
                settings.screen_percentage_override = true;
                settings.screen_percentage = percent;
                keep = false;
            }
            Err(_) => warn!("--render-scale {value}: expected a number from 10 to 100"),
        }
    }
    // `--lighting per-pixel`: View Mode > Lighting Method (not kept anyway).
    if let Some(method) = value_after("--lighting") {
        match LightingMethod::from_name(method) {
            Some(method) => settings.lighting = Some(method),
            None => warn!("--lighting {method}: expected per-vertex or per-pixel"),
        }
    }
    if let Some(view) = value_after("--viewport") {
        match ViewType::from_name(view) {
            Some(view) => settings.view = view,
            None => warn!("--viewport {view}: expected Perspective, Top, Bottom, Left, Right, Front or Back"),
        }
        keep = false;
    }
    commands.insert_resource(settings);
    commands.insert_resource(KeepSettings(keep));
}

pub fn save_settings(settings: Res<ViewportSettings>, keep: Res<KeepSettings>, mut saved: Local<Option<String>>) {
    if !settings.is_changed() || !keep.0 {
        return;
    }
    let Ok(text) = ron::ser::to_string_pretty(&*settings, Default::default()) else { return };
    if saved.as_ref() == Some(&text) {
        return;
    }
    if saved.is_some() {
        let _ = std::fs::create_dir_all(crate::ui::editor_dir());
        if let Err(e) = std::fs::write(settings_file(), &text) {
            warn!("Can't keep the viewport settings: {e}");
        }
    }
    *saved = Some(text);
}

/// Tells the engine how to draw when the settings say something new: the view
/// mode, the show flags and the Lighting Method shown.
pub fn apply_draw_settings(
    settings: Res<ViewportSettings>,
    mut draw: ResMut<DrawMode>,
    mut show: ResMut<ShowFlags>,
    lighting: Option<ResMut<LightingMethodOverride>>,
    mut last: Local<Option<(DrawMode, ShowFlags, Option<LightingMethod>)>>,
) {
    let (mode, flags) = settings.engine_draw();
    let wanted = (mode, flags, settings.lighting);
    if *last == Some(wanted) && !settings.is_changed() {
        return;
    }
    *last = Some(wanted);
    draw.set_if_neq(mode);
    show.set_if_neq(flags);
    if let Some(mut lighting) = lighting {
        lighting.set_if_neq(LightingMethodOverride(settings.lighting));
    }
}

/// The game's picture at the viewport's size, as Unreal's viewport: sharp while
/// editing, and at the game's render scale while playing, as the game will be.
/// With Preview Game Resolution, in the game window's shape and at its render
/// scale while editing too. While the game plays in a window of its own, that
/// window's picture.
pub fn fit_picture(
    mut state: ResMut<EditorState>,
    viewport: Res<ViewportSettings>,
    settings: Option<Res<UserSettings>>,
    monitors: Query<&Monitor, With<PrimaryMonitor>>,
    mode: Res<State<EngineMode>>,
    detached: Option<Res<ViewDetached>>,
    own: Option<Res<OwnWindow>>,
    mut target: ResMut<NosRenderTarget>,
) {
    let detached = view_detached(detached);
    if own.is_some() && !detached {
        // The game's own window sizes it; here it's fitted in.
        let shape = Some(target.screen_size());
        if state.picture_shape != shape {
            state.picture_shape = shape;
        }
        return;
    }
    let game = settings.map(|s| s.applied().clone()).unwrap_or_default();
    let desktop = monitors.iter().next().map_or(UVec2::ZERO, Monitor::physical_size);
    let shape = viewport.preview_game.then(|| game_shape(&game, desktop));
    if state.picture_shape != shape {
        state.picture_shape = shape;
    }
    if state.viewport_pixels.min_element() == 0 {
        return; // not drawn yet
    }
    // Detached from the player it's the editor's view, as while editing.
    let mode = if detached { EngineMode::Editing } else { *mode.get() };
    let (scale, _) = picture_scale(mode, game.render_scale, &viewport);
    NosRenderTarget::show_at(&mut target, state.viewport_pixels, scale);
}

/// What decides the viewport's screen percentage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleFrom {
    /// Sharp, at the viewport's own size (rule 15).
    Editor,
    /// Render Scale > Custom.
    Override,
    /// Preview Game Resolution: the game's render scale.
    GamePreview,
    /// Playing: the game's render scale.
    Playing,
}

impl ScaleFrom {
    pub fn name(self) -> &'static str {
        match self {
            ScaleFrom::Editor => "Editor (sharp)",
            ScaleFrom::Override => "Custom",
            ScaleFrom::GamePreview => "Game Preview",
            ScaleFrom::Playing => "Playing (the game's)",
        }
    }
}

/// The render scale the viewport uses, and why: the game's while playing or
/// previewing the game, the override's if it's on, else none (sharp, rule 15).
pub fn picture_scale(mode: EngineMode, game: f32, viewport: &ViewportSettings) -> (f32, ScaleFrom) {
    match mode {
        EngineMode::Playing => (game, ScaleFrom::Playing),
        EngineMode::Editing if viewport.preview_game => (game, ScaleFrom::GamePreview),
        EngineMode::Editing if viewport.screen_percentage_override => {
            let (low, high) = SCREEN_PERCENTAGE_RANGE;
            (viewport.screen_percentage.clamp(low, high) / 100.0, ScaleFrom::Override)
        }
        EngineMode::Editing => (1.0, ScaleFrom::Editor),
    }
}

/// The game window's shape in pixels, for the preview: its resolution, or the
/// monitor's own when borderless (as `settings::put_on_window` shows it).
pub fn game_shape(screen: &ScreenSettings, desktop: UVec2) -> UVec2 {
    match screen.window_mode {
        WindowMode::Borderless if desktop.min_element() > 0 => desktop,
        _ => screen.resolution,
    }
}

/// Where a picture of `shape` goes in an `area`: as big as fits, in the middle,
/// with bars at the sides or above and below (Unreal: the camera's aspect
/// ratio bars). Gives its offset and size, in whole pixels if `area` is.
pub fn letterbox(area: Vec2, shape: UVec2) -> (Vec2, Vec2) {
    if shape.min_element() == 0 || area.min_element() <= 0.0 {
        return (Vec2::ZERO, area);
    }
    let aspect = shape.x as f32 / shape.y as f32;
    let size = if area.x / area.y > aspect {
        Vec2::new((area.y * aspect).round(), area.y)
    } else {
        Vec2::new(area.x, (area.x / aspect).round())
    };
    let size = size.min(area).max(Vec2::ONE);
    (((area - size) * 0.5).floor(), size)
}

/// Back to the editor's own after Play, whatever game code set.
pub fn after_play(mut settings: ResMut<ViewportSettings>) {
    settings.set_changed();
}

/// The game sees through its own lens: perspective, as `nos_camera` makes it.
pub fn game_projection(mut cameras: Query<&mut Projection, With<EditorCamera>>) {
    for mut projection in &mut cameras {
        *projection = perspective(GAME_FOV);
    }
}

fn perspective(fov: f32) -> Projection {
    Projection::from(PerspectiveProjection { fov: fov.to_radians(), near: 0.1, far: 500.0, ..default() })
}

/// The view type the editor's camera shows now, and where the perspective camera
/// was, to go back to.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ShownView {
    pub view: ViewType,
    pub perspective_pose: Option<Transform>,
}

/// Puts the editor's camera where the view type says, with its lens.
pub fn apply_view(
    settings: Res<ViewportSettings>,
    mut shown: ResMut<ShownView>,
    mut cameras: Query<(&mut Transform, &mut Projection, &mut EditorCamera)>,
) {
    if !settings.is_changed() {
        return;
    }
    let before = std::mem::replace(&mut shown.view, settings.view);
    let turned = before != settings.view;
    for (mut transform, mut projection, mut camera) in &mut cameras {
        let Some((dir, up)) = settings.view.looking() else {
            *projection = perspective(settings.fov);
            if turned {
                if let Some(pose) = shown.perspective_pose.take() {
                    *transform = pose;
                    *camera = EditorCamera::from_transform(&pose);
                }
            }
            continue;
        };
        if turned {
            // Keep looking at the same place.
            let pivot = if before.is_ortho() {
                transform.translation + transform.forward() * ORTHO_BACK
            } else {
                shown.perspective_pose = Some(*transform);
                transform.translation + transform.forward() * 10.0
            };
            *transform = Transform::from_translation(pivot - dir * ORTHO_BACK).looking_to(dir, up);
        }
        *projection = Projection::from(OrthographicProjection {
            near: 0.1,
            far: ORTHO_BACK * 2.0,
            scaling_mode: ScalingMode::FixedVertical { viewport_height: settings.ortho_height.max(0.1) },
            ..OrthographicProjection::default_3d()
        });
    }
}

/// The keys of the draw modes and views (Unreal's: Alt+2 to Alt+7, Alt+G, J,
/// H, K, with Shift the other side) and of Show > Navigation (P), the person's (Preferences > Shortcuts). Not while the
/// Model tab has the keys: the level is behind it.
pub fn viewport_shortcuts(
    mut contexts: EguiContexts,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    preferences: Res<crate::preferences::Preferences>,
    mut settings: ResMut<ViewportSettings>,
    state: Res<EditorState>,
) {
    if state.asset_tab_has_keys() || mouse.pressed(MouseButton::Right) || contexts.try_ctx_mut().is_none_or(|c| crate::colour_picker::holds_keys(c)) {
        return;
    }
    let keymap = &preferences.shortcuts;
    for mode in DrawMode::ALL.iter().copied() {
        if keymap.pressed(Command::DrawMode(mode), &keys) {
            settings.draw_mode = mode;
        }
    }
    for view in ViewType::ALL {
        if keymap.pressed(Command::View(view), &keys) {
            settings.view = view;
        }
    }
    if keymap.pressed(Command::ShowNavigation, &keys) {
        settings.show.navigation = !settings.show.navigation;
    }
}


fn draw_icon(mode: DrawMode) -> &'static str {
    match mode {
        DrawMode::Lit => icons::SUN,
        DrawMode::Unlit => icons::CIRCLE_HALF,
        DrawMode::Wireframe | DrawMode::LitWireframe => icons::CUBE,
        DrawMode::LightingOnly | DrawMode::BakedLighting => icons::LIGHTBULB,
        DrawMode::LightComplexity => icons::GAUGE,
        DrawMode::Collision => icons::BOUNDING_BOX,
        DrawMode::VertexColors => icons::PALETTE,
        DrawMode::LightmapTexels => icons::CHECKERBOARD,
    }
}

/// Mouse wheel over the view while not flying: forward and back, or nearer
/// and further in an orthographic view (flying, it changes the speed).
pub fn wheel_in_view(
    state: Res<EditorState>,
    mouse: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    mut settings: ResMut<ViewportSettings>,
    mut preferences: ResMut<Preferences>,
    mut cameras: Query<&mut Transform, With<EditorCamera>>,
) {
    let notches = scroll.delta.y.clamp(-3.0, 3.0);
    if notches == 0.0 || !state.viewport_hovered {
        return;
    }
    if mouse.pressed(MouseButton::Right) {
        // Flying: one step of speed a notch (Preferences > Camera and Mouse).
        let (low, high) = CAMERA_SPEED_RANGE;
        let speed = (preferences.camera.speed as f32 + notches.signum()).clamp(low as f32, high as f32) as usize;
        if preferences.camera.speed != speed {
            preferences.camera.speed = speed;
        }
        return;
    }
    if settings.view.is_ortho() {
        settings.ortho_height = (settings.ortho_height * (1.0 - 0.12 * notches)).clamp(0.5, 2000.0);
    } else if let Ok(mut transform) = cameras.single_mut() {
        let step = transform.forward() * notches * (preferences.camera.fly_speed() * 0.25).max(0.25);
        transform.translation += step;
    }
}

/// The grid's lines: drawn a little in front of what they lie on, so a floor
/// at the same height doesn't cut them up.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct GridLines;

pub fn setup_grid(mut store: ResMut<GizmoConfigStore>) {
    store.config_mut::<GridLines>().0.depth_bias = -0.002;
}

/// The grid: on the ground in perspective, behind everything in an
/// orthographic view, its lines further apart when zoomed out.
pub fn draw_grid(
    settings: Res<ViewportSettings>,
    state: Res<EditorState>,
    mut gizmos: Gizmos<GridLines>,
    cameras: Query<&GlobalTransform, With<EditorCamera>>,
) {
    if !settings.show.grid || state.game_view {
        return;
    }
    let Ok(camera) = cameras.single() else { return };
    let at = camera.translation();
    let faint = theme::shape::GRID_FAINT;
    let strong = theme::shape::GRID_STRONG;
    match settings.view.looking() {
        None => {
            let flat = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
            let centre = |step: f32| Vec3::new((at.x / step).round() * step, 0.0, (at.z / step).round() * step);
            gizmos.grid(Isometry3d::new(centre(1.0), flat), UVec2::splat(80), Vec2::ONE, faint);
            gizmos.grid(Isometry3d::new(centre(10.0), flat), UVec2::splat(16), Vec2::splat(10.0), strong);
        }
        Some((dir, _)) => {
            let step = grid_step(settings.ortho_height);
            let pivot = at + dir * ORTHO_BACK;
            // Far behind what's looked at, still before the far end.
            let place = (pivot / step).round() * step;
            let place = place - dir * place.dot(dir) + dir * (pivot.dot(dir) + ORTHO_BACK * 0.8);
            let turn = Quat::from_rotation_arc(Vec3::Z, dir);
            let cells = ((settings.ortho_height * 2.0 / step).ceil() as u32 + 2).min(400);
            gizmos.grid(Isometry3d::new(place, turn), UVec2::splat(cells), Vec2::splat(step), faint);
            let big = step * 10.0;
            let place = place - (place - (place / big).round() * big).reject_from(dir);
            gizmos.grid(Isometry3d::new(place, turn), UVec2::splat(cells / 10 + 2), Vec2::splat(big), strong);
        }
    }
}

/// Metres between grid lines for a view this many metres high: about 40 lines.
pub fn grid_step(height: f32) -> f32 {
    10f32.powf((height / 40.0).max(0.001).log10().ceil()).max(0.01)
}

// ---------------------------------------------------------------------------
// The toolbar
// ---------------------------------------------------------------------------

/// One line of a dropdown: a radio button and its shortcut at the right.
fn radio_row(ui: &mut egui::Ui, on: bool, text: &str, shortcut: &str) -> bool {
    let clicked = ui
        .horizontal(|ui| {
            let clicked = ui.radio(on, text).clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(shortcut).small().color(theme::TEXT_DIM));
            });
            clicked
        })
        .inner;
    if clicked {
        ui.close_menu();
    }
    clicked
}

fn check_row(ui: &mut egui::Ui, on: &mut bool, text: &str) {
    ui.checkbox(on, text);
}

/// A check box row with its shortcut on the right.
fn check_row_with_keys(ui: &mut egui::Ui, on: &mut bool, text: &str, shortcut: &str) {
    ui.horizontal(|ui| {
        ui.checkbox(on, text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(shortcut).small().color(theme::TEXT_DIM));
        });
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().strong().color(theme::TEXT_DIM));
}

/// A dropdown button on the toolbar. Gives where it is.
fn dropdown<R>(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, hint: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::Rect {
    let response = ui.menu_button(text, |ui| {
        ui.set_min_width(DROPDOWN_WIDTH);
        add(ui)
    });
    response.response.on_hover_text(hint).rect
}

/// The toolbar's dropdowns' least width.
const DROPDOWN_WIDTH: f32 = 210.0;

/// The Show dropdown: what's drawn.
fn show_menu(ui: &mut egui::Ui, edited: &mut ViewportSettings) {
    // (Its rows' shortcuts are put at its right edge: no wider than it is.)
    ui.set_max_width(DROPDOWN_WIDTH);
    if ui.button("Back to Defaults").clicked() {
        edited.show = EditorShow::default();
        edited.engine_show = ShowFlags::default();
    }
    ui.separator();
    heading(ui, "EDITING");
    let show = &mut edited.show;
    check_row(ui, &mut show.grid, "Grid");
    check_row(ui, &mut show.selection, "Selection");
    check_row(ui, &mut show.bounds, "Bounds");
    heading(ui, "EDITOR SHAPES");
    check_row(ui, &mut show.lights, "Lights");
    check_row(ui, &mut show.sounds, "Sounds");
    check_row(ui, &mut show.volumes, "Volumes and zones");
    check_row(ui, &mut show.cameras, "Cameras");
    check_row(ui, &mut show.helpers, "Helpers");
    let keys = shortcuts::text(ui.ctx(), Command::ShowNavigation);
    check_row_with_keys(ui, &mut show.navigation, "Navigation", &keys);
    heading(ui, "WORLD");
    let engine = &mut edited.engine_show;
    check_row(ui, &mut engine.fog, "Fog");
    check_row(ui, &mut engine.sky, "Sky");
    check_row(ui, &mut engine.particles, "Particles");
    check_row(ui, &mut engine.wind, "Wind");
}

/// The View Mode dropdown: the view modes, and below them the Lighting Method
/// shown (`set`: the level's, which "Level Setting" shows).
fn view_mode_menu(ui: &mut egui::Ui, edited: &mut ViewportSettings, set: LightingMethod) {
    ui.set_max_width(VIEW_MODE_WIDTH);
    heading(ui, "VIEW MODE");
    let in_use = edited.lighting.unwrap_or(set);
    for mode in DrawMode::ALL {
        let keys = shortcuts::text(ui.ctx(), Command::DrawMode(mode));
        if radio_row(ui, edited.draw_mode == mode, &view_mode_name(mode, in_use), &keys) {
            edited.draw_mode = mode;
        }
    }
    ui.separator();
    heading(ui, "LIGHTING METHOD");
    let level = format!("Level Setting ({})", set.name());
    for (choice, text) in [(None, level.as_str())].into_iter().chain(LightingMethod::ALL.map(|m| (Some(m), m.name()))) {
        if radio_row(ui, edited.lighting == choice, text, "") {
            edited.lighting = choice;
        }
    }
    ui.label(egui::RichText::new("Not saved. The game uses the level's or the project's.").small().color(theme::TEXT_DIM));
}

/// The View Mode dropdown's width at most.
const VIEW_MODE_WIDTH: f32 = 250.0;

/// A view mode's name in the View Mode dropdown. Lit per pixel (`method`, the
/// one in use), Vertex Colors says it shows per-vertex lighting's data, not what
/// lights the picture, and Baked Lighting that it shows the lightmaps (and that
/// data on what has none); lit per vertex, Lightmap Texels that it's per pixel's. (The button keeps the short
/// name: it says "Per-pixel" after it when that's shown over the level's.)
fn view_mode_name(mode: DrawMode, method: LightingMethod) -> String {
    match (mode, method) {
        (DrawMode::VertexColors, LightingMethod::PerPixel) => format!("{} (per-vertex data)", mode.name()),
        (DrawMode::BakedLighting, LightingMethod::PerPixel) => format!("{} (lightmaps)", mode.name()),
        // Lightmaps are only per pixel's: per vertex everything is grey.
        (DrawMode::LightmapTexels, LightingMethod::PerVertex) => format!("{} (per-pixel only)", mode.name()),
        _ => mode.name().to_owned(),
    }
}

/// What the View Mode button says: the view mode, and the Lighting Method when
/// one is shown over the level's.
fn view_mode_text(settings: &ViewportSettings) -> String {
    let mode = format!("{}  {}", draw_icon(settings.draw_mode), settings.draw_mode.name());
    match settings.lighting {
        Some(LightingMethod::PerVertex) => format!("{mode}  ·  Per-vertex"),
        Some(LightingMethod::PerPixel) => format!("{mode}  ·  Per-pixel"),
        None => mode,
    }
}

/// What the Options menu says about the game's screen.
struct GameScreen {
    /// The game window's shape, in pixels.
    shape: UVec2,
    /// The game's render scale.
    scale: f32,
    playing: bool,
}

fn percent_text(scale: f32) -> String {
    format!("{:.0}%", scale * 100.0)
}

/// A line of text with a value grey at the right, as Unreal's menu summaries.
fn value_row(ui: &mut egui::Ui, text: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(value).color(theme::TEXT_DIM));
        });
    });
}

/// The Options menu's width, and its Render Scale submenu's.
const OPTIONS_WIDTH: f32 = 230.0;
const PERCENTAGE_WIDTH: f32 = 270.0;

/// The Options menu (Unreal's hamburger menu). Gives where its Screen
/// Percentage line is, for a submenu shown beside it. `forced`: shown without a
/// click (`--viewport-menu`), where egui doesn't draw a submenu's arrow.
fn options_menu(
    ui: &mut egui::Ui,
    game_view: &mut bool,
    take_screenshot: &mut bool,
    edited: &mut ViewportSettings,
    game: &GameScreen,
    forced: bool,
) -> egui::Rect {
    ui.set_min_width(OPTIONS_WIDTH);
    ui.set_max_width(OPTIONS_WIDTH);
    ui.horizontal(|ui| {
        ui.checkbox(game_view, "Hide Editor Shapes");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(shortcuts::text(ui.ctx(), Command::HideEditorShapes)).small().color(theme::TEXT_DIM));
        });
    });
    check_row(ui, &mut edited.show_fps, "Show FPS");
    ui.separator();
    let line = if forced {
        // As egui draws a submenu's line: its arrow at the right.
        ui.horizontal(|ui| {
            ui.label("Render Scale");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(icons::CARET_RIGHT));
        })
        .response
        .rect
    } else {
        ui.menu_button("Render Scale", |ui| screen_percentage_menu(ui, edited, game))
            .response
            .on_hover_text("How many of the viewport's pixels are drawn")
            .rect
    };
    ui.checkbox(&mut edited.preview_game, "Preview Game Resolution").on_hover_text(
        "Draw the view in the game window's shape, with bars around it, \
         and at the game's render scale (Project Settings), as the game will show it",
    );
    let (w, h) = (game.shape.x, game.shape.y);
    ui.label(
        egui::RichText::new(format!("      {w} × {h}, render scale {}", percent_text(game.scale)))
            .small()
            .color(theme::TEXT_DIM),
    );
    ui.separator();
    let shot = egui::Button::new("Screenshot").shortcut_text(shortcuts::text(ui.ctx(), Command::Screenshot));
    if ui.add(shot).clicked() {
        *take_screenshot = true;
        ui.close_menu();
    }
    line
}

/// Options > Render Scale, as Unreal's Screen Percentage: what it is now and why, and the
/// viewport's own override.
fn screen_percentage_menu(ui: &mut egui::Ui, edited: &mut ViewportSettings, game: &GameScreen) {
    ui.set_min_width(PERCENTAGE_WIDTH);
    ui.set_max_width(PERCENTAGE_WIDTH);
    let mode = if game.playing { EngineMode::Playing } else { EngineMode::Editing };
    let (now, from) = picture_scale(mode, game.scale, edited);
    heading(ui, "NOW");
    value_row(ui, "Render Scale", &percent_text(now));
    value_row(ui, "Set by", from.name());
    ui.separator();
    heading(ui, "VIEWPORT");
    let free = !game.playing && !edited.preview_game;
    ui.add_enabled_ui(free, |ui| {
        ui.checkbox(&mut edited.screen_percentage_override, "Custom");
        ui.add_enabled_ui(edited.screen_percentage_override, |ui| {
            ui.horizontal(|ui| {
                ui.label("Render Scale");
                let (low, high) = SCREEN_PERCENTAGE_RANGE;
                ui.add(egui::Slider::new(&mut edited.screen_percentage, low..=high).suffix("%").max_decimals(0));
            });
        });
    });
    ui.separator();
    heading(ui, "GAME");
    value_row(ui, "Render Scale", &percent_text(game.scale));
    ui.label(
        egui::RichText::new("Used while playing and by Preview Game Resolution")
            .small()
            .color(theme::TEXT_DIM),
    );
}

/// A menu shown open without a click, for screenshots (`--viewport-menu
/// options` or `screen-percentage`), drawn as egui draws a menu.
pub(crate) fn forced_menu<R>(ctx: &egui::Context, id: &str, at: egui::Pos2, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    egui::Area::new(egui::Id::new(id))
        .kind(egui::UiKind::Menu)
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            theme::menu_style(ui.style_mut());
            egui::Frame::menu(ui.style())
                .show(ui, add)
                .inner
        })
}

fn step_text(value: f32, unit: &str) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}{unit}")
}

/// A snap: a toggle showing its step, and a dropdown of steps beside it.
#[allow(clippy::too_many_arguments)]
fn snap_group(
    ui: &mut egui::Ui,
    icon: &str,
    on: &mut bool,
    step: &mut f32,
    steps: &[f32],
    unit: &str,
    what: &str,
    range: std::ops::RangeInclusive<f32>,
) {
    // Added right to left: the dropdown first.
    ui.menu_button(egui::RichText::new(step_text(*step, unit)).small(), |ui| {
        ui.set_min_width(150.0);
        heading(ui, &format!("{what} snap"));
        for value in steps {
            if radio_row(ui, *step == *value, &step_text(*value, unit), "") {
                *step = *value;
                *on = true;
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Custom");
            let field = egui::DragValue::new(step).range(range).speed(0.01).max_decimals(4).suffix(crate::number_field::shown_unit(ui, unit));
            if ui.add(field).changed() {
                *on = true;
            }
        });
    })
    .response
    .on_hover_text(format!("{what} step"));
    if theme::toggle(ui, *on, egui::RichText::new(icon).size(15.0), &format!("{what} snapping")).clicked() {
        *on = !*on;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn ui_viewport_toolbar(
    InMut(ui): InMut<egui::Ui>,
    mut state: ResMut<EditorState>,
    mut settings: ResMut<ViewportSettings>,
    mut gizmo: ResMut<GizmoSettings>,
    mut preferences: ResMut<Preferences>,
    mode: Res<State<EngineMode>>,
    user: Option<Res<UserSettings>>,
    monitors: Query<&Monitor, With<PrimaryMonitor>>,
    (project, environment, detached): (Option<Res<ProjectSettings>>, Option<Res<NosEnvironment>>, Option<Res<ViewDetached>>),
    // `--viewport-menu`: a menu shown open until a click.
    mut forced: Local<Option<Option<String>>>,
) {
    let ctx = &ui.ctx().clone();
    // Detached from the player, the view is the editor's, as while editing.
    let playing = *mode.get() == EngineMode::Playing && !view_detached(detached);
    // Changed only when something is picked, so it's saved only then.
    let mut edited = settings.clone();
    let mut edited_gizmo = *gizmo;
    // The camera speed is the person's (Preferences > Camera and Mouse).
    let mut camera = preferences.camera.clone();
    let forced = forced.get_or_insert_with(|| {
        let args = crate::screenshot::args();
        args.iter().position(|a| a == "--viewport-menu").and_then(|i| args.get(i + 1)).cloned()
    });
    let screen = user.map(|u| u.applied().clone()).unwrap_or_default();
    let desktop = monitors.iter().next().map_or(UVec2::ZERO, Monitor::physical_size);
    let game = GameScreen { shape: game_shape(&screen, desktop), scale: screen.render_scale, playing };
    let (mut game_view, mut take_screenshot) = (state.game_view, state.take_screenshot);
    let mut options_button = None;
    let mut view_mode_button = None;
    let mut show_button = None;
    // The level's Lighting Method, or the project's.
    let project_lighting = project.map_or_else(default, |p| p.rendering.lighting_method);
    let level_lighting = lighting_method_in_use(project_lighting, environment.and_then(|e| e.lighting_method), None);

    egui::TopBottomPanel::top("viewport_toolbar")
        .frame(egui::Frame::default().fill(theme::BG_BAR).inner_margin(egui::Margin::symmetric(6, 3)))
        .show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let options = ui.menu_button(egui::RichText::new(icons::LIST).size(15.0), |ui| {
                    options_menu(ui, &mut game_view, &mut take_screenshot, &mut edited, &game, false);
                });
                options_button = Some(options.response.on_hover_text("Options").rect);

                let view_text = format!("{}  {}", icons::PERSPECTIVE, edited.view.name());
                ui.add_enabled_ui(!playing, |ui| {
                    dropdown(ui, view_text, "Where the view looks from", |ui| {
                        heading(ui, "PERSPECTIVE");
                        let keys = |ui: &egui::Ui, view| shortcuts::text(ui.ctx(), Command::View(view));
                        if radio_row(ui, edited.view == ViewType::Perspective, "Perspective", &keys(ui, ViewType::Perspective)) {
                            edited.view = ViewType::Perspective;
                        }
                        heading(ui, "ORTHOGRAPHIC");
                        for view in &ViewType::ALL[1..] {
                            if radio_row(ui, edited.view == *view, view.name(), &keys(ui, *view)) {
                                edited.view = *view;
                            }
                        }
                        ui.separator();
                        ui.add_enabled_ui(!edited.view.is_ortho(), |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Field of View");
                                let unit = crate::number_field::shown_unit(ui, "°");
                                ui.add(egui::Slider::new(&mut edited.fov, 30.0..=120.0).suffix(unit).max_decimals(0));
                            });
                        });
                    });
                });

                let hint = "View mode: how surfaces are drawn, and the Lighting Method shown";
                let button = dropdown(ui, view_mode_text(&edited), hint, |ui| view_mode_menu(ui, &mut edited, level_lighting));
                view_mode_button = Some(button);

                let button = dropdown(ui, format!("{}  Show", icons::EYE), "What's drawn", |ui| show_menu(ui, &mut edited));
                show_button = Some(button);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let speed = format!("{}  {}", icons::VIDEO_CAMERA, camera.speed);
                    dropdown(ui, speed, "Camera speed (mouse wheel while flying; also in Edit > Preferences)", |ui| {
                        heading(ui, "CAMERA SPEED");
                        ui.add(egui::Slider::new(&mut camera.speed, CAMERA_SPEED_RANGE.0..=CAMERA_SPEED_RANGE.1));
                        heading(ui, "MULTIPLIER");
                        let (low, high) = SPEED_SCALE_RANGE;
                        ui.add(egui::Slider::new(&mut camera.speed_scale, low..=high).logarithmic(true).max_decimals(2));
                        ui.label(
                            egui::RichText::new(format!("{:.1} m/s", camera.fly_speed()))
                                .small()
                                .color(theme::TEXT_DIM),
                        );
                    });
                    ui.separator();
                    let snap = &mut edited.snapping;
                    snap_group(ui, icons::RESIZE, &mut snap.scale_on, &mut snap.scale_step, &SCALE_STEPS, "", "Scale", 0.001..=100.0);
                    snap_group(ui, icons::ANGLE, &mut snap.rotate_on, &mut snap.rotate_step, &ROTATE_STEPS, "°", "Rotation", 0.1..=180.0);
                    snap_group(ui, icons::GRID_FOUR, &mut snap.move_on, &mut snap.move_step, &MOVE_STEPS, " m", "Grid", 0.001..=1000.0);
                    ui.separator();
                    let world = edited_gizmo.orientation == GizmoOrientation::Global;
                    let (icon, hint) = if world {
                        (icons::GLOBE, "World: along the axes of the world")
                    } else {
                        (icons::CUBE, "Local: along the object's own axes")
                    };
                    let hint = shortcuts::with_keys(ui.ctx(), hint, Command::WorldOrLocal);
                    if theme::toggle(ui, false, egui::RichText::new(icon).size(15.0), &hint).clicked() {
                        edited_gizmo.orientation = if world { GizmoOrientation::Local } else { GizmoOrientation::Global };
                    }
                    ui.separator();
                    for (kind, icon, hint, command) in [
                        (GizmoModeKind::Scale, icons::RESIZE, "Scale", Command::ScaleTool),
                        (GizmoModeKind::Rotate, icons::ARROW_CLOCKWISE, "Rotate", Command::RotateTool),
                        (GizmoModeKind::Translate, icons::ARROWS_OUT_CARDINAL, "Move", Command::MoveTool),
                    ] {
                        let on = edited_gizmo.kind == kind;
                        let hint = shortcuts::with_keys(ui.ctx(), hint, command);
                        if theme::toggle(ui, on, egui::RichText::new(icon).size(15.0), &hint).clicked() {
                            edited_gizmo.kind = kind;
                        }
                    }
                });
            });
        });

    if let (Some("view-mode"), Some(button)) = (forced.as_deref(), view_mode_button) {
        let shown = forced_menu(ctx, "forced_viewport_view_mode", button.left_bottom() + egui::vec2(0.0, 2.0), |ui| {
            ui.set_min_width(DROPDOWN_WIDTH);
            view_mode_menu(ui, &mut edited, level_lighting)
        });
        if ctx.input(|i| i.pointer.any_pressed()) && !shown.response.hovered() {
            *forced = None;
        }
    } else if let (Some("show"), Some(button)) = (forced.as_deref(), show_button) {
        let shown = forced_menu(ctx, "forced_viewport_show", button.left_bottom() + egui::vec2(0.0, 2.0), |ui| {
            ui.set_min_width(DROPDOWN_WIDTH);
            show_menu(ui, &mut edited)
        });
        if ctx.input(|i| i.pointer.any_pressed()) && !shown.response.hovered() {
            *forced = None;
        }
    } else if let (Some(menu), Some(button)) = (forced.clone(), options_button) {
        let shown = forced_menu(ctx, "forced_viewport_options", button.left_bottom() + egui::vec2(0.0, 2.0), |ui| {
            options_menu(ui, &mut game_view, &mut take_screenshot, &mut edited, &game, true)
        });
        let mut over = shown.response.hovered();
        if menu == "render-scale" || menu == "screen-percentage" { // old name
            let at = egui::pos2(shown.response.rect.right() + 2.0, shown.inner.top() - 6.0);
            let sub = forced_menu(ctx, "forced_viewport_percentage", at, |ui| screen_percentage_menu(ui, &mut edited, &game));
            over |= sub.response.hovered();
        }
        if ctx.input(|i| i.pointer.any_pressed()) && !over {
            *forced = None;
        }
    }
    if game_view != state.game_view {
        state.game_view = game_view;
    }
    if take_screenshot && !state.take_screenshot {
        state.take_screenshot = true;
    }

    camera.clamp();
    if camera != preferences.camera {
        preferences.camera = camera;
    }
    let (low, high) = SCREEN_PERCENTAGE_RANGE;
    edited.screen_percentage = edited.screen_percentage.clamp(low, high);
    settings.set_if_neq(edited);
    gizmo.set_if_neq(edited_gizmo);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_is_drawn_at_the_viewports_size() {
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin)
            .insert_state(EngineMode::Editing)
            .insert_resource(EditorState { viewport_pixels: UVec2::new(2400, 1300), ..default() })
            .insert_resource({
                let mut settings = UserSettings::default();
                settings.choose(|s| s.render_scale = 0.5);
                settings.apply();
                settings
            })
            .init_resource::<ViewportSettings>()
            .insert_resource(NosRenderTarget {
                image: Handle::default(),
                size: UVec2::new(1280, 720),
                shown_at: UVec2::new(1280, 720),
                scale: 1.0,
                screen: Handle::default(),
            })
            .add_systems(Update, fit_picture);
        app.update();
        let target = app.world().resource::<NosRenderTarget>();
        assert_eq!((target.shown_at, target.scale), (UVec2::new(2400, 1300), 1.0), "sharp while editing");
        assert_eq!(app.world().resource::<EditorState>().picture_shape, None, "filling the viewport");
        // Playing, the game's scale; sharp again while detached from the player.
        app.add_plugins(nos_engine::detached_view::DetachedViewPlugin).insert_state(EngineMode::Playing);
        app.world_mut().spawn((nos_engine::player::PlayerCamera, Camera::default(), GlobalTransform::default()));
        app.update();
        assert_eq!(app.world().resource::<NosRenderTarget>().scale, 0.5);
        nos_engine::detached_view::detach_view(app.world_mut());
        app.update();
        assert_eq!(app.world().resource::<NosRenderTarget>().scale, 1.0);
        nos_engine::detached_view::return_to_player(app.world_mut());
        app.insert_state(EngineMode::Editing);

        // Preview Game Resolution: the game window's shape and render scale.
        app.world_mut().resource_mut::<ViewportSettings>().preview_game = true;
        app.update();
        assert_eq!(app.world().resource::<EditorState>().picture_shape, Some(UVec2::new(1600, 900)));
        assert_eq!(app.world().resource::<NosRenderTarget>().scale, 0.5, "the game's render scale while editing");
        app.world_mut().resource_mut::<ViewportSettings>().preview_game = false;
        app.update();
        assert_eq!(app.world().resource::<EditorState>().picture_shape, None);
        assert_eq!(app.world().resource::<NosRenderTarget>().scale, 1.0, "sharp again");

        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<NosRenderTarget>().scale, 0.5, "the game's render scale in Play");
    }

    #[test]
    fn the_screen_percentage_comes_from_the_right_place() {
        let mut viewport = ViewportSettings::default();
        let editing = EngineMode::Editing;
        assert_eq!(picture_scale(editing, 0.4, &viewport), (1.0, ScaleFrom::Editor), "sharp by default (rule 15)");
        viewport.screen_percentage_override = true;
        viewport.screen_percentage = 50.0;
        assert_eq!(picture_scale(editing, 0.4, &viewport), (0.5, ScaleFrom::Override));
        viewport.screen_percentage = 1.0;
        assert_eq!(picture_scale(editing, 0.4, &viewport).0, 0.1, "kept in range");
        viewport.preview_game = true;
        assert_eq!(picture_scale(editing, 0.4, &viewport), (0.4, ScaleFrom::GamePreview), "the preview wins");
        assert_eq!(picture_scale(EngineMode::Playing, 0.4, &viewport), (0.4, ScaleFrom::Playing));
        viewport.preview_game = false;
        assert_eq!(picture_scale(EngineMode::Playing, 0.4, &viewport), (0.4, ScaleFrom::Playing), "the game's in Play");
    }

    #[test]
    fn the_preview_has_the_game_windows_shape() {
        let mut screen = ScreenSettings { resolution: UVec2::new(1280, 1024), ..default() };
        let desktop = UVec2::new(2560, 1080);
        assert_eq!(game_shape(&screen, desktop), UVec2::new(1280, 1024), "a window: its size");
        screen.window_mode = WindowMode::Fullscreen;
        assert_eq!(game_shape(&screen, desktop), UVec2::new(1280, 1024), "full screen: the mode chosen");
        screen.window_mode = WindowMode::Borderless;
        assert_eq!(game_shape(&screen, desktop), desktop, "borderless: the monitor's own");
        assert_eq!(game_shape(&screen, UVec2::ZERO), UVec2::new(1280, 1024), "no monitor known");
    }

    #[test]
    fn bars_go_where_the_shapes_differ() {
        let wide = Vec2::new(2000.0, 900.0);
        assert_eq!(letterbox(wide, UVec2::new(1600, 900)), (Vec2::new(200.0, 0.0), Vec2::new(1600.0, 900.0)), "at the sides");
        let tall = Vec2::new(1000.0, 1000.0);
        assert_eq!(letterbox(tall, UVec2::new(1920, 1080)), (Vec2::new(0.0, 218.0), Vec2::new(1000.0, 563.0)), "above and below");
        let same = Vec2::new(1280.0, 720.0);
        assert_eq!(letterbox(same, UVec2::new(1920, 1080)), (Vec2::ZERO, same), "no bars");
        assert_eq!(letterbox(same, UVec2::ZERO), (Vec2::ZERO, same), "no shape: the whole area");
    }

    #[test]
    fn snapping_follows_the_tool() {
        let snap = Snapping { move_on: true, rotate_on: false, scale_on: true, ..default() };
        assert!(snap.on_for(GizmoModeKind::Translate));
        assert!(!snap.on_for(GizmoModeKind::Rotate));
        assert!(snap.on_for(GizmoModeKind::Scale));
    }

    #[test]
    fn settings_are_kept_and_read_back() {
        let mut settings = ViewportSettings {
            draw_mode: DrawMode::LightingOnly,
            view: ViewType::Top,
            ..default()
        };
        settings.snapping.rotate_step = 45.0;
        settings.engine_show.fog = false;
        settings.show.bounds = true;
        settings.preview_game = true;
        settings.screen_percentage_override = true;
        settings.screen_percentage = 60.0;
        settings.lighting = Some(LightingMethod::PerPixel);
        let text = ron::ser::to_string(&settings).unwrap();
        let back: ViewportSettings = ron::from_str(&text).unwrap();
        // The view type isn't kept: the editor opens in perspective. Nor the
        // Lighting Method shown to compare: the level's look is the level's.
        assert_eq!(back, ViewportSettings { view: ViewType::Perspective, lighting: None, ..settings });
        // Settings from before a field was added still load.
        // The camera speed it kept before Preferences is left to them.
        let old: ViewportSettings = ron::from_str("(camera_speed: 2, speed_scale: 1.5, fov: 70.0)").unwrap();
        assert_eq!(old.fov, 70.0);
        let old: ViewportSettings = ron::from_str("(camera_speed: 2)").unwrap();
        assert_eq!(old.fov, GAME_FOV);
        assert!(!old.preview_game && !old.screen_percentage_override && old.screen_percentage == 100.0, "sharp, no preview");
    }

    #[test]
    fn the_lighting_method_shown_goes_to_the_engine_and_back() {
        let mut app = App::new();
        app.init_resource::<ViewportSettings>()
            .init_resource::<DrawMode>()
            .init_resource::<ShowFlags>()
            .init_resource::<LightingMethodOverride>()
            .add_systems(Update, apply_draw_settings);
        app.update();
        assert_eq!(app.world().resource::<LightingMethodOverride>().0, None, "the level's");
        app.world_mut().resource_mut::<ViewportSettings>().lighting = Some(LightingMethod::PerPixel);
        app.update();
        assert_eq!(app.world().resource::<LightingMethodOverride>().0, Some(LightingMethod::PerPixel));
        let settings = app.world().resource::<ViewportSettings>();
        assert!(view_mode_text(settings).ends_with("Per-pixel"), "the button says so");
        app.world_mut().resource_mut::<ViewportSettings>().lighting = None;
        app.update();
        assert_eq!(app.world().resource::<LightingMethodOverride>().0, None);
        assert!(!view_mode_text(app.world().resource::<ViewportSettings>()).contains('·'));
    }

    #[test]
    fn per_vertex_view_modes_say_so_when_lit_per_pixel() {
        use LightingMethod::*;
        for method in LightingMethod::ALL {
            assert_eq!(view_mode_name(DrawMode::Lit, method), "Lit");
            assert_eq!(view_mode_name(DrawMode::LightingOnly, method), "Lighting Only", "per pixel's own light");
        }
        assert_eq!(view_mode_name(DrawMode::BakedLighting, PerVertex), "Baked Lighting");
        assert_eq!(view_mode_name(DrawMode::BakedLighting, PerPixel), "Baked Lighting (lightmaps)");
        assert_eq!(view_mode_name(DrawMode::LightmapTexels, PerPixel), "Lightmap Texels");
        assert_eq!(view_mode_name(DrawMode::LightmapTexels, PerVertex), "Lightmap Texels (per-pixel only)");
        assert_eq!(view_mode_name(DrawMode::VertexColors, PerPixel), "Vertex Colors (per-vertex data)");
    }

    /// The View Mode dropdown's texts, drawn once in a headless egui.
    #[test]
    fn the_view_mode_dropdown_offers_the_lighting_methods() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut settings = ViewportSettings::default();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| view_mode_menu(ui, &mut settings, LightingMethod::PerVertex));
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
        for text in ["VIEW MODE", "Lit", "LIGHTING METHOD", "Level Setting (Per-vertex lighting)", "Per-vertex lighting", "Per-pixel lighting", "Baked Lighting"] {
            assert!(texts.iter().any(|t| t == text), "{text} in {texts:?}");
        }
        assert_eq!(settings, ViewportSettings::default(), "drawing changes nothing");

        // Lit per pixel, the view modes of the per-vertex data and the lightmaps say so.
        settings.lighting = Some(LightingMethod::PerPixel);
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| view_mode_menu(ui, &mut settings, LightingMethod::PerVertex));
        });
        let shown = |text: &str| {
            output.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::Shape::Text(t) if t.galley.text() == text))
        };
        assert!(shown("Baked Lighting (lightmaps)") && shown("Vertex Colors (per-vertex data)"));
    }

    #[test]
    fn orthographic_views_leave_out_fog_and_sky() {
        let mut settings = ViewportSettings { draw_mode: DrawMode::Unlit, ..default() };
        assert_eq!(settings.engine_draw(), (DrawMode::Unlit, ShowFlags::default()));
        settings.view = ViewType::Front;
        let (_, show) = settings.engine_draw();
        assert!(!show.fog && !show.sky && show.particles);
    }

    #[test]
    fn grid_lines_spread_when_zoomed_out() {
        assert_eq!(grid_step(20.0), 1.0);
        assert_eq!(grid_step(40.0), 1.0);
        assert_eq!(grid_step(300.0), 10.0);
        assert_eq!(grid_step(3.0), 0.1);
    }

    #[test]
    fn views_look_along_their_axis_and_back() {
        for view in &ViewType::ALL[1..] {
            let (dir, up) = view.looking().unwrap();
            assert_eq!(dir.dot(up), 0.0, "{view:?}");
            assert_eq!(ViewType::from_name(&view.name().to_lowercase()), Some(*view));
        }
        assert_eq!(ViewType::Top.looking().unwrap().0, Vec3::NEG_Y);
    }

    #[test]
    fn views_and_lens_follow_the_settings() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).init_resource::<ViewportSettings>().init_resource::<ShownView>().add_systems(Update, apply_view);
        let start = Transform::from_xyz(0.0, 2.0, 10.0).looking_at(Vec3::new(0.0, 2.0, 0.0), Vec3::Y);
        let camera = app
            .world_mut()
            .spawn((start, Projection::from(PerspectiveProjection::default()), EditorCamera::from_transform(&start)))
            .id();
        app.update();
        app.world_mut().resource_mut::<ViewportSettings>().view = ViewType::Top;
        app.update();
        let transform = *app.world().get::<Transform>(camera).unwrap();
        assert!(transform.forward().abs_diff_eq(Vec3::NEG_Y, 1e-4));
        // Above what the perspective camera looked at, 10 m ahead of it.
        let pivot = transform.translation + transform.forward() * ORTHO_BACK;
        assert!(pivot.abs_diff_eq(Vec3::new(0.0, 2.0, 0.0), 1e-3), "{pivot}");
        assert!(matches!(app.world().get::<Projection>(camera), Some(Projection::Orthographic(_))));

        app.world_mut().resource_mut::<ViewportSettings>().view = ViewType::Perspective;
        app.update();
        assert_eq!(*app.world().get::<Transform>(camera).unwrap(), start, "back where it was");
        assert!(matches!(app.world().get::<Projection>(camera), Some(Projection::Perspective(_))));
    }
}
