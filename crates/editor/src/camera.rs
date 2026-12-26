//! Editor viewport camera: hold right mouse in the viewport and use
//! WASD / Q E to fly (the wheel changes the speed), like Unreal. In an
//! orthographic view, right mouse drags the view along.

use bevy::{
    prelude::*,
    window::{CursorGrabMode, PrimaryWindow},
};
use bevy_egui::{egui, EguiContext, EguiContexts, EguiInput, EguiPreUpdateSet};
use bevy::input::InputSystem;
use nos_engine::{
    detached_view::is_view_detached,
    game_window::{input_away, is_input_away, own_window, GameWindowSet, OwnWindow},
    pause::is_held,
    player::{is_mouse_captured, release_held_key, release_held_keys, set_mouse_captured, HeldKeys, LookDelta, PlayerKeysSet},
    prelude::*,
    widget::{text_box_has_keys, WidgetSet},
};

use crate::{
    menu::{self, MenuCommand, MenuContext},
    play_pause::held,
    preferences::Preferences,
    shortcuts::{Command, Fly},
    ui::EditorState,
    viewport::{ViewportSettings, ORTHO_BACK},
};

#[derive(Component, Clone, Debug)]
pub struct EditorCamera {
    pub yaw: f32,
    pub pitch: f32,
}

impl EditorCamera {
    pub fn from_transform(t: &Transform) -> Self {
        let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
        Self { yaw, pitch }
    }
}

/// Last editor camera transform (used to place new assets in front of it).
#[derive(Resource, Default)]
pub struct EditorCameraPose(pub Transform);

/// Camera transform before pressing Play, or where Simulate left it, restored on Stop.
#[derive(Resource, Default)]
pub struct SavedEditorCamera(pub Option<Transform>);

/// The camera flies on for no longer than this in one frame, however long it took.
const LONGEST_FRAME: f32 = 0.25;

#[allow(clippy::too_many_arguments)]
pub fn editor_fly_camera(
    mut flying: Local<bool>,
    state: Res<EditorState>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    look: Res<LookDelta>,
    settings: Res<ViewportSettings>,
    preferences: Res<Preferences>,
    time: Res<Time<Real>>,
    mut cameras: Query<(&mut Transform, &mut EditorCamera)>,
    mut pose: ResMut<EditorCameraPose>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    if mouse.just_pressed(MouseButton::Right) && state.viewport_hovered {
        *flying = true;
    }
    // (Also let go of by code, as the view goes back to the player.)
    if !mouse.pressed(MouseButton::Right) {
        *flying = false;
    }
    if let Ok(mut window) = windows.single_mut() {
        let grab = if *flying {
            CursorGrabMode::Confined
        } else {
            CursorGrabMode::None
        };
        if window.cursor_options.grab_mode != grab {
            window.cursor_options.grab_mode = grab;
            window.cursor_options.visible = !*flying;
        }
    }

    let Ok((mut transform, mut cam)) = cameras.single_mut() else {
        return;
    };

    if *flying && settings.view.is_ortho() {
        // Drags what's seen along with the mouse.
        let per_pixel = settings.ortho_height / 600.0;
        let (right, up) = (*transform.right(), *transform.up());
        transform.translation += (up * look.0.y - right * look.0.x) * per_pixel;
    } else if *flying {
        // As far as Preferences > Camera and Mouse says.
        let turn = look.0 * preferences.camera.look_per_pixel();
        cam.yaw -= turn.x;
        cam.pitch = (cam.pitch - turn.y).clamp(-1.54, 1.54);
        transform.rotation = Quat::from_euler(EulerRot::YXZ, cam.yaw, cam.pitch, 0.0);

        // The person's keys (Preferences > Shortcuts > Flying), held.
        let (f, r) = (*transform.forward(), *transform.right());
        let ways = [(Fly::Forward, f), (Fly::Back, -f), (Fly::Right, r), (Fly::Left, -r), (Fly::Up, Vec3::Y), (Fly::Down, Vec3::NEG_Y)];
        let dir: Vec3 = ways.into_iter().filter(|(way, _)| preferences.shortcuts.held(Command::Fly(*way), &keys)).map(|(_, dir)| dir).sum();
        // The person's own time: the game's stands still while it's paused.
        let seconds = time.delta_secs().min(LONGEST_FRAME);
        let boost = if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) { 3.0 } else { 1.0 };
        transform.translation += dir.normalize_or_zero() * preferences.camera.fly_speed() * boost * seconds;
    }

    // Seen from afar, things are put near what's looked at.
    pose.0 = *transform;
    if settings.view.is_ortho() {
        pose.0.translation += transform.forward() * (ORTHO_BACK - 6.0);
    }
}

