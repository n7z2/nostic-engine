//! Screenshots, and the flags that set the editor up for one.
//!
//! * **F12** saves the game view (the screen: the game camera's picture and,
//!   while playing, the screen widgets over it) to `screenshots/game-<time>.png`.
//! * `cargo run -p editor -- --screenshot out.png [--frames N]` waits N frames
//!   (default 90, so the scene can settle) and for the light to be baked (it
//!   bakes in the background: `nos_engine::bake::BakeStatus`; not with
//!   `--no-light-wait`, to see the bake's toast), saves, and quits.
//!   Handy for checking visuals from a terminal or in CI.
//! * `--ui-screenshot out.png [--frames N]` saves the whole editor window
//!   instead, panels included, at the window's size in real pixels.
//! * `--save-level FILE` saves the current level at frame 60 (testing; at
//!   another with `FILE@frame`).
//! * `--pick X,Y` simulates a viewport click at render-target pixel X,Y
//!   (at frame 60; at another with `X,Y@frame`), to test selection without a mouse.
//! * `--light-shapes` keeps the shapes of lights in the picture.
//! * `--press "G@150,Ctrl+Z@200"` presses those keys at those frames (60
//!   without an `@`), and `--drag "x,y,dx,dy@frame"` drags with the left
//!   button from x,y by dx,dy (logical pixels: the saved picture's divided by
//!   Windows' display scale, 1.25 at 125%) over a second, as a hand would
//!   (`--drag "Tube length,200,0@250"`: from that Properties row's name, which
//!   drags its number; `"Size/X,60,0@250"`: that row's X number):
//!   through the window's own input. With the engine's `--frame-times FILE`,
//!   a hidden run that times what they do (`frame_timing`).
//! * `--hover X,Y` puts the mouse there in the window (logical pixels as
//!   `--drag`'s, from frame 60, or another with `X,Y@frame`), to see what
//!   hovering shows (a tooltip: take the picture 90 frames later).
//! * `--right-click X,Y@frame` clicks there with the right button, to see the
//!   menu it opens, and `--click X,Y@frame` with the left, to choose from it
//!   (`--drag` by 0,0 holds the button too long to count as a click on a menu).
//! * `--scroll X,Y,LINES@frame` turns the mouse wheel there by that many lines
//!   (more than 0 down a panel, as a wheel turned towards you), to see what's
//!   further down Properties or another panel.
//!
//! The flags below act at frame 60 and are named after the editor's own names
//! (rule 15). Menus and dropdowns they open stay open until a click.
//!
//! * **Scene:** `--select "Lamp"` selects objects by name (several: "Fridge,Sofa"),
//!   `--open "Lights,Props"` opens those folders; `--component "Hum"` then chooses
//!   that component of the (first) selected object in Properties' Components list.
//! * **Properties:** `--scale-lock` turns on Transform > Scale's padlock (Keep
//!   Proportions); `--properties-menu "Mass"` shows the right-click menu of the
//!   first row with that name, `--properties-section-menu "Transform"` that of a
//!   section's title, `--properties-scroll "Swing"` scrolls till that section is at
//!   the top; `--properties-search "object"` types that into Search
//!   settings, `--properties-only-changed` turns on Only Changed Settings,
//!   `--properties-settings` opens its settings dropdown;
//!   `--properties-pin "Transform/Location,Game Class > Lamp/Range"` pins those
//!   rows (section/name) for the run; `--properties-picker "texture"` opens that
//!   asset picker's dropdown (`texture`, `model`, `video`, `sky_picture`,
//!   `particle_picture`, `sound placed`, `sound hit`, `sound footsteps`; an
//!   object picker's: `tv_camera`; an event call's event: `event class.<field>`, or
//!   `event class.<field>,0` for one of a list), `--properties-eyedropper "tv_camera"` turns
//!   on that object picker's Pick in the viewport; `--properties-colour
//!   "light_colour"` opens that colour row's picker (`material_colour`,
//!   `sky_above`, `particles_first`, `fog_colour`..., the ids in `details`);
//!   `--properties-item-menu "tags,1"` opens the dropdown (Insert, Delete,
//!   Duplicate) of that list's item (`array_field`; a class field's list is
//!   `class.<field>`: `"class.lines,3"`; a game component's map's entry too:
//!   Delete, Duplicate), `--properties-unfold "class.stops,0,2"` unfolds those
//!   items of a list of structs (or entries of a map of structs).
//! * **Assets / Asset Tray:** `--folder "Meshes/Props"` opens a folder,
//!   `--asset-menu "Meshes/sofa.glb"` shows the right-click menu of a file or
//!   folder and `--delete-asset "Meshes/sofa.glb"` its Delete from Assets
//!   window, with what uses it (nothing is deleted unless a button is
//!   clicked); `--open-asset "Items/Tape.data.ron"` opens that data file or model
//!   in its tab (several with commas: the last is shown); for a model, `--model-show
//!   "solid,bones"` shows those of its Show menu and no others (floor, solid, bounds,
//!   triangles, bones, points), `--model-choose "Head"` chooses the point, part or bone of
//!   that name and `--model-try "Meshes/hat.glb"` tries that model on it, `--model-clip
//!   "Walk,0.4"` shows it in that clip at 0.4 seconds (then `--model-choose` finds its
//!   events too); for a texture, `--texture-mipmap 2` shows that smaller copy,
//!   `--texture-zoom 800` zooms till a pixel of it takes 8 points and `--texture-channels
//!   "rgb"` shows only those channels; for a sound, `--sound-view "1.5,2.5"` shows those
//!   seconds and `--sound-play 0.4` plays it from there (round its loop region; nothing is
//!   heard in a hidden run, the marker moves); for Animation States, `--states-values
//!   "Speed=2,Hurt=1"` sets the preview's values and `--states-choose "Moving"` (or
//!   `"Idle > Moving"`, `"Any State > Flinch"`) chooses that state or transition in its list;
//!   for a sequence (in the Timeline), `--timeline-time 1.5` puts the playhead there and
//!   `--timeline-choose "Camera Cuts,1"` chooses that track's second key (an object's
//!   track: `"Lamp/Events,0"`); `--import-settings "Meshes/sofa.glb"` shows that asset's import
//!   settings in their tab, `--import "C:/a/chair.glb,C:/a/wood.png"` imports those
//!   files into the folder that's open (with a question where a name is taken; run it on
//!   a copy of a project), `--reimport "Meshes/sofa.glb"` is Reimport in its menu;
//!   `--asset-tray` opens the Asset Tray (so do those three when
//!   Assets isn't docked, until a click elsewhere); `--tray-size 900x320` gives
//!   it that size and `--tray-auto-hide` ticks its Auto-hide (for this run).
//!   C++ Classes is `--folder "C++ Classes"`, a class in it `--asset-menu
//!   "C++ Classes/Door"`.
//! * **Console:** `--console-search "door"` types that in its search box,
//!   `--console-filter "warnings,errors"` leaves only those shown and `--console-type
//!   "sta"` types that in its command line, which has the keys (open it with
//!   `--open-tab Console`); the engine's `--run-commands "stats fps,help@90"` runs
//!   commands at those frames, as typed (`console_tab`).
//! * **Tabs and the top bar:** `--float-tab "Properties"` floats tabs in windows
//!   of their own, `--close-tab "Scene"` closes them and `--open-tab "Assets"`
//!   opens them as the Window menu does (several: "Properties,Timeline");
//!   `--menu file` (edit, window, tools, build, select, object, help) opens that
//!   menu as a click would (`--window-menu`: Window); `--top-bar-menu select`
//!   (create, play-options) opens that dropdown of the top bar. Screenshot runs
//!   start from the default layout and don't save it (`layout`).
//!   `--project-settings levels` (or `description`, `input`) opens Edit > Project
//!   Settings at that section; `--project-settings-listen Player/Jump` has the
//!   first key box of that context's action wait for a key, as a click would;
//!   `--project-settings-search vsync` types that in its search box.
//!   `--preferences camera` (`interface`, `autosave`, `startup`) opens Edit >
//!   Preferences at that section, `--preferences-search units` types in its
//!   search box, `--preferences-row "Startup Level"` opens that row's
//!   dropdown; `--interface-size 150` draws the editor at that size for the
//!   run (screenshot runs otherwise use the default preferences), `--shortcut
//!   "Save Level=Ctrl+Shift+K"` gives a command those keys for the run;
//!   `--preferences shortcuts --preferences-listen "Save Level"` has that
//!   command's first key box wait for keys, `--preferences-press "Ctrl+D"`
//!   then gives it those keys as if pressed (another command's: the warning).
//! * **Viewport:** `--preview-game` turns on Preview Game Resolution and
//!   `--render-scale 50` Options > Render Scale > Custom, for this run only;
//!   `--lighting per-pixel` (or `per-vertex`) shows that Lighting Method (View
//!   Mode > Lighting Method); `--viewport-menu options` (or `render-scale`, with
//!   its submenu, `view-mode` or `show`) shows that menu open (`viewport`).
//! * `--play` presses Play, to see the game's own classes at work: its widgets
//!   over the view, what they say; `--simulate` presses Simulate. `--play-in "In
//!   Its Own Program"` is that line of Play's options for the run: `--press
//!   "Alt+P@90"` then starts that program, which takes `--own-program-picture FILE`
//!   of its window and closes (hidden too; without it, it isn't started).
//!   `--play-in "In a New Window"` and the same keys open that window, hidden too:
//!   `--game-window-picture FILE` saves it as well, just before `--ui-screenshot`'s,
//!   and `--window-focus "editor@200,game@260"` gives the one or the other window
//!   the keyboard at those frames, as if clicked in the taskbar.
//!   `--bake-lighting` runs Build > Bake
//!   Lighting, `--hot-reload` Build > Hot Reload (at frame 30, so `--play`
//!   plays with the game's C++ loaded again), `--build-cpp` Build > Build C++
//!   (at frame 30: take the picture later to see it built, or failed, with
//!   Messages), `--build-question` shows the question a missing game library
//!   asks as the editor starts (never asked otherwise in these runs; nothing
//!   is built unless Build is clicked), `--messages-output` shows Messages'
//!   Output (everything the build said), `--new-cpp-class [Name]` opens Tools >
//!   New C++ Class (with that name typed), `--create-cpp-class Name[,Pawn]`
//!   makes that class at frame 30 as its Create Class does (its files, then
//!   Build C++: run it on a copy of a game), and `--toasts` shows one toast of
//!   each kind (information, pending, success, fail) with texts the editor
//!   uses (`toast`).
//!
//! The flags' names before the editor had its own (`--details-menu`,
//! `--content-drawer`...) still work for a while, with a warning: [`OLD_FLAGS`].
//!
//! Bevy captures a frame before egui draws the panels. So for the whole window,
//! what egui is about to draw is copied to a second target, which is captured.
//! It follows the window's size in real pixels and draws at its display scale.