/// F = focus, the person's key (Preferences > Shortcuts). (The keys of menu
/// lines, as Delete or Ctrl+D, are `menu::menu_shortcuts`.)
pub fn editor_shortcuts(
    mut contexts: EguiContexts,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    preferences: Res<Preferences>,
    state: Res<EditorState>,
    targets: Query<&GlobalTransform, Without<EditorCamera>>,
    mut cameras: Query<(&mut Transform, &mut EditorCamera)>,
    mut settings: ResMut<ViewportSettings>,
) {
    if contexts.try_ctx_mut().is_none_or(|c| crate::colour_picker::holds_keys(c)) {
        return;
    }
    if mouse.pressed(MouseButton::Right) {
        return; // flying: the keys are the camera's (Preferences > Shortcuts > Flying)
    }
    if state.leaving.is_some() || state.content.has_keys() || state.asset_tab_has_keys() {
        return; // the question about saving is open, or the keys are Assets' or the Model, Texture or Sound tab's
    }
    let selected = state.selected.all().to_vec();
    if selected.is_empty() {
        return;
    }
    if preferences.shortcuts.pressed(Command::FocusSelected, &keys) {
        let places: Vec<Vec3> =
            selected.iter().filter_map(|e| Some(targets.get(*e).ok()?.translation())).collect();
        if let Ok((mut transform, mut cam)) = cameras.single_mut() {
            frame_places(&places, &mut transform, &mut cam, &mut settings);
        }
    }
}

/// Moves the editor's camera to look at `places` from where it looks now, as F
/// does (Unreal: Focus Selected); nothing for none.
fn frame_places(places: &[Vec3], transform: &mut Transform, cam: &mut EditorCamera, settings: &mut ViewportSettings) {
    if places.is_empty() {
        return;
    }
    let focus = places.iter().sum::<Vec3>() / places.len() as f32;
    let spread = places.iter().map(|p| p.distance(focus)).fold(0.0, f32::max);
    if settings.view.is_ortho() {
        transform.translation = focus - transform.forward() * ORTHO_BACK;
        settings.ortho_height = (spread * 3.0).max(4.0);
    } else {
        let offset = transform.back() * (6.0 + spread * 1.5) + Vec3::Y * 1.0;
        *transform = Transform::from_translation(focus + offset).looking_at(focus, Vec3::Y);
        *cam = EditorCamera::from_transform(transform);
    }
}

/// Moves the editor's camera to look at `entities`, as F does with them selected.
pub fn focus_on(world: &mut World, entities: &[Entity]) {
    let places: Vec<Vec3> = entities.iter().filter_map(|e| Some(world.get::<GlobalTransform>(*e)?.translation())).collect();
    let mut cameras = world.query::<(&mut Transform, &mut EditorCamera)>();
    let Ok((transform, cam)) = cameras.single_mut(world) else { return };
    let (mut moved, mut now) = (*transform, cam.clone());
    let Some(mut settings) = world.get_resource_mut::<ViewportSettings>() else { return };
    frame_places(&places, &mut moved, &mut now, &mut settings);
    let Ok((mut transform, mut cam)) = cameras.single_mut(world) else { return };
    (*transform, *cam) = (moved, now);
}

/// The editor's own keys while playing, read before the game's, as in Unreal's
/// Play In Editor:
/// - Esc stops Play, and the game never sees it (Unreal's PIE keeps Esc for
///   Stop too; a game that binds Esc gets it in the game built on its own). Not
///   the Esc that ends typing in a text box (the box's alone, as Slate gives it
///   the key), nor one that closes a menu or ends typing in an editor field: the
///   key is the toolbar's Stop's ([`MenuCommand::Stop`]), by the menus' rules.
/// - Shift+F1 (Preferences > Shortcuts' Free the Mouse) frees the mouse to use
///   the editor's panels, the game's input mode left as it is; a click in the
///   viewport takes it back (Unreal: Shift+F1, "show mouse cursor", during Play
///   In Editor).
/// - The Pause key pauses the game and lets it go on, Step's key (none unless
///   the person gives it one) lets a frame by ([`MenuCommand::Pause`],
///   [`MenuCommand::Step`]). As with Esc, a text box of the game that has the
///   keyboard keeps the key while the game runs; not while it's held.
/// - F8 detaches the view from the player and gives it back
///   ([`MenuCommand::Detach`]), by the same rules. While it's detached (from the
///   start, by Simulate) the other
///   keys and the mouse are the editor's as when editing, and none the game's.
/// - Keep Changes' key (K) is the editor's while the game is held or the view
///   detached, and the game's the rest of the time.
/// - While the mouse is free, a click on the editor's panels is the editor's,
///   not the game's (Slate gives it to the panel, never to the game's viewport).
/// - In a window of the game's own (`new_window`) those keys work in either window,
///   Shift+F1 and the click in the game's. While the editor's window has the focus,
///   Keep Changes' key is the editor's, and no key or click is the game's.
/// - The Data File tab's Save, Undo and Redo keys are its own once it's clicked
///   (`data_assets`), until a click elsewhere.
/// - So are the Model tab's, with F, W, E and those for a chosen point (`model_tab`).
/// - Tab is the game's, and doesn't move the focus into the editor's panels
///   ([`keep_tab_from_panels`]).
pub fn play_in_editor_keys(app: &mut App) {
    app.init_resource::<FreedByEditor>().add_systems(OnEnter(EngineMode::Playing), leave_the_panels).add_systems(
        PreUpdate,
        keep_tab_from_panels
            .run_if(in_state(EngineMode::Playing))
            .run_if(not(input_away))
            .after(GameWindowSet)
            .after(EguiPreUpdateSet::ProcessInput)
            .before(EguiPreUpdateSet::BeginPass),
    );
    app.add_systems(
        PreUpdate,
        editor_keys_in_play
            .run_if(in_state(EngineMode::Playing))
            // A text box of the game has them, but not while the game is held:
            // it waits too; nor while the keys go to the editor's window.
            .run_if(not(text_box_has_keys).or(held).or(input_away))
            // After the text box focus is right for this frame, before the game
            // reads its keys (its input actions).
            .after(InputSystem)
            .after(WidgetSet::Focus)
            .before(PlayerKeysSet),
    );
}

/// Play starts with the keyboard the game's, whatever field or button of the
/// editor had it (Unreal's PIE gives its viewport the focus): Space would press
/// that button. Also as the view goes back to the player.
pub fn leave_the_panels(world: &mut World) {
    if let Some(mut state) = world.get_resource_mut::<EditorState>() {
        state.models.lose_keys(); // W and E are the player's
    }
    let mut contexts = world.query::<&mut EguiContext>();
    for mut context in contexts.iter_mut(world) {
        context.get_mut().memory_mut(|m| m.stop_text_input());
    }
}

/// Tab pressed while playing is the game's, not a step to the panels' first
/// field, which would have every key from then on (F12 took no picture, Esc
/// didn't stop). In a field of the editor clicked while playing it goes to the
/// next one, as ever.
fn keep_tab_from_panels(mut contexts: Query<(&mut EguiContext, &mut EguiInput)>) {
    for (mut context, mut input) in &mut contexts {
        if context.get_mut().memory(|m| m.focused().is_none()) {
            input.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::Tab, .. }));
        }
    }
}

/// The mouse is free because the editor freed it (Shift+F1), not the game.
#[derive(Resource, Default)]
pub struct FreedByEditor(pub bool);