use std::path::{Path, PathBuf};

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::{
        gpu_readback::{Readback, ReadbackComplete},
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
        view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
    },
    window::PrimaryWindow,
};
use bevy_egui::{
    EguiContextSettings, EguiContexts, EguiPostUpdateSet, EguiRenderOutput, EguiRenderToImage,
};
use nos_engine::{game_window::OwnWindow, prelude::NosRenderTarget};

pub struct ScreenshotPlugin;

/// The flags' names before the editor had its own (rule 15, roadmap item 21),
/// each with the name it has now. The old ones still work for a while: they
/// are read as the new, with a warning.
pub(crate) const OLD_FLAGS: [(&str, &str); 16] = [
    ("--content-drawer", "--asset-tray"), // old name
    ("--drawer-size", "--tray-size"), // old name
    ("--drawer-auto-hide", "--tray-auto-hide"), // old name
    ("--details-menu", "--properties-menu"), // old name
    ("--details-section-menu", "--properties-section-menu"), // old name
    ("--details-search", "--properties-search"), // old name
    ("--details-only-modified", "--properties-only-changed"), // old name
    ("--details-settings", "--properties-settings"), // old name
    ("--details-favourite", "--properties-pin"), // old name
    ("--details-picker", "--properties-picker"), // old name
    ("--details-eyedropper", "--properties-eyedropper"), // old name
    ("--details-colour", "--properties-colour"), // old name
    ("--details-element-menu", "--properties-item-menu"), // old name
    ("--toolbar-menu", "--top-bar-menu"), // old name
    ("--screen-percentage", "--render-scale"), // old name
    ("--build-lighting", "--bake-lighting"), // old name
];

/// The editor's command line, with the old flag names ([`OLD_FLAGS`]) read as
/// the new. Every editor flag is read from this.
pub(crate) fn args() -> Vec<String> {
    renamed(std::env::args())
}

/// `args` with each old flag name given its new one; values are left alone.
fn renamed(args: impl IntoIterator<Item = String>) -> Vec<String> {
    args.into_iter()
        .map(|arg| OLD_FLAGS.iter().find(|(old, _)| *old == arg).map_or(arg, |(_, new)| (*new).to_owned()))
        .collect()
}

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        for arg in std::env::args() {
            if let Some((old, new)) = OLD_FLAGS.iter().find(|(old, _)| *old == arg) {
                warn!("{old} is now called {new}; the old name will stop working");
            }
        }
        app.insert_resource(AutoScreenshot::from_args())
            .add_systems(Update, (screenshot_hotkey, auto_screenshot, simulated_input.after(auto_screenshot)));
        if std::env::args().any(|a| a == "--ui-screenshot") {
            app.add_systems(Startup, set_up_mirror).add_systems(
                PostUpdate,
                mirror_panels
                    .after(EguiPostUpdateSet::ProcessOutput)
                    .before(EguiPostUpdateSet::PostProcessOutput),
            );
        }
    }
}