fn editor_keys_in_play(world: &mut World) {
    let Some(state) = world.get_resource::<EditorState>() else { return };
    // With a window of the game's own: whether it has the keys. Typing in a panel and
    // an open menu are the editor's window's, and only its.
    let games = own_window(world).map(OwnWindow::is_focused);
    let panels = games != Some(true);
    let (typing, menu_open) = (state.typing && panels, state.menu_open && panels);
    let over_game = games.unwrap_or(state.viewport_hovered);
    let selected = state.selected.all().len();
    let data = state.data.now();
    let import = (state.tab_steps_have_keys(), state.tab_steps());
    let own_keys = match (state.models.with_keys(), state.textures.with_keys(), state.sounds.with_keys()) {
        (Some(_), _, _) => &crate::model_tab::KEYS[..],
        (_, Some(_), _) => &crate::texture_tab::KEYS[..],
        (_, _, Some(_)) => &crate::sound_tab::KEYS[..],
        _ => &[],
    };
    let own_keys = if typing || menu_open { &[] } else { own_keys };
    let keymap = world.get_resource::<Preferences>().map(|p| p.shortcuts.clone()).unwrap_or_default();
    let Some(keys) = world.get_resource::<ButtonInput<KeyCode>>() else { return };
    let free_mouse = keymap.chords(Command::FreeMouse).into_iter().find(|c| c.pressed(keys));
    let detached = is_view_detached(world);
    // The Data File tab's (and Import Settings'), once it's clicked while playing: the mouse is free then.
    let clicked = panels && !detached && !is_mouse_captured(world);
    // The Model, Texture or Sound tab's own keys, which it reads from egui (`model_tab`, `texture_tab`, `sound_tab`).
    let keys_of_model: Vec<KeyCode> = match clicked {
        true => own_keys.iter().flat_map(|command| keymap.chords(*command)).filter(|chord| chord.pressed(keys)).map(|chord| chord.key).collect(),
        false => Vec::new(),
    };
    let data = if clicked { data } else { default() };
    let (import_keys, import_steps) = if clicked { import } else { default() };
    let (undo, redo) = if import_keys { import_steps } else { (data.undo.clone(), data.redo.clone()) };
    let now = MenuContext { playing: true, held: is_held(world), detached, menu_open, selected, keymap, undo, redo, data, import_keys, ..default() };
    let command = menu::shortcut_command(keys, &now).filter(|_| !typing);
    let chord = command.and_then(|command| command.chords_now(&now).into_iter().find(|c| c.pressed(keys)));
    let data_keys = |command| {
        now.data.keys && matches!(command, MenuCommand::SaveData | MenuCommand::SaveAll) || (now.data.keys || now.import_keys) && matches!(command, MenuCommand::Undo | MenuCommand::Redo)
    };
    // While the editor holds the game the keys are the editor's; else Keep Changes'
    // is the game's, and while detached `menu::menu_shortcuts` runs it.
    let keeps = command == Some(MenuCommand::KeepChanges) && (now.held || games == Some(false)) && !detached;
    match command {
        Some(MenuCommand::Stop) => {
            // Let go of for the game, so it's never seen; Play stops before the
            // game's next frame.
            release_held_keys(world);
            if let Some(chord) = chord {
                release_held_key(world, chord.key); // also while detached
            }
            menu::run(world, MenuCommand::Stop);
            return;
        }
        Some(command) if keeps || data_keys(command) || matches!(command, MenuCommand::Pause | MenuCommand::Step | MenuCommand::Detach) => {
            let repeats = |key| world.get_resource::<HeldKeys>().is_some_and(|held| held.has(key));
            // Once a press, not at its repeat; the game never sees the key.
            if let Some(chord) = chord.filter(|c| !repeats(c.key)) {
                release_held_key(world, chord.key);
                menu::run(world, command);
            }
        }
        _ => {}
    }
    for key in keys_of_model {
        release_held_key(world, key);
    }
    if is_input_away(world) {
        return; // the keys and the mouse are the editor's already
    }
    if let Some(chord) = free_mouse.filter(|_| is_mouse_captured(world)) {
        if let Some(mut keys) = world.get_resource_mut::<ButtonInput<KeyCode>>() {
            keys.reset(chord.key);
        }
        set_mouse_captured(world, false);
        world.resource_mut::<FreedByEditor>().0 = true;
    }
    if is_mouse_captured(world) {
        world.resource_mut::<FreedByEditor>().0 = false;
        return;
    }
    let freed_by_editor = world.resource::<FreedByEditor>().0;
    let Some(mut buttons) = world.get_resource_mut::<ButtonInput<MouseButton>>() else { return };
    if !over_game {
        let pressed: Vec<MouseButton> = buttons.get_just_pressed().copied().collect();
        for button in pressed {
            buttons.reset(button);
        }
    } else if freed_by_editor && !now.held && buttons.just_pressed(MouseButton::Left) {
        set_mouse_captured(world, true);
        world.resource_mut::<FreedByEditor>().0 = false;
    }
}