/// A picture the panels are drawn into as well.
#[derive(Component)]
struct Mirror;

fn set_up_mirror(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    let Ok(window) = windows.single() else { return };
    let size = Extent3d {
        width: window.physical_width(),
        height: window.physical_height(),
        depth_or_array_layers: 1,
    };
    let mut image = Image::new_fill(
        size,
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Bgra8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT;
    let scale = EguiContextSettings { scale_factor: window.scale_factor(), ..default() };
    commands.spawn((Mirror, EguiRenderToImage::new(images.add(image)), scale));
}

/// Copies what egui is about to draw in the window to the mirror, which keeps
/// the window's size in real pixels and its display scale (the window is
/// resized after startup by `--window`, and at a display scale other than 1
/// egui draws in points, not pixels).
fn mirror_panels(
    window: Query<(&Window, &EguiRenderOutput, &EguiContextSettings), (With<PrimaryWindow>, Without<Mirror>)>,
    mut mirror: Query<(&mut EguiRenderOutput, &mut EguiContextSettings, &EguiRenderToImage), With<Mirror>>,
    mut images: ResMut<Assets<Image>>,
) {
    let (Ok((window, output, window_egui)), Ok((mut copy, mut settings, target))) = (window.single(), mirror.single_mut()) else {
        return;
    };
    *copy = output.clone();
    // The display's scale times the editor's own (Preferences > Interface Size).
    let scale = window.scale_factor() * window_egui.scale_factor;
    if settings.scale_factor != scale {
        settings.scale_factor = scale;
    }
    // A minimised window has no size; the mirror keeps the last one.
    let size = window.physical_size();
    if size.min_element() > 0 && images.get(&target.handle).is_some_and(|image| image.size() != size) {
        if let Some(image) = images.get_mut(&target.handle) {
            image.resize(Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 });
        }
    }
}

fn save_pixels(data: &[u8], size: UVec2, path: &Path) -> Result<(), String> {
    // Rows may have padding at the end.
    let row = data.len() / size.y.max(1) as usize;
    let pixels = data.chunks(row).flat_map(|row| &row[..size.x as usize * 4]).copied().collect();
    let size = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let image = Image::new(
        size,
        TextureDimension::D2,
        pixels,
        TextureFormat::Bgra8UnormSrgb,
        RenderAssetUsages::default(),
    );
    let image = image.try_into_dynamic().map_err(|e| e.to_string())?;
    image.to_rgb8().save(path).map_err(|e| e.to_string())
}

#[derive(Resource, Debug, Default)]
struct AutoScreenshot {
    path: Option<PathBuf>,
    frames: u32,
    elapsed: u32,
    requested: bool,
    /// When the picture was first due while the light was still being baked.
    due: Option<std::time::Instant>,
    /// `--no-light-wait`: taken at its frame, baked or not.
    no_light_wait: bool,
    pick: Option<(Vec2, u32)>,
    /// `--save-level`: the file, and the frame.
    save_level: Option<(PathBuf, u32)>,
    folder: Option<String>,
    select: Option<String>,
    /// `--component`: a component of the selected object to show in Properties.
    component: Option<String>,
    open: Option<String>,
    asset_menu: Option<String>,
    delete_asset: Option<String>,
    open_asset: Option<String>,
    /// `--model-show`, `--model-choose`, `--model-try` and `--model-clip`.
    model: [Option<String>; 4],
    /// `--texture-mipmap`, `--texture-zoom` and `--texture-channels`.
    texture: [Option<String>; 3],
    /// `--sound-view` and `--sound-play`.
    sound: [Option<String>; 2],
    /// `--states-values` and `--states-choose`.
    states: [Option<String>; 2],
    /// `--material-preview`, `--material-lighting` and `--material-block` (the block chosen
    /// in a material of blocks, by its id).
    material: [Option<String>; 3],
    /// `--timeline-time` and `--timeline-choose`.
    timeline: [Option<String>; 2],
    import_settings: Option<String>,
    import: Option<String>,
    reimport: Option<String>,
    float_tab: Option<String>,
    close_tab: Option<String>,
    open_tab: Option<String>,
    asset_tray: bool,
    tray_size: Option<String>,
    tray_auto_hide: bool,
    play: bool,
    simulate: bool,
    bake_lighting: bool,
    hot_reload: bool,
    build_cpp: bool,
    messages_output: bool,
    /// `--new-cpp-class`, and the name after it.
    new_cpp_class: Option<Option<String>>,
    create_cpp_class: Option<String>,
    toasts: bool,
    scale_lock: bool,
    properties_menu: Option<String>,
    properties_section_menu: Option<String>,
    /// `--properties-scroll`: the section scrolled to.
    properties_scroll: Option<String>,
    properties_search: Option<String>,
    properties_only_changed: bool,
    properties_settings: bool,
    properties_pins: Option<String>,
    properties_picker: Option<String>,
    properties_eyedropper: Option<String>,
    properties_colour: Option<String>,
    properties_item_menu: Option<String>,
    /// `--properties-unfold`: the list's items unfolded.
    properties_unfold: Option<String>,
    project_settings: Option<String>,
    project_settings_listen: Option<String>,
    project_settings_row: Option<String>,
    project_settings_search: Option<String>,
    preferences: Option<String>,
    preferences_row: Option<String>,
    preferences_search: Option<String>,
    preferences_listen: Option<String>,
    preferences_press: Option<String>,
    hover: Option<(Vec2, u32)>,
    right_click: Option<(Vec2, u32)>,
    click: Option<(Vec2, u32)>,
    /// `--scroll`: where, how many lines down, and the frame.
    scroll: Option<(Vec2, f32, u32)>,
    /// `--press`: keys, and the frame they're pressed at.
    presses: Vec<(crate::shortcuts::Chord, u32)>,
    /// `--window-focus`: to the game's own window or not, and the frame.
    window_focus: Vec<(bool, u32)>,
    /// `--game-window-picture`, until it's saved.
    game_window_picture: Option<PathBuf>,
    /// `--drag`: from, by, and the frame it starts at.
    drag: Option<(DragFrom, Vec2, u32)>,
}

impl AutoScreenshot {
    fn from_args() -> Self {
        let args = args();
        let value_after = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        Self {
            path: value_after("--ui-screenshot").or(value_after("--screenshot")).map(PathBuf::from),
            folder: value_after("--folder"),
            select: value_after("--select"),
            component: value_after("--component"),
            open: value_after("--open"),
            asset_menu: value_after("--asset-menu"),
            delete_asset: value_after("--delete-asset"),
            open_asset: value_after("--open-asset"),
            model: ["--model-show", "--model-choose", "--model-try", "--model-clip"].map(value_after),
            texture: ["--texture-mipmap", "--texture-zoom", "--texture-channels"].map(value_after),
            sound: ["--sound-view", "--sound-play"].map(value_after),
            states: ["--states-values", "--states-choose"].map(value_after),
            material: ["--material-preview", "--material-lighting", "--material-block"].map(value_after),
            timeline: ["--timeline-time", "--timeline-choose"].map(value_after),
            import_settings: value_after("--import-settings"),
            import: value_after("--import"),
            reimport: value_after("--reimport"),
            float_tab: value_after("--float-tab"),
            close_tab: value_after("--close-tab"),
            open_tab: value_after("--open-tab"),
            play: args.iter().any(|a| a == "--play"),
            simulate: args.iter().any(|a| a == "--simulate"),
            bake_lighting: args.iter().any(|a| a == "--bake-lighting"),
            no_light_wait: args.iter().any(|a| a == "--no-light-wait"),
            hot_reload: args.iter().any(|a| a == "--hot-reload"),
            build_cpp: args.iter().any(|a| a == "--build-cpp"),
            messages_output: args.iter().any(|a| a == "--messages-output"),
            new_cpp_class: args.iter().any(|a| a == "--new-cpp-class").then(|| value_after("--new-cpp-class").filter(|v| !v.starts_with("--"))),
            create_cpp_class: value_after("--create-cpp-class"),
            toasts: args.iter().any(|a| a == "--toasts"),
            scale_lock: args.iter().any(|a| a == "--scale-lock"),
            properties_menu: value_after("--properties-menu"),
            properties_section_menu: value_after("--properties-section-menu"),
            properties_scroll: value_after("--properties-scroll"),
            properties_search: value_after("--properties-search"),
            properties_only_changed: args.iter().any(|a| a == "--properties-only-changed"),
            properties_settings: args.iter().any(|a| a == "--properties-settings"),
            properties_pins: value_after("--properties-pin"),
            properties_picker: value_after("--properties-picker"),
            properties_eyedropper: value_after("--properties-eyedropper"),
            properties_colour: value_after("--properties-colour"),
            properties_item_menu: value_after("--properties-item-menu"),
            properties_unfold: value_after("--properties-unfold"),
            project_settings: value_after("--project-settings"),
            project_settings_listen: value_after("--project-settings-listen"),
            project_settings_row: value_after("--project-settings-row"),
            project_settings_search: value_after("--project-settings-search"),
            preferences: value_after("--preferences"),
            preferences_row: value_after("--preferences-row"),
            preferences_search: value_after("--preferences-search"),
            preferences_listen: value_after("--preferences-listen"),
            preferences_press: value_after("--preferences-press"),
            hover: value_after("--hover").and_then(|v| point_at_frame(&v)),
            right_click: value_after("--right-click").and_then(|v| point_at_frame(&v)),
            click: value_after("--click").and_then(|v| point_at_frame(&v)),
            scroll: value_after("--scroll").and_then(|v| scroll_at_frame(&v)),
            presses: value_after("--press").map_or_else(Vec::new, |v| presses(&v)),
            window_focus: value_after("--window-focus").map_or_else(Vec::new, |v| window_focus(&v)),
            game_window_picture: value_after("--game-window-picture").map(PathBuf::from),
            drag: value_after("--drag").and_then(|v| drag(&v)),
            asset_tray: args.iter().any(|a| a == "--asset-tray"),
            tray_size: value_after("--tray-size"),
            tray_auto_hide: args.iter().any(|a| a == "--tray-auto-hide"),
            save_level: value_after("--save-level").map(|v| file_at_frame(&v)),
            pick: value_after("--pick").and_then(|v| point_at_frame(&v)),
            frames: value_after("--frames")
                .and_then(|f| f.parse().ok())
                .unwrap_or(90),
            ..default()
        }
    }
}

/// The frame after an `@`, else 60 as the other flags': `("G", 60)` for "G".
fn at_frame(text: &str) -> (&str, Option<u32>) {
    match text.rsplit_once('@') {
        Some((what, frame)) => (what.trim(), frame.trim().parse().ok()),
        None => (text.trim(), Some(60)),
    }
}

/// `--pick "300,200@260"`: a point, and its frame.
fn point_at_frame(text: &str) -> Option<(Vec2, u32)> {
    let (point, frame) = at_frame(text);
    let (x, y) = point.split_once(',')?;
    Some((Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?), frame?))
}

/// `--scroll "1700,600,10@100"`: a place, lines down, and the frame.
fn scroll_at_frame(text: &str) -> Option<(Vec2, f32, u32)> {
    let (what, frame) = at_frame(text);
    let mut numbers = what.split(',').map(|n| n.trim().parse::<f32>().ok());
    let (x, y, lines) = (numbers.next()??, numbers.next()??, numbers.next()??);
    Some((Vec2::new(x, y), lines, frame?))
}

/// `--save-level "out/a.level.ron@330"`: a file, saved at that frame (60
/// without one; an `@` followed by anything but a number is the file's).
fn file_at_frame(text: &str) -> (PathBuf, u32) {
    match text.rsplit_once('@').and_then(|(file, frame)| Some((file, frame.trim().parse().ok()?))) {
        Some((file, frame)) => (PathBuf::from(file), frame),
        None => (PathBuf::from(text), 60),
    }
}

/// `--press "G@150,Ctrl+Z@200"`: keys as Preferences > Shortcuts writes them.
fn presses(text: &str) -> Vec<(crate::shortcuts::Chord, u32)> {
    let read = |press: &str| {
        let (keys, frame) = at_frame(press);
        let chord = crate::shortcuts::Chord::parse(keys).zip(frame);
        if chord.is_none() {
            warn!("--press: can't read {press:?} (keys, then @ and a frame: \"G@150\")");
        }
        chord
    };
    text.split(',').filter_map(read).collect()
}

/// `--window-focus "editor@200,game@260"`: whether it's the game's window, and the
/// frame.
fn window_focus(text: &str) -> Vec<(bool, u32)> {
    let read = |one: &str| {
        let (window, frame) = at_frame(one);
        let game = match window {
            "game" => Some(true),
            "editor" => Some(false),
            _ => None,
        };
        if game.is_none() {
            warn!("--window-focus: can't read {one:?} (editor or game, then @ and a frame: \"editor@200\")");
        }
        game.zip(frame)
    };
    text.split(',').filter_map(read).collect()
}

/// Where a `--drag` starts.
#[derive(Clone, Debug, PartialEq)]
enum DragFrom {
    /// In the window, logical pixels.
    At(Vec2),
    /// On the name of the Properties row called so, where it was last drawn.
    Row(String),
}