pub fn save_editor_camera(
    mut saved: ResMut<SavedEditorCamera>,
    cameras: Query<&Transform, With<EditorCamera>>,
) {
    saved.0 = cameras.single().ok().copied();
}

/// [`save_editor_camera`] while playing: Stop puts the editor's camera where it
/// is now.
pub fn save_pose(world: &mut World) {
    let mut cameras = world.query_filtered::<&Transform, With<EditorCamera>>();
    if let Ok(at) = cameras.single(world).copied() {
        world.insert_resource(SavedEditorCamera(Some(at)));
    }
}

pub fn restore_editor_camera(
    saved: Res<SavedEditorCamera>,
    mut cameras: Query<(&mut Transform, &mut EditorCamera)>,
) {
    if let (Some(t), Ok((mut transform, mut cam))) = (saved.0, cameras.single_mut()) {
        *transform = t;
        *cam = EditorCamera::from_transform(&t);
    }
}

#[cfg(test)]
mod tests {
    use bevy::{
        asset::RenderAssetUsages,
        input::{
            keyboard::{Key, KeyboardInput},
            ButtonState,
        },
        render::{
            camera::RenderTarget,
            render_resource::{Extent3d, TextureDimension, TextureFormat},
        },
    };
    use nos_engine::{
        testing::test_app_with,
        widget::{Element, ElementKind, ShownWidget, TextBoxLook, Widget, WidgetFocus, WidgetPart, WidgetPlugin},
    };

    use super::*;

    fn escape(app: &mut App, state: ButtonState) {
        let key = KeyboardInput {
            key_code: KeyCode::Escape,
            logical_key: Key::Escape,
            state,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        };
        app.world_mut().send_event(key);
        app.update();
        app.update();
    }

    #[test]
    fn esc_ending_typing_in_play_doesnt_stop_play() {
        let mut app = test_app_with(60.0, (WidgetPlugin, play_in_editor_keys));
        app.init_resource::<EditorState>();
        let size = Extent3d { width: 640, height: 480, depth_or_array_layers: 1 };
        let picture = Image::new_fill(size, TextureDimension::D2, &[0; 4], TextureFormat::Bgra8UnormSrgb, RenderAssetUsages::default());
        let picture = app.world_mut().resource_mut::<Assets<Image>>().add(picture);
        let camera = app.world_mut().spawn(Camera { target: RenderTarget::Image(picture.into()), ..default() }).id();
        let root = Element::new("Root", ElementKind::Canvas)
            .with_children([Element::new("Name", ElementKind::TextBox(TextBoxLook::default()))]);
        app.world_mut().spawn(ShownWidget { widget: Widget { root, ..default() }, camera });
        app.update();
        let mut parts = app.world_mut().query::<(Entity, &WidgetPart)>();
        let name = parts.iter(app.world()).find(|(_, p)| p.name == "Name").map(|(e, _)| e).unwrap();
        app.world_mut().resource_mut::<WidgetFocus>().0 = Some(name);
        let mode = |app: &App| *app.world().resource::<State<EngineMode>>().get();

        // The Esc that ends the typing is the box's: still playing.
        escape(&mut app, ButtonState::Pressed);
        assert_eq!(app.world().resource::<WidgetFocus>().0, None, "the typing ended");
        assert_eq!(mode(&app), EngineMode::Playing);

        // The next one stops Play.
        escape(&mut app, ButtonState::Released);
        escape(&mut app, ButtonState::Pressed);
        assert_eq!(mode(&app), EngineMode::Editing);
    }