/// `--drag "x,y,dx,dy@frame"` (logical pixels), or `"Row name,dx,dy@frame"`.
fn drag(text: &str) -> Option<(DragFrom, Vec2, u32)> {
    let (parts, frame) = at_frame(text);
    let parts: Vec<&str> = parts.split(',').map(str::trim).collect();
    let numbers: Option<Vec<f32>> = parts.iter().map(|n| n.parse().ok()).collect();
    let by = |dx: &str, dy: &str| Some(Vec2::new(dx.parse().ok()?, dy.parse().ok()?));
    let read = match (numbers.as_deref(), parts.as_slice(), frame) {
        (Some(&[x, y, dx, dy]), _, Some(frame)) => Some((DragFrom::At(Vec2::new(x, y)), Vec2::new(dx, dy), frame)),
        (None, &[row, dx, dy], Some(frame)) => by(dx, dy).map(|by| (DragFrom::Row(row.to_owned()), by, frame)),
        _ => None,
    };
    if read.is_none() {
        warn!("--drag: can't read {text:?} (from x,y or a Properties row's name, by dx,dy, then @ and a frame: \"Tube length,200,0@150\")");
    }
    read
}

/// A row's name, and which of its numbers after a slash: `"Size/X"` is the
/// Size row's first (X, Y, Z), `"Tube length"` the row itself.
fn row_and_axis(name: &str) -> (&str, Option<usize>) {
    let axis = |letter: &str| ["X", "Y", "Z"].iter().position(|l| l.eq_ignore_ascii_case(letter.trim()));
    match name.rsplit_once('/').and_then(|(row, letter)| Some((row.trim(), axis(letter)?))) {
        Some((row, i)) => (row, Some(i)),
        None => (name, None),
    }
}

/// How many frames a `--drag` moves for, as a hand would in about a second.
const DRAG_FRAMES: u32 = 60;

/// `--press`, `--right-click`, `--click`, `--scroll` and `--drag`: keys and the mouse as if a
/// hand were on them, the window's own input (so the editor reads them as it reads a person's). For
/// timing what they do in a hidden run (`--frame-times`).
fn simulated_input(
    auto: Res<AutoScreenshot>,
    mut contexts: EguiContexts,
    egui_scale: Query<&EguiContextSettings, With<PrimaryWindow>>,
    mut from: Local<Option<Vec2>>,
    window: Query<Entity, With<PrimaryWindow>>,
    mut keys: EventWriter<bevy::input::keyboard::KeyboardInput>,
    mut cursor: EventWriter<bevy::window::CursorMoved>,
    mut buttons: EventWriter<bevy::input::mouse::MouseButtonInput>,
    (games, mut focus, mut wheel): (Option<Res<OwnWindow>>, EventWriter<bevy::window::WindowFocused>, EventWriter<bevy::input::mouse::MouseWheel>),
) {
    use bevy::input::{keyboard::{Key, KeyboardInput, NativeKey}, mouse::MouseButtonInput, ButtonState};
    let Ok(window) = window.single() else { return };
    let frame = auto.elapsed;
    for (game, _) in auto.window_focus.iter().filter(|(_, at)| *at == frame) {
        match &games {
            Some(games) => {
                focus.write_batch([(window, !*game), (games.window(), *game)].map(|(window, focused)| bevy::window::WindowFocused { window, focused }));
                info!("Simulated focus of the {} window", if *game { "game's" } else { "editor's" });
            }
            None => warn!("--window-focus: the game has no window of its own"),
        }
    }
    for (chord, at) in &auto.presses {
        let state = match frame {
            f if f == *at => ButtonState::Pressed,
            f if f == at.saturating_add(1) => ButtonState::Released,
            _ => continue,
        };
        let modifiers = [(chord.ctrl, KeyCode::ControlLeft), (chord.shift, KeyCode::ShiftLeft), (chord.alt, KeyCode::AltLeft)];
        let held = modifiers.into_iter().filter(|(on, _)| *on).map(|(_, key)| key);
        let mut all: Vec<KeyCode> = held.chain([chord.key]).collect();
        if state == ButtonState::Released {
            all.reverse();
        }
        for key_code in all {
            let logical_key = Key::Unidentified(NativeKey::Unidentified);
            keys.write(KeyboardInput { key_code, logical_key, state, text: None, repeat: false, window });
        }
        info!("Simulated {} of {}", if state == ButtonState::Pressed { "press" } else { "release" }, chord.text());
    }
    if let Some((position, lines, at)) = auto.scroll {
        match frame.wrapping_sub(at) {
            0 => drop(cursor.write(bevy::window::CursorMoved { window, position, delta: None })),
            // A wheel turned towards you scrolls down: less than 0 in winit's lines.
            2 => drop(wheel.write(bevy::input::mouse::MouseWheel { unit: bevy::input::mouse::MouseScrollUnit::Line, x: 0.0, y: -lines, window })),
            _ => {}
        }
    }
    let clicks = [(auto.right_click, MouseButton::Right), (auto.click, MouseButton::Left)];
    for (click, button) in clicks {
        let Some((position, at)) = click else { continue };
        let state = match frame.wrapping_sub(at) {
            // There first, so what's under it is known.
            0 => {
                cursor.write(bevy::window::CursorMoved { window, position, delta: None });
                None
            }
            2 => Some(ButtonState::Pressed),
            3 => Some(ButtonState::Released),
            _ => None,
        };
        if let Some(state) = state {
            buttons.write(MouseButtonInput { button, state, window });
        }
    }
    if let Some((start, by, at)) = &auto.drag {
        let (by, at) = (*by, *at);
        let button = |state| MouseButtonInput { button: MouseButton::Left, state, window };
        let step = frame.wrapping_sub(at);
        if step == 0 {
            *from = match start {
                DragFrom::At(at) => Some(*at),
                DragFrom::Row(name) => {
                    let (row, axis) = row_and_axis(name);
                    let place = contexts.try_ctx_mut().and_then(|ctx| match axis {
                        // On its name, a little in from the left: that drags its number.
                        None => crate::property_menu::place_of(ctx, row).map(|rect| Vec2::new(rect.left() + 12.0, rect.center().y)),
                        // In that number's box: X, Y and Z share the value's width.
                        Some(i) => crate::property_menu::value_place_of(ctx, row)
                            .map(|rect| Vec2::new(rect.left() + rect.width() * i as f32 / 3.0 + 12.0, rect.center().y)),
                    });
                    if place.is_none() {
                        warn!("--drag: no Properties row called {row} is shown");
                    }
                    // egui's points are the window's at Preferences' Interface Size.
                    let scale = egui_scale.single().map_or(1.0, |s| s.scale_factor);
                    place.map(|at| at * scale)
                }
            };
        }
        let Some(from) = *from else { return };
        if step <= DRAG_FRAMES + 1 {
            let moved = by * (step.saturating_sub(1).min(DRAG_FRAMES) as f32 / DRAG_FRAMES as f32);
            cursor.write(bevy::window::CursorMoved { window, position: from + moved, delta: None });
        }
        if step == 1 {
            buttons.write(button(ButtonState::Pressed));
            info!("Simulated drag from {from} by {by}");
        } else if step == DRAG_FRAMES + 1 {
            buttons.write(button(ButtonState::Released));
        }
    }
}

fn screenshots_dir() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../screenshots")
}

fn screenshot_hotkey(
    mut commands: Commands,
    mut contexts: EguiContexts,
    keys: Res<ButtonInput<KeyCode>>,
    preferences: Option<Res<crate::preferences::Preferences>>,
    target: Res<NosRenderTarget>,
    mut state: ResMut<crate::ui::EditorState>,
) {
    let asked = std::mem::take(&mut state.take_screenshot);
    let typing = contexts.try_ctx_mut().is_some_and(|c| c.wants_keyboard_input());
    // F12, or the person's keys (Preferences > Shortcuts).
    let keymap = preferences.map(|p| p.shortcuts.clone()).unwrap_or_default();
    if !asked && (!keymap.pressed(crate::shortcuts::Command::Screenshot, &keys) || typing) {
        return;
    }
    let dir = screenshots_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        error!("Can't create {}: {e}", dir.display());
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("game-{stamp}.png"));
    info!("Saving screenshot to {}", path.display());
    commands
        .spawn(Screenshot::image(target.screen.clone()))
        .observe(save_to_disk(path));
}

fn auto_screenshot(
    mut commands: Commands,
    mut auto: ResMut<AutoScreenshot>,
    target: Res<NosRenderTarget>,
    mut state: ResMut<crate::ui::EditorState>,
    mut levels: EventWriter<nos_engine::prelude::LevelCommand>,
    mirror: Query<&EguiRenderToImage, With<Mirror>>,
    objects: Query<(Entity, &Name), With<nos_engine::prelude::LevelObject>>,
    mut mode: ResMut<NextState<nos_engine::EngineMode>>,
    mut layout: ResMut<crate::layout::EditorLayout>,
    mut contexts: EguiContexts,
    (window, mut cursor, mut details, baking, games): (
        Query<Entity, With<PrimaryWindow>>,
        EventWriter<bevy::window::CursorMoved>,
        ResMut<crate::details_view::DetailsViewOptions>,
        nos_engine::bake::BakeStatus,
        Option<Res<OwnWindow>>,
    ),
) {
    if let (Some((position, _)), Ok(window)) = (auto.hover.filter(|(_, at)| (*at..at + 4).contains(&auto.elapsed)), window.single()) {
        cursor.write(bevy::window::CursorMoved { window, position, delta: None });
    }
    if let Some((path, _)) = auto.save_level.clone().filter(|(_, at)| *at == auto.elapsed) {
        levels.write(nos_engine::prelude::LevelCommand::Save(path));
    }
    if let Some((pick, _)) = auto.pick.filter(|(_, at)| *at == auto.elapsed) {
        info!("Simulated viewport click at {pick}");
        state.pending_pick = Some(pick);
    }
    // Before the others, so `--play` plays with the classes reloaded.
    if auto.hot_reload && auto.elapsed == 30 {
        commands.queue(|world: &mut World| crate::menu::run(world, crate::menu::MenuCommand::HotReload));
    }
    if auto.build_cpp && auto.elapsed == 30 {
        commands.queue(|world: &mut World| crate::menu::run(world, crate::menu::MenuCommand::BuildCpp));
    }
    if let (Some(class), 30) = (auto.create_cpp_class.clone(), auto.elapsed) {
        // The engine class after a comma ("Lamp,Pawn"), else the first.
        let (name, parent) = class.split_once(',').unwrap_or((&class, ""));
        let parent = nos_build_tool::ParentClass::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(parent.trim()));
        let (name, parent) = (name.trim().to_owned(), parent.unwrap_or_default());
        commands.queue(move |world: &mut World| crate::cpp_classes::create_class(world, &name, parent));
    }
    if auto.elapsed == 150 && auto.model.iter().any(Option::is_some) {
        // (It has been read by now.)
        let [show, choose, tried, clip] = auto.model.clone();
        commands.queue(move |world: &mut World| crate::model_tab::set_up(world, show.as_deref(), choose.as_deref(), tried.as_deref(), clip.as_deref()));
    }
    if auto.elapsed == 150 && auto.texture.iter().any(Option::is_some) {
        let [level, zoom, channels] = auto.texture.clone();
        let (level, zoom) = (level.and_then(|level| level.trim().parse().ok()), zoom.and_then(|zoom| zoom.trim().parse().ok()));
        commands.queue(move |world: &mut World| crate::texture_tab::set_up(world, level, zoom, channels.as_deref()));
    }
    if auto.elapsed == 150 && auto.sound.iter().any(Option::is_some) {
        let [view, from] = auto.sound.clone();
        let view = view.and_then(|view| {
            let (start, end) = view.split_once(',')?;
            Some((start.trim().parse().ok()?, end.trim().parse().ok()?))
        });
        let from = from.and_then(|from| from.trim().parse().ok());
        commands.queue(move |world: &mut World| crate::sound_tab::set_up(world, view, from));
    }
    if auto.elapsed == 150 && auto.states.iter().any(Option::is_some) {
        let [values, choose] = auto.states.clone();
        commands.queue(move |world: &mut World| crate::states_tab::set_up(world, values.as_deref(), choose.as_deref()));
    }
    if auto.elapsed == 150 && auto.material.iter().any(Option::is_some) {
        let [preview, lighting, block] = auto.material.clone();
        commands.queue(move |world: &mut World| crate::material_tab::set_up(world, preview.as_deref(), lighting.as_deref(), block.as_deref()));
    }
    if auto.elapsed == 150 && auto.timeline.iter().any(Option::is_some) {
        let [time, choose] = auto.timeline.clone();
        let time = time.and_then(|time| time.trim().parse().ok());
        commands.queue(move |world: &mut World| crate::timeline::set_up(world, time, choose.as_deref()));
    }
    if auto.elapsed == 60 {
        if let Some(ctx) = contexts.try_ctx_mut().filter(|_| auto.scale_lock) {
            let id = bevy_egui::egui::Id::new(crate::details::PRESERVE_SCALE_RATIO);
            ctx.data_mut(|d| d.insert_temp(id, true));
        }
        if let (Some(ctx), Some(name)) = (contexts.try_ctx_mut(), &auto.properties_menu) {
            crate::property_menu::open_menu_of(ctx, name);
        }
        if let (Some(ctx), Some(title)) = (contexts.try_ctx_mut(), &auto.properties_section_menu) {
            crate::property_menu::open_section_menu_of(ctx, title);
        }
        if let (Some(ctx), Some(title)) = (contexts.try_ctx_mut(), &auto.properties_scroll) {
            crate::property_menu::scroll_to_section(ctx, title);
        }
        if let Some(ctx) = contexts.try_ctx_mut().filter(|_| auto.properties_settings) {
            crate::details_view::open_settings(ctx);
        }
        if let (Some(ctx), Some(id)) = (contexts.try_ctx_mut(), &auto.properties_picker) {
            crate::asset_picker::open_picker_of(ctx, id);
        }
        if let (Some(ctx), Some(id)) = (contexts.try_ctx_mut(), &auto.properties_eyedropper) {
            crate::object_picker::start_eyedropper_of(ctx, id);
        }
        if let (Some(ctx), Some(id)) = (contexts.try_ctx_mut(), &auto.properties_colour) {
            crate::colour_picker::open_of(ctx, id);
        }
        let element = auto.properties_item_menu.as_deref().and_then(|v| v.split_once(','));
        if let (Some(ctx), Some((array, index))) = (contexts.try_ctx_mut(), element) {
            match index.trim().parse() {
                Ok(index) => crate::array_field::open_element_menu_of(ctx, array.trim(), index),
                Err(_) => warn!("--properties-item-menu wants a list and an index: \"tags,1\""),
            }
        }
        if let (Some(ctx), Some(unfold)) = (contexts.try_ctx_mut(), &auto.properties_unfold) {
            let (array, items) = unfold.split_once(',').unwrap_or((unfold.as_str(), ""));
            for index in items.split(',') {
                match index.trim().parse() {
                    Ok(index) => ctx.data_mut(|d| d.insert_temp(crate::array_field::element_open_id(array.trim(), index), true)),
                    Err(_) => warn!("--properties-unfold wants a list and its items' indices: \"class.stops,0,2\""),
                }
            }
        }
        let tabs = |names: &Option<String>| {
            let names: Vec<String> = names.iter().flat_map(|n| n.split(',')).map(str::to_owned).collect();
            names.into_iter().filter_map(|n| {
                let tab = crate::layout::EditorTab::from_name(&n);
                if tab.is_none() {
                    warn!("No tab called {n}");
                }
                tab
            }).collect::<Vec<_>>()
        };
        for tab in tabs(&auto.float_tab) {
            layout.float(tab);
        }
        for tab in tabs(&auto.close_tab) {
            layout.close(tab);
        }
        for tab in tabs(&auto.open_tab) {
            layout.open(tab);
        }
        // `--project-settings levels`: its window, at that section.
        if let Some(name) = &auto.project_settings {
            layout.open(crate::layout::EditorTab::ProjectSettings);
            match (crate::project_settings::Section::named(name), contexts.try_ctx_mut()) {
                (Some(section), Some(ctx)) => crate::project_settings::show_section(ctx, section),
                (None, _) => warn!("No Project Settings section called {name}"),
                _ => {}
            }
        }
        if let (Some(place), Some(ctx)) = (&auto.project_settings_listen, contexts.try_ctx_mut()) {
            crate::project_input::ask_to_wait(ctx, place);
        }
        if let (Some(row), Some(ctx)) = (&auto.project_settings_row, contexts.try_ctx_mut()) {
            crate::project_settings::ask_for_row(ctx, row);
        }
        if let (Some(text), Some(ctx)) = (&auto.project_settings_search, contexts.try_ctx_mut()) {
            crate::project_settings::search_for(ctx, text);
        }
        // `--preferences camera`: Edit > Preferences, at that section.
        if let Some(name) = &auto.preferences {
            layout.open(crate::layout::EditorTab::Preferences);
            match (crate::preferences::Section::named(name), contexts.try_ctx_mut()) {
                (Some(section), Some(ctx)) => crate::preferences::show_section(ctx, section),
                (None, _) => warn!("No Preferences section called {name}"),
                _ => {}
            }
        }
        if let (Some(row), Some(ctx)) = (&auto.preferences_row, contexts.try_ctx_mut()) {
            crate::project_settings::ask_for_row(ctx, row);
        }
        if let (Some(text), Some(ctx)) = (&auto.preferences_search, contexts.try_ctx_mut()) {
            crate::preferences::search_for(ctx, text);
        }
        if let (Some(name), Some(ctx)) = (&auto.preferences_listen, contexts.try_ctx_mut()) {
            if crate::shortcuts::Command::named(name).is_none() {
                warn!("No shortcut called {name}");
            }
            crate::shortcuts::ask_to_wait(ctx, name);
        }
        if let (Some(keys), Some(ctx)) = (&auto.preferences_press, contexts.try_ctx_mut()) {
            crate::shortcuts::press(ctx, keys);
        }
        let browsing = auto.folder.is_some() || auto.asset_menu.is_some() || auto.delete_asset.is_some();
        if auto.asset_tray || browsing {
            layout.show_content_browser();
        }
        if let Some((w, h)) = auto.tray_size.as_deref().and_then(|s| s.split_once('x')) {
            layout.drawer_settings.width = w.trim().parse().ok();
            layout.drawer_settings.height = h.trim().parse().ok();
        }
        if auto.tray_auto_hide {
            layout.drawer_settings.auto_hide = true;
        }
        if auto.play {
            mode.set(nos_engine::EngineMode::Playing);
        }
        if auto.simulate {
            commands.queue(|world: &mut World| crate::menu::run(world, crate::menu::MenuCommand::Simulate));
        }
        if let Some(find) = &auto.properties_search {
            state.details_search = find.clone();
        }
        if auto.properties_only_changed {
            details.only_modified = true;
        }
        for row in auto.properties_pins.iter().flat_map(|f| f.split(',')) {
            if let Some((section, name)) = row.split_once('/') {
                details.favourites.insert(crate::details_view::Favourite::new(section.trim(), name.trim()));
            }
        }
        if let Some(folder) = &auto.folder {
            state.content.show(&crate::cpp_classes::from_shown(folder));
        }
        if let Some(name) = auto.new_cpp_class.clone() {
            commands.queue(move |world: &mut World| crate::cpp_classes::open_new_class(world, name));
        }
        for folder in auto.open.iter().flat_map(|f| f.split(',')) {
            state.outliner.open_folder(folder.trim());
        }
        if let Some(name) = &auto.select {
            // Several: "Fridge,Sofa".
            let find = |name: &str| objects.iter().find(|(_, n)| n.as_str() == name.trim());
            state.selected.set(name.split(',').filter_map(find).map(|(e, _)| e));
            let first = name.split(',').find_map(find).map(|(e, _)| e);
            state.component = first.zip(auto.component.clone());
        }
        if let Some(path) = &auto.asset_menu {
            let path = crate::cpp_classes::from_shown(path);
            state.content.show(crate::content::parent(&path));
            state.content.open_menu(&path);
        }
        if let Some(path) = auto.delete_asset.clone() {
            state.content.show(crate::content::parent(&path));
            commands.queue(move |world: &mut World| crate::content::ask_delete(world, path));
        }
        if let Some(path) = auto.open_asset.clone() {
            commands.queue(move |world: &mut World| path.split(',').for_each(|one| crate::content::open_asset(world, one.trim())));
        }
        if let Some(path) = auto.import_settings.clone() {
            commands.queue(move |world: &mut World| crate::import_settings::open(world, &path));
        }
        if let Some(files) = &auto.import {
            let files: Vec<PathBuf> = files.split(',').map(|file| PathBuf::from(file.trim())).collect();
            let folder = state.content.open_folder().to_owned();
            commands.queue(move |world: &mut World| crate::import::import_files(world, &files, &folder));
        }
        if let Some(path) = auto.reimport.clone() {
            commands.queue(move |world: &mut World| crate::import::reimport_asset(world, &path));
        }
        if auto.bake_lighting {
            commands.queue(|world: &mut World| crate::menu::run(world, crate::menu::MenuCommand::BakeLighting));
        }
        if auto.messages_output {
            state.messages.page = crate::messages_tab::MessagesPage::BuildOutput;
        }
        if auto.toasts {
            use crate::toast::ToastKind;
            let toasts = &mut state.toasts;
            toasts.info("Undo: Move Sofa");
            toasts.push(ToastKind::Success, "Saved Apartment", "Apartment.level.ron");
            toasts.fail("Can't save the asset: the folder is read-only");
            toasts.pending("Baking Walk");
        }
    }
    let Some(path) = auto.path.clone() else {
        auto.elapsed = auto.elapsed.saturating_add(1);
        return;
    };
    // Once: `--press "G"` may show them again.
    if auto.elapsed == 0 {
        state.game_view = mirror.is_empty() && !std::env::args().any(|a| a == "--light-shapes");
    }
    auto.elapsed += 1;
    if auto.requested || auto.elapsed < auto.frames {
        return;
    }
    if !auto.no_light_wait && baking.holds_picture(&mut auto.due) {
        return;
    }
    if let Some(picture) = auto.game_window_picture.take() {
        match games {
            // Then this one, once that's saved.
            Some(games) => {
                auto.requested = true;
                commands.spawn(Screenshot::window(games.window())).observe(save_to_disk(picture)).observe(
                    |_: Trigger<ScreenshotCaptured>, mut auto: ResMut<AutoScreenshot>| auto.requested = false,
                );
                return;
            }
            None => warn!("--game-window-picture: the game has no window of its own"),
        }
    }
    auto.requested = true;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    info!("Auto screenshot → {}", path.display());
    if let Ok(mirror) = mirror.single() {
        commands.spawn(Readback::texture(mirror.handle.clone())).observe(
            move |done: Trigger<ReadbackComplete>,
                  windows: Query<&Window, With<PrimaryWindow>>,
                  mut exit: EventWriter<AppExit>| {
                let Ok(window) = windows.single() else { return };
                match save_pixels(&done.0, window.physical_size(), &path) {
                    Ok(()) => exit.write(AppExit::Success),
                    Err(e) => {
                        error!("Can't save {}: {e}", path.display());
                        exit.write(AppExit::error())
                    }
                };
            },
        );
        return;
    }
    commands
        .spawn(Screenshot::image(target.screen.clone()))
        .observe(save_to_disk(path))
        .observe(|_: Trigger<ScreenshotCaptured>, mut exit: EventWriter<AppExit>| {
            exit.write(AppExit::Success);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn old_flag_names_are_read_as_the_new() {
        let given = line(&["editor", "--details-menu", "Mass", "--content-drawer", "--frames", "90", "--properties-search", "lamp"]);
        let read = line(&["editor", "--properties-menu", "Mass", "--asset-tray", "--frames", "90", "--properties-search", "lamp"]);
        assert_eq!(renamed(given), read);
    }

    #[test]
    fn keys_drags_and_saving_are_read_with_their_frames() {
        let read = presses("G@150, Ctrl+Z@200,Alt+G");
        let keys: Vec<(String, u32)> = read.iter().map(|(chord, at)| (chord.text(), *at)).collect();
        assert_eq!(keys, [("G".to_owned(), 150), ("Ctrl+Z".to_owned(), 200), ("Alt+G".to_owned(), 60)]);
        assert!(presses("Nope@3").is_empty());
        assert_eq!(window_focus("editor@200, game@260,other@3"), [(false, 200), (true, 260)]);
        assert_eq!(drag("1363,579,200,0@150"), Some((DragFrom::At(Vec2::new(1363.0, 579.0)), Vec2::new(200.0, 0.0), 150)));
        assert_eq!(drag("Tube length, 200,0@250"), Some((DragFrom::Row("Tube length".into()), Vec2::new(200.0, 0.0), 250)));
        assert_eq!(drag("Size/X,60,0@250"), Some((DragFrom::Row("Size/X".into()), Vec2::new(60.0, 0.0), 250)));
        assert_eq!(row_and_axis("Size/X"), ("Size", Some(0)));
        assert_eq!(row_and_axis("Size / z"), ("Size", Some(2)));
        assert_eq!(row_and_axis("Tube length"), ("Tube length", None));
        assert_eq!(row_and_axis("Wind/Rain"), ("Wind/Rain", None), "a slash in a name");
        assert_eq!(point_at_frame("300, 200"), Some((Vec2::new(300.0, 200.0), 60)));
        assert_eq!(point_at_frame("300,200@260"), Some((Vec2::new(300.0, 200.0), 260)));
        assert_eq!(scroll_at_frame("1700, 600, 12@100"), Some((Vec2::new(1700.0, 600.0), 12.0, 100)));
        assert_eq!(scroll_at_frame("1700,600"), None, "how many lines");
        assert_eq!(drag("1,2,3"), None);
        assert_eq!(drag("Tube length,200"), None);
        assert_eq!(file_at_frame("out/a.level.ron@330"), (PathBuf::from("out/a.level.ron"), 330));
        assert_eq!(file_at_frame("me@home/a.level.ron"), (PathBuf::from("me@home/a.level.ron"), 60));
    }

    #[test]
    fn every_old_flag_has_a_new_name_of_its_own() {
        for (i, (old, new)) in OLD_FLAGS.iter().enumerate() {
            assert!(old.starts_with("--") && new.starts_with("--") && old != new, "{old} → {new}");
            assert!(!OLD_FLAGS.iter().any(|(o, _)| o == new), "{new} is an old name too");
            assert!(!OLD_FLAGS[i + 1..].iter().any(|(o, _)| o == old), "{old} twice");
        }
    }
}