    #[test]
    fn esc_closing_a_menu_or_ending_typing_in_the_editor_doesnt_stop_play() {
        let mut app = test_app_with(60.0, (WidgetPlugin, play_in_editor_keys));
        app.init_resource::<EditorState>();
        app.update();
        let mode = |app: &App| *app.world().resource::<State<EngineMode>>().get();
        let press = |app: &mut App| {
            escape(app, ButtonState::Pressed);
            escape(app, ButtonState::Released);
        };
        assert_eq!(mode(&app), EngineMode::Playing);

        // A menu open (the Play options, a menu of the bar): its Esc closes it only.
        app.world_mut().resource_mut::<EditorState>().menu_open = true;
        press(&mut app);
        assert_eq!(mode(&app), EngineMode::Playing);
        app.world_mut().resource_mut::<EditorState>().menu_open = false;

        // Typing in the Outliner's search: its Esc ends the typing only.
        app.world_mut().resource_mut::<EditorState>().typing = true;
        press(&mut app);
        assert_eq!(mode(&app), EngineMode::Playing);
        app.world_mut().resource_mut::<EditorState>().typing = false;

        // Neither: Esc stops Play.
        press(&mut app);
        assert_eq!(mode(&app), EngineMode::Editing);
    }

    #[test]
    fn the_editors_esc_and_shift_f1_in_play_arent_the_games() {
        use bevy::{
            input::mouse::MouseButtonInput,
            window::{CursorGrabMode, PrimaryWindow},
        };
        use nos_engine::input_actions::InputActions;
        let mut app = test_app_with(60.0, (WidgetPlugin, play_in_editor_keys));
        app.init_resource::<EditorState>();
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
        // The game binds Esc, F1 and the left button, as a game would.
        let mut actions = app.world_mut().resource_mut::<InputActions>();
        actions.bind_key("Game", "Pause", KeyCode::Escape, Vec3::X);
        actions.bind_key("Game", "Help", KeyCode::F1, Vec3::X);
        actions.bind_key("Game", "Fire", MouseButton::Left, Vec3::X);
        actions.add_context("Game", 0, true);
        app.update();
        let seen = |app: &App, action: &str| {
            let state = app.world().resource::<InputActions>().state(action);
            state.down || state.started
        };
        let grabbed = |app: &App| app.world().get::<Window>(window).unwrap().cursor_options.grab_mode != CursorGrabMode::None;
        let send_key = |app: &mut App, key_code, state| {
            let logical_key = Key::Dead(None);
            app.world_mut().send_event(KeyboardInput { key_code, logical_key, state, text: None, repeat: false, window });
        };
        let click = |app: &mut App, state| {
            app.world_mut().send_event(MouseButtonInput { button: MouseButton::Left, state, window });
            app.update();
        };
        assert!(grabbed(&app));

        // Shift+F1 frees the mouse; the game sees no F1 and keeps its mode.
        send_key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
        send_key(&mut app, KeyCode::F1, ButtonState::Pressed);
        app.update();
        assert!(!grabbed(&app), "freed");
        assert!(!seen(&app, "Help"));
        assert_eq!(app.world().resource::<nos_engine::player::PlayerInput>().mode, nos_engine::player::InputMode::Game);
        send_key(&mut app, KeyCode::F1, ButtonState::Released);
        send_key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
        app.update();

        // A click on a panel is the editor's: the game doesn't fire, the mouse stays free.
        click(&mut app, ButtonState::Pressed);
        assert!(!seen(&app, "Fire") && !grabbed(&app));
        click(&mut app, ButtonState::Released);
        // One in the viewport takes it back (and is the game's).
        app.world_mut().resource_mut::<EditorState>().viewport_hovered = true;
        click(&mut app, ButtonState::Pressed);
        assert!(grabbed(&app), "taken back");
        click(&mut app, ButtonState::Released);

        // Esc stops Play, and the game never sees it.
        send_key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        assert_eq!(*app.world().resource::<State<EngineMode>>().get(), EngineMode::Editing);
        assert!(!app.world().resource::<ButtonInput<KeyCode>>().just_pressed(KeyCode::Escape), "not Unselect All either");
    }
    /// The Pause key holds the game, the mouse the editor's meanwhile, and lets
    /// it go on, the mouse the game's again; the game sees nothing of the key, nor
    /// of its repeat. Step's key, given one, lets a frame by.
    #[test]
    fn the_pause_key_holds_the_game_and_frees_the_mouse() {
        use bevy::window::{CursorGrabMode, PrimaryWindow};
        use nos_engine::{input_actions::InputActions, pause::is_held, player::{set_input_mode, InputMode, PlayerInput}};
        let mut app = test_app_with(60.0, (WidgetPlugin, play_in_editor_keys, crate::play_pause::build));
        app.init_resource::<EditorState>();
        let mut preferences = Preferences::default();
        preferences.shortcuts.set(Command::Menu(MenuCommand::Step), vec![crate::shortcuts::Chord::key(KeyCode::F10)]);
        app.insert_resource(preferences);
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
        let mut actions = app.world_mut().resource_mut::<InputActions>();
        actions.bind_key("Game", "Break", KeyCode::Pause, Vec3::X);
        actions.add_context("Game", 0, true);
        app.update();
        app.update();
        // Whether the mouse is taken, and its cursor shows.
        let cursor = |app: &App| {
            let options = &app.world().get::<Window>(window).unwrap().cursor_options;
            (options.grab_mode != CursorGrabMode::None, options.visible)
        };
        let send = |app: &mut App, key_code, state, repeat| {
            app.world_mut().send_event(KeyboardInput { key_code, logical_key: Key::Dead(None), state, text: None, repeat, window });
            app.update();
        };
        let tap = |app: &mut App, key_code| {
            send(app, key_code, ButtonState::Pressed, false);
            send(app, key_code, ButtonState::Pressed, true);
            send(app, key_code, ButtonState::Released, false);
        };
        let seconds = |app: &App| app.world().resource::<Time>().elapsed_secs();
        let broke = |app: &App| app.world().resource::<InputActions>().state_when_paused("Break").down;
        assert_eq!(cursor(&app), (true, false), "the game's");

        tap(&mut app, KeyCode::Pause);
        assert!(is_held(app.world()), "its repeat doesn't let it go on");
        assert_eq!(cursor(&app), (false, true), "the editor's");
        let at = seconds(&app);
        tap(&mut app, KeyCode::F10);
        app.update();
        assert!((seconds(&app) - at - 1.0 / 60.0).abs() < 1e-4, "one frame");
        // A click in the viewport doesn't take the mouse from it.
        app.world_mut().resource_mut::<EditorState>().viewport_hovered = true;
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        app.update();
        assert_eq!(cursor(&app), (false, true));

        tap(&mut app, KeyCode::Pause);
        assert!(!is_held(app.world()) && !broke(&app));
        assert_eq!(cursor(&app), (true, false), "the game's again");

        // A menu of the game with its cursor hidden: shown while held, then hidden.
        set_input_mode(app.world_mut(), InputMode::Widgets);
        app.update();
        app.update();
        assert_eq!(cursor(&app), (false, false));
        tap(&mut app, KeyCode::Pause);
        assert_eq!(cursor(&app), (false, true));
        tap(&mut app, KeyCode::Pause);
        assert_eq!(cursor(&app), (false, false));
        app.world_mut().resource_mut::<PlayerInput>().show_mouse_cursor = true;
        app.update();

        // Held, Esc still stops Play, and playing again nothing is held.
        tap(&mut app, KeyCode::Pause);
        send(&mut app, KeyCode::Escape, ButtonState::Pressed, false);
        app.update();
        assert_eq!(*app.world().resource::<State<EngineMode>>().get(), EngineMode::Editing);
        assert!(!is_held(app.world()));
    }

    /// The game's mouse in the frames let by while it's held: its own to the
    /// game, the editor's after each, and given back on Resume as the game last
    /// left it.
    #[test]
    fn a_held_game_takes_and_frees_its_mouse_in_a_step() {
        use nos_engine::{
            actor::PlaySet,
            pause::step_frame,
            player::{is_mouse_captured, set_input_mode, set_mouse_captured, InputMode},
        };
        /// What the game does with the mouse in its next frame, and whether the
        /// mouse was its own in each so far.
        #[derive(Resource, Default)]
        struct Game(Option<bool>, Vec<bool>);
        fn play(world: &mut World) {
            let captured = is_mouse_captured(world);
            let mut game = world.resource_mut::<Game>();
            game.1.push(captured);
            if let Some(take) = game.0.take() {
                set_mouse_captured(world, take);
            }
        }
        let mut app = test_app_with(60.0, (WidgetPlugin, play_in_editor_keys, crate::play_pause::build));
        app.init_resource::<EditorState>().init_resource::<Preferences>().init_resource::<Game>();
        app.add_systems(Update, play.in_set(PlaySet::Actors));
        app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow));
        app.update();
        app.update();
        // The Pause key; gives what the game saw of its mouse meanwhile.
        let pause = |app: &mut App| {
            app.world_mut().resource_mut::<Game>().1.clear();
            for state in [ButtonState::Pressed, ButtonState::Released] {
                app.world_mut().send_event(KeyboardInput {
                    key_code: KeyCode::Pause,
                    logical_key: Key::Pause,
                    state,
                    text: None,
                    repeat: false,
                    window: Entity::PLACEHOLDER,
                });
                app.update();
            }
            std::mem::take(&mut app.world_mut().resource_mut::<Game>().1)
        };
        let step = |app: &mut App, asks: Option<bool>| {
            app.world_mut().resource_mut::<Game>().0 = asks;
            step_frame(app.world_mut());
            app.update();
            assert!(!is_mouse_captured(app.world()), "the editor's after it");
            app.update();
            let saw = std::mem::take(&mut app.world_mut().resource_mut::<Game>().1);
            assert_eq!(saw.len(), 1, "one frame");
            saw[0]
        };
        assert!(is_mouse_captured(app.world()));
        assert_eq!(pause(&mut app), [true], "also in the frame Pause is pressed in");
        assert!(!is_mouse_captured(app.world()));
        assert!(step(&mut app, None) && step(&mut app, None));
        // Freed in a step: so it stays, also on Resume.
        assert!(step(&mut app, Some(false)) && !step(&mut app, None));
        pause(&mut app);
        assert!(!is_mouse_captured(app.world()));
        // Taken in one: the game's on Resume.
        pause(&mut app);
        assert!(!step(&mut app, Some(true)) && step(&mut app, None));
        pause(&mut app);
        assert!(is_mouse_captured(app.world()));
        // Freed in the very frame Pause is pressed in.
        app.world_mut().resource_mut::<Game>().0 = Some(false);
        pause(&mut app);
        pause(&mut app);
        assert!(!is_mouse_captured(app.world()));
        // A menu opened in a step frees it, one closed takes it.
        set_mouse_captured(app.world_mut(), true);
        pause(&mut app);
        set_input_mode(app.world_mut(), InputMode::Widgets);
        assert!(!step(&mut app, None));
        set_input_mode(app.world_mut(), InputMode::Game);
        app.update();
        assert!(!is_mouse_captured(app.world()), "the editor's while held");
        pause(&mut app);
        assert!(is_mouse_captured(app.world()));
    }

    /// Tab while playing doesn't move the focus into the editor's panels, which
    /// would then have every key; in a field that has it, it goes on as ever.
    #[test]
    fn tab_while_playing_stays_the_games() {
        let mut app = test_app_with(60.0, (WidgetPlugin, play_in_editor_keys));
        app.init_resource::<EditorState>();
        let tab = egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        let input = EguiInput(egui::RawInput { events: vec![tab], ..default() });
        let panels = app.world_mut().spawn((EguiContext::default(), input)).id();
        let mut field = String::new();
        // What the panels are given, drawn as the editor draws them.
        let mut draw = |app: &mut App| {
            let input = app.world().get::<EguiInput>(panels).unwrap().0.clone();
            let ctx = app.world_mut().get_mut::<EguiContext>(panels).unwrap().get_mut().clone();
            let given = input.events.len();
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| ui.add(egui::TextEdit::singleline(&mut field).id(egui::Id::new("field"))));
            });
            (given, ctx.wants_keyboard_input())
        };
        app.update();
        assert_eq!(draw(&mut app), (0, false), "the keys are still the game's");
        // Clicked into a field: it's the panels', to the next field.
        let ctx = app.world_mut().get_mut::<EguiContext>(panels).unwrap().get_mut().clone();
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("field")));
        let tab = egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        app.world_mut().get_mut::<EguiInput>(panels).unwrap().events = vec![tab];
        app.update();
        assert_eq!(app.world().get::<EguiInput>(panels).unwrap().events.len(), 1);
        // Play starting takes the keys from whatever had them.
        leave_the_panels(app.world_mut());
        assert!(!ctx.wants_keyboard_input());
    }
}
