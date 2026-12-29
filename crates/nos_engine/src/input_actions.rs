//! Input actions and mapping contexts: game code names what the player can do
//! ("Use", "Jump", "Move", "Look") and binds keys, mouse buttons and the mouse's
//! movement to it in mapping
//! contexts it turns on and off. It reads the action, not the key, so the keys
//! can change while playing (an options menu rebinding them) without the code
//! that reads them changing. Unreal: Enhanced Input (`UInputAction`,
//! `UInputMappingContext`, `UEnhancedInputLocalPlayerSubsystem`); Unity: the
//! Input System's actions and action maps.
//!
//! The keys a game ships with are in its project file (`project.ron`'s `input`,
//! [`ProjectInput`]; Unreal: Input Mapping Context assets and Enhanced Input's
//! Default Mapping Contexts), made as play starts. Game code reaches them through
//! `ctx.input()` ([`InputGroup`](crate::actor::group::InputGroup)), in C++
//! `input.action_started("Jump")`, and may bind more, rebind and turn contexts on
//! and off (`input.bind_key(...)`, `input.add_context(...)`). The engine binds no
//! key of its own: every action and context is the game's, forgotten when play
//! stops and made again from the project file when it starts.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;

use crate::{
    game_window::is_input_away,
    pause::not_held,
    player::{InputMode, LookDelta, PlayerInput, PlayerKeysSet},
    project::{ProjectInput, ProjectSettings},
    settings::UserSettings,
    widget, EngineMode,
};

pub struct InputActionsPlugin;

impl Plugin for InputActionsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InputActions>()
            .add_systems(
                PreUpdate,
                // After the keys held through a mode change or typing were let go of.
                // Held by the editor, nothing reads them: the keys held as it goes
                // on are what counts then.
                update_actions.run_if(in_state(EngineMode::Playing)).run_if(not_held).after(PlayerKeysSet),
            )
            // Before any class's on_begin, which runs in Update.
            .add_systems(OnEnter(EngineMode::Playing), use_project_input)
            .add_systems(OnExit(EngineMode::Playing), forget_actions)
            .add_systems(crate::level::opening::LevelClosedInPlay, contexts_as_at_start);
    }
}

/// A key, a mouse button or a mouse axis an action can be bound to. By name (for
/// C++ and fields): `"A"`–`"Z"`, `"0"`–`"9"`, `"F1"`–`"F12"`, `"Space"`, `"Enter"`,
/// `"Escape"`, `"Tab"`, `"Backspace"`, `"Shift"`, `"Ctrl"`, `"Alt"`,
/// `"RightShift"`, `"RightCtrl"`, `"RightAlt"`, `"Up"`, `"Down"`, `"Left"`,
/// `"Right"`, `"MouseLeft"`, `"MouseRight"`, `"MouseMiddle"`, `"MouseBack"`,
/// `"MouseForward"`, `"MouseX"`, `"MouseY"`, `"MouseXY"`.
/// Unreal: `FKey` (`EKeys`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputKey {
    Key(KeyCode),
    Mouse(MouseButton),
    /// How far the mouse moved this frame: not held like a key, it gives an
    /// amount every frame it moves.
    MouseAxis(MouseAxis),
}

/// How far the mouse moved this frame, in pixels, as a key of an action: up is
/// + (as Unreal's, the other way from the screen's). Nothing while the mouse
/// isn't the game's to turn the view with (freed with Esc, in
/// [`InputMode::GameAndWidgets`] or [`InputMode::Widgets`]) or a text box has
/// the keys. Unreal: `EKeys::MouseX`, `MouseY`, `Mouse2D`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseAxis {
    /// Across, right +. `"MouseX"`; Unreal's `Mouse X`.
    X,
    /// Up and down, up +. `"MouseY"`; Unreal's `Mouse Y`.
    Y,
    /// Both: x across, y up and down. `"MouseXY"`; Unreal's `Mouse XY 2D-Axis`.
    XY,
}

impl MouseAxis {
    /// What a binding with `value` adds to its action when the mouse moved
    /// `moved` pixels (x right, y up): `X` and `Y` give `value` times their
    /// amount, `XY` gives its x times `value.x` and its y times `value.y`
    /// (Unreal's Scalar modifier; a negative number is Negate).
    pub fn value(self, moved: Vec2, value: Vec3) -> Vec3 {
        match self {
            MouseAxis::X => value * moved.x,
            MouseAxis::Y => value * moved.y,
            MouseAxis::XY => Vec3::new(moved.x * value.x, moved.y * value.y, 0.0),
        }
    }
}

impl From<MouseAxis> for InputKey {
    fn from(axis: MouseAxis) -> Self {
        InputKey::MouseAxis(axis)
    }
}

impl From<KeyCode> for InputKey {
    fn from(key: KeyCode) -> Self {
        InputKey::Key(key)
    }
}

impl From<MouseButton> for InputKey {
    fn from(button: MouseButton) -> Self {
        InputKey::Mouse(button)
    }
}

impl InputKey {
    /// The key or button with this name, any case: every name [`name`](Self::name)
    /// gives, and Bevy's `KeyCode` names too ("KeyE", "ArrowUp", "Numpad1");
    /// `None` for one it doesn't know.
    pub fn from_name(name: &str) -> Option<Self> {
        let upper = name.to_ascii_uppercase();
        if let Some(n) = upper.strip_prefix("MOUSEOTHER").and_then(|n| n.parse::<u16>().ok()) {
            return Some(MouseButton::Other(n).into());
        }
        match upper.as_str() {
            "MOUSELEFT" => Some(MouseButton::Left.into()),
            "MOUSERIGHT" => Some(MouseButton::Right.into()),
            "MOUSEMIDDLE" => Some(MouseButton::Middle.into()),
            "MOUSEBACK" => Some(MouseButton::Back.into()),
            "MOUSEFORWARD" => Some(MouseButton::Forward.into()),
            "MOUSEX" => Some(MouseAxis::X.into()),
            "MOUSEY" => Some(MouseAxis::Y.into()),
            "MOUSEXY" => Some(MouseAxis::XY.into()),
            _ => key_code(name).map(InputKey::Key),
        }
    }

    /// Its name as [`InputKey::from_name`] takes it ("E", "Space", "MouseLeft"),
    /// to show the player which key does what. A key without a short name of
    /// ours gets Bevy's `KeyCode` name ("Numpad1", "Comma", "PageUp", "F13"),
    /// which `from_name` reads back too; only a key Bevy doesn't know
    /// (`KeyCode::Unidentified`) has a name nothing reads.
    pub fn name(self) -> String {
        use KeyCode::*;
        let key = match self {
            InputKey::Mouse(MouseButton::Left) => return "MouseLeft".into(),
            InputKey::Mouse(MouseButton::Right) => return "MouseRight".into(),
            InputKey::Mouse(MouseButton::Middle) => return "MouseMiddle".into(),
            InputKey::Mouse(MouseButton::Back) => return "MouseBack".into(),
            InputKey::Mouse(MouseButton::Forward) => return "MouseForward".into(),
            InputKey::Mouse(MouseButton::Other(n)) => return format!("MouseOther{n}"),
            InputKey::MouseAxis(axis) => return format!("Mouse{axis:?}"),
            InputKey::Key(key) => key,
        };
        let debug = format!("{key:?}");
        if let Some(rest) = debug.strip_prefix("Key").or_else(|| debug.strip_prefix("Digit")) {
            return rest.into();
        }
        match key {
            ShiftLeft => "Shift",
            ControlLeft => "Ctrl",
            AltLeft => "Alt",
            ShiftRight => "RightShift",
            ControlRight => "RightCtrl",
            AltRight => "RightAlt",
            ArrowUp => "Up",
            ArrowDown => "Down",
            ArrowLeft => "Left",
            ArrowRight => "Right",
            _ => return debug, // Space, Enter, Escape, Tab, Backspace, F1...
        }
        .into()
    }
}

/// A key by the name printed on it: `"E"`, `"7"`, `"F1"`, `"Space"`, `"Shift"`,
/// `"Up"` (any case), or any other key by Bevy's `KeyCode` name (`"Comma"`,
/// `"Numpad1"`, `"PageUp"`, `"F13"`, also `"KeyE"`, `"ArrowUp"`): every name
/// [`InputKey::name`] gives. `None` for one it doesn't know.
pub fn key_code(name: &str) -> Option<KeyCode> {
    use KeyCode::*;
    const LETTERS: [KeyCode; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const DIGITS: [KeyCode; 10] =
        [Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9];
    let upper = name.to_ascii_uppercase();
    let mut chars = upper.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return match c {
            'A'..='Z' => Some(LETTERS[c as usize - 'A' as usize]),
            '0'..='9' => Some(DIGITS[c as usize - '0' as usize]),
            _ => None,
        };
    }
    Some(match upper.as_str() {
        "SPACE" => Space,
        "ENTER" => Enter,
        "ESCAPE" => Escape,
        "TAB" => Tab,
        "BACKSPACE" => Backspace,
        "SHIFT" => ShiftLeft,
        "CTRL" => ControlLeft,
        "ALT" => AltLeft,
        "RIGHTSHIFT" => ShiftRight,
        "RIGHTCTRL" => ControlRight,
        "RIGHTALT" => AltRight,
        "UP" => ArrowUp,
        "DOWN" => ArrowDown,
        "LEFT" => ArrowLeft,
        "RIGHT" => ArrowRight,
        // Bevy's own name for any other key.
        _ => return KEYS_BY_BEVY_NAME.get(&upper).copied(),
    })
}

/// [`ALL_KEYS`] by Bevy's name in capitals, made once (C++ asks by name every frame).
static KEYS_BY_BEVY_NAME: std::sync::LazyLock<std::collections::HashMap<String, KeyCode>> =
    std::sync::LazyLock::new(|| ALL_KEYS.iter().map(|&k| (format!("{k:?}").to_ascii_uppercase(), k)).collect());

/// Every `KeyCode` Bevy names (all but `Unidentified`), for [`key_code`].
pub const ALL_KEYS: &[KeyCode] = {
    use KeyCode::*;
    &[
        Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1, Digit2, Digit3, Digit4,
        Digit5, Digit6, Digit7, Digit8, Digit9, Equal, IntlBackslash, IntlRo, IntlYen, KeyA, KeyB, KeyC,
        KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS,
        KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ, Minus, Period, Quote, Semicolon, Slash, AltLeft,
        AltRight, Backspace, CapsLock, ContextMenu, ControlLeft, ControlRight, Enter, SuperLeft,
        SuperRight, ShiftLeft, ShiftRight, Space, Tab, Convert, KanaMode, Lang1, Lang2, Lang3, Lang4,
        Lang5, NonConvert, Delete, End, Help, Home, Insert, PageDown, PageUp, ArrowDown, ArrowLeft,
        ArrowRight, ArrowUp, NumLock, Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6,
        Numpad7, Numpad8, Numpad9, NumpadAdd, NumpadBackspace, NumpadClear, NumpadClearEntry,
        NumpadComma, NumpadDecimal, NumpadDivide, NumpadEnter, NumpadEqual, NumpadHash,
        NumpadMemoryAdd, NumpadMemoryClear, NumpadMemoryRecall, NumpadMemoryStore,
        NumpadMemorySubtract, NumpadMultiply, NumpadParenLeft, NumpadParenRight, NumpadStar,
        NumpadSubtract, Escape, Fn, FnLock, PrintScreen, ScrollLock, Pause, BrowserBack,
        BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop,
        Eject, LaunchApp1, LaunchApp2, LaunchMail, MediaPlayPause, MediaSelect, MediaStop,
        MediaTrackNext, MediaTrackPrevious, Power, Sleep, AudioVolumeDown, AudioVolumeMute,
        AudioVolumeUp, WakeUp, Meta, Hyper, Turbo, Abort, Resume, Suspend, Again, Copy, Cut, Find,
        Open, Paste, Props, Select, Undo, Hiragana, Katakana, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10,
        F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24, F25, F26, F27, F28,
        F29, F30, F31, F32, F33, F34, F35,
    ]
};

/// Whether the game reads the player's keys now: not while a text box has them,
/// nor in [`InputMode::Widgets`], nor while a tool has them.
pub(crate) fn game_reads_keys(world: &World) -> bool {
    !widget::input::typing(world)
        && !is_input_away(world)
        && world.get_resource::<PlayerInput>().is_none_or(|i| i.mode != InputMode::Widgets)
}

/// One key bound to an action, and what it gives the action while held.
#[derive(Clone, Debug, PartialEq)]
struct Binding {
    action: String,
    key: InputKey,
    /// Added to the action's value while the key is held (Unreal: the
    /// mapping's Negate, Swizzle and Scalar modifiers on a key's 1); for a
    /// mouse axis, times how far it moved ([`MouseAxis::value`]).
    value: Vec3,
}

/// How near two binding values count as the same (a value written in a file).
const SAME_VALUE: f32 = 0.001;

/// One row of the keys the player chose: in `context`, the keys bound to
/// `action` that give `value` are played as `key` instead, or as none (the
/// player took the row's key off). Unreal: an `FPlayerKeyMapping` of a key
/// profile (its mapping name being our context, action and value).
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerKey {
    pub context: String,
    pub action: String,
    pub value: Vec3,
    pub key: Option<InputKey>,
}

impl PlayerKey {
    fn is_row(&self, context: &str, action: &str, value: Vec3) -> bool {
        self.context == context && self.action == action && (self.value - value).abs().max_element() < SAME_VALUE
    }
}

/// The keys the player chose in place of the game's, by row (a context, an
/// action and the value its keys give, so each of "Move"'s four directions is a
/// row). They sit on top of the bindings made from the project file and by game
/// code, whenever those are made: a row's keys are played as the player's one
/// key. A row with no binding under it does nothing. Kept in the player's
/// [`game_settings.ron`](crate::settings::GAME_SETTINGS_FILE) with their other
/// settings. Unreal: `UEnhancedInputUserSettings`' key profile
/// (`UEnhancedPlayerMappableKeyProfile`), saved with `SaveSettings`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Vec<PlayerKeyLine>", into = "Vec<PlayerKeyLine>")]
pub struct PlayerKeys {
    rows: Vec<PlayerKey>,
}

impl PlayerKeys {
    fn set(&mut self, context: &str, action: &str, value: Vec3, key: Option<InputKey>) -> bool {
        if context.is_empty() || action.is_empty() || !value.is_finite() {
            return false;
        }
        match self.rows.iter_mut().find(|r| r.is_row(context, action, value)) {
            Some(row) => row.key = key,
            None => self.rows.push(PlayerKey { context: context.to_owned(), action: action.to_owned(), value, key }),
        }
        true
    }

    /// The row's keys played as `key`; false (nothing kept) for an empty context
    /// or action, or a value that isn't a number. Unreal: `MapPlayerKey`.
    pub fn bind(&mut self, context: &str, action: &str, key: InputKey, value: Vec3) -> bool {
        self.set(context, action, value, Some(key))
    }

    /// The row's keys played as none: the action isn't reached through that row
    /// until it's bound or reset again. Unreal: `UnMapPlayerKey`.
    pub fn unbind(&mut self, context: &str, action: &str, value: Vec3) -> bool {
        self.set(context, action, value, None)
    }

    /// The row back to the game's keys; false if the player had chosen none for
    /// it. Unreal: `ResetAllPlayerKeysInRow`.
    pub fn reset(&mut self, context: &str, action: &str, value: Vec3) -> bool {
        let before = self.rows.len();
        self.rows.retain(|r| !r.is_row(context, action, value));
        self.rows.len() != before
    }

    /// Every row back to the game's keys. Unreal: `ResetKeyProfileToDefault`.
    pub fn reset_all(&mut self) {
        self.rows.clear();
    }

    /// What the player chose for the row: `None` if nothing (the game's keys),
    /// `Some(None)` if no key.
    pub fn key(&self, context: &str, action: &str, value: Vec3) -> Option<Option<InputKey>> {
        self.rows.iter().find(|r| r.is_row(context, action, value)).map(|r| r.key)
    }

    /// Every row chosen, in the order first chosen.
    pub fn rows(&self) -> &[PlayerKey] {
        &self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// A [`PlayerKey`] as written in the player's file: the key by its name, ""
/// for none.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct PlayerKeyLine {
    context: String,
    action: String,
    value: [f32; 3],
    key: String,
}

impl From<Vec<PlayerKeyLine>> for PlayerKeys {
    /// A line whose key no key is called, or without a context or action, is
    /// left out (said in the log); of two for one row, the later counts.
    fn from(lines: Vec<PlayerKeyLine>) -> Self {
        let mut keys = PlayerKeys::default();
        for line in lines {
            let value = Vec3::from_array(line.value);
            let name = line.key.trim();
            let kept = match InputKey::from_name(name) {
                _ if name.is_empty() => keys.unbind(&line.context, &line.action, value),
                Some(key) => keys.bind(&line.context, &line.action, key, value),
                None => false,
            };
            if !kept {
                warn!("the player's keys: {}: {}: \"{name}\" is left out", line.context, line.action);
            }
        }
        keys
    }
}

impl From<PlayerKeys> for Vec<PlayerKeyLine> {
    fn from(keys: PlayerKeys) -> Self {
        keys.rows
            .into_iter()
            .map(|r| PlayerKeyLine {
                context: r.context,
                action: r.action,
                value: r.value.to_array(),
                key: r.key.map(InputKey::name).unwrap_or_default(),
            })
            .collect()
    }
}

/// What the player's keys and mouse do this frame, for [`InputActions::update`].
#[derive(Clone, Debug, Default)]
pub struct HeldInput {
    /// The keys and mouse buttons held.
    pub keys: HashSet<InputKey>,
    /// How far the mouse moved this frame, in pixels, x right and y up.
    pub mouse_moved: Vec2,
}

impl HeldInput {
    /// These keys held, the mouse still.
    pub fn keys(keys: impl IntoIterator<Item = InputKey>) -> Self {
        Self { keys: keys.into_iter().collect(), mouse_moved: Vec2::ZERO }
    }
}

/// A named set of bindings, on (with a priority) or off.
#[derive(Clone, Debug, Default)]
struct MappingContext {
    name: String,
    /// While it's on; higher goes first.
    priority: Option<i32>,
    bindings: Vec<Binding>,
}

/// What an action did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActionState {
    /// The values of its held keys added up (zero when none is).
    pub value: Vec3,
    /// A key of it is held: its value isn't zero (Unreal: `ETriggerEvent::Triggered`
    /// with the default trigger).
    pub down: bool,
    /// It went down this frame (`ETriggerEvent::Started`).
    pub started: bool,
    /// It went up this frame (`ETriggerEvent::Completed`).
    pub completed: bool,
}

/// The game's mapping contexts and what its actions do this frame, worked out
/// as each frame starts. Made from the project's keys as play starts
/// ([`add_project_input`](Self::add_project_input)) and from game code with
/// `ctx.input()`; forgotten when play stops.
#[derive(Resource, Default, Debug)]
pub struct InputActions {
    contexts: Vec<MappingContext>,
    /// Every action, worked out every frame.
    actions: HashMap<String, ActionState>,
    /// The same for the game: not worked out in frames it's paused, so a key
    /// let go of meanwhile goes up in the first frame it plays on.
    game_actions: HashMap<String, ActionState>,
    /// The last update was in a paused frame.
    paused: bool,
    /// The bindings that counted at the last update, and the keys held then.
    live: HashSet<Live>,
    held_before: HashSet<InputKey>,
    /// Bindings that went live while their key was held: left out until it's
    /// let go of (Unreal: `FModifyContextOptions::bIgnoreAllPressedKeysUntilRelease`).
    ignored: HashSet<Live>,
    /// Contexts turned on since the last update whose held keys count at once.
    keep_held: HashSet<String>,
    /// The keys the player chose, on top of the bindings: the player's settings'
    /// as play starts, changed with them.
    player_keys: PlayerKeys,
}

/// A binding that counts: its context, action and key.
type Live = (String, String, InputKey);

impl InputActions {
    fn context_mut(&mut self, name: &str) -> &mut MappingContext {
        if let Some(i) = self.contexts.iter().position(|c| c.name == name) {
            return &mut self.contexts[i];
        }
        self.contexts.push(MappingContext { name: name.to_string(), ..default() });
        self.contexts.last_mut().unwrap()
    }

    /// Binds `key` to `action` in `context` (made if it isn't there yet): while
    /// held, it adds `value` to the action's value. Bound again, the value
    /// changes. A key held as it's bound in a context that's on counts once it's
    /// let go of and pressed again. Unreal: `UInputMappingContext::MapKey` with
    /// modifiers.
    pub fn bind_key(&mut self, context: &str, action: &str, key: impl Into<InputKey>, value: Vec3) {
        let key = key.into();
        let bindings = &mut self.context_mut(context).bindings;
        match bindings.iter_mut().find(|b| b.action == action && b.key == key) {
            Some(binding) => binding.value = value,
            None => bindings.push(Binding { action: action.to_string(), key, value }),
        }
    }

    /// Takes `key` off `action` in `context`; false if it wasn't bound there.
    /// Unreal: `UInputMappingContext::UnmapKey`.
    pub fn unbind_key(&mut self, context: &str, action: &str, key: impl Into<InputKey>) -> bool {
        let key = key.into();
        let Some(c) = self.contexts.iter_mut().find(|c| c.name == context) else { return false };
        let before = c.bindings.len();
        c.bindings.retain(|b| !(b.action == action && b.key == key));
        c.bindings.len() != before
    }

    /// What `key` gives `action` in `context` while held (the `value` it was
    /// bound with); `None` if it isn't bound there. Unreal: the modifiers of
    /// the key's `FEnhancedActionKeyMapping` in `UInputMappingContext::GetMappings`.
    pub fn binding_value(&self, context: &str, action: &str, key: impl Into<InputKey>) -> Option<Vec3> {
        let key = key.into();
        let c = self.contexts.iter().find(|c| c.name == context)?;
        self.bindings_of(c).into_iter().find(|b| b.action == action && b.key == key).map(|b| b.value)
    }

    /// The keys the player chose, played in place of the game's.
    pub fn player_keys(&self) -> &PlayerKeys {
        &self.player_keys
    }

    /// The player's keys, played from the next update on. Unreal: the Enhanced
    /// Input subsystem rebuilding its mappings once the user settings change.
    pub fn set_player_keys(&mut self, keys: PlayerKeys) {
        self.player_keys = keys;
    }

    /// The bindings of `context` as played: each key the player chose for a row
    /// in place of the row's, one binding of an action per key. A key the player
    /// chose for a row wins over the game's binding of the same action and key
    /// in another row (BACK chosen as W: W goes back, FORWARD has none left);
    /// of two the player chose, or two of the game's, the first counts.
    fn bindings_of(&self, context: &MappingContext) -> Vec<Binding> {
        if self.player_keys.is_empty() {
            return context.bindings.clone();
        }
        // Each binding as played, and whether the player chose its key.
        let chosen: Vec<(Binding, bool)> = context
            .bindings
            .iter()
            .filter_map(|b| match self.player_keys.key(&context.name, &b.action, b.value) {
                None => Some((b.clone(), false)),
                Some(None) => None,
                Some(Some(key)) => Some((Binding { action: b.action.clone(), key, value: b.value }, true)),
            })
            .collect();
        let players: Vec<(&str, InputKey)> =
            chosen.iter().filter(|(_, mine)| *mine).map(|(b, _)| (b.action.as_str(), b.key)).collect();
        let mut played: Vec<Binding> = Vec::new();
        for (b, mine) in &chosen {
            let taken_by_player = !mine && players.contains(&(b.action.as_str(), b.key));
            if !taken_by_player && !played.iter().any(|p| p.action == b.action && p.key == b.key) {
                played.push(b.clone());
            }
        }
        played
    }

    /// Takes every key off `action` in `context`. Unreal:
    /// `UInputMappingContext::UnmapAllKeysFromAction`.
    pub fn unbind_action(&mut self, context: &str, action: &str) {
        if let Some(c) = self.contexts.iter_mut().find(|c| c.name == context) {
            c.bindings.retain(|b| b.action != action);
        }
    }

    /// Turns `context` on with `priority` (made if it isn't there yet; already
    /// on, its priority changes). With `ignore_held_keys` (what Unreal does
    /// unless told otherwise), a key held now doesn't start its actions here
    /// until it's let go of and pressed again: the Tab that opened a menu doesn't
    /// close it through the menu's context. Unreal: `AddMappingContext` with
    /// `FModifyContextOptions::bIgnoreAllPressedKeysUntilRelease`.
    pub fn add_context(&mut self, context: &str, priority: i32, ignore_held_keys: bool) {
        self.context_mut(context).priority = Some(priority);
        if ignore_held_keys {
            self.keep_held.remove(context);
        } else {
            self.keep_held.insert(context.to_string());
        }
    }

    /// Turns `context` off; its bindings stay for when it's on again. A key it
    /// took from a lower context and that's still held counts there once it's
    /// pressed again. Unreal: `RemoveMappingContext`.
    pub fn remove_context(&mut self, context: &str) {
        if let Some(c) = self.contexts.iter_mut().find(|c| c.name == context) {
            c.priority = None;
        }
    }

    /// Unreal: `HasMappingContext`.
    pub fn has_context(&self, context: &str) -> bool {
        self.contexts.iter().any(|c| c.name == context && c.priority.is_some())
    }

    /// The contexts that are on, highest priority first (in the order they were
    /// made where equal), each with the bindings that count: a key bound in a
    /// context that's on is only that context's, and those of equal priority
    /// (Unreal: the action's Consume Input).
    fn live_bindings(&self) -> Vec<(&str, Binding)> {
        let mut on: Vec<&MappingContext> = self.contexts.iter().filter(|c| c.priority.is_some()).collect();
        on.sort_by_key(|c| std::cmp::Reverse(c.priority));
        let on: Vec<(&MappingContext, Vec<Binding>)> = on.into_iter().map(|c| (c, self.bindings_of(c))).collect();
        let mut owner: HashMap<InputKey, i32> = HashMap::new();
        for (c, bindings) in &on {
            for b in bindings {
                owner.entry(b.key).or_insert(c.priority.unwrap_or_default());
            }
        }
        let owner = &owner;
        on.into_iter()
            .flat_map(|(c, bindings)| {
                bindings.into_iter().filter(move |b| owner.get(&b.key) == c.priority.as_ref()).map(move |b| (c.name.as_str(), b))
            })
            .collect()
    }

    /// Works out each action's value from the keys held and the mouse's
    /// movement now, and what went down and up since the last time. In a frame
    /// the game is `paused`, only what [`state_when_paused`](Self::state_when_paused)
    /// gives changes; what the game reads goes on from there after the pause.
    pub fn update(&mut self, input: &HeldInput, paused: bool) {
        let held = &input.keys;
        let live: Vec<(Live, Vec3)> = self
            .live_bindings()
            .into_iter()
            .map(|(c, b)| ((c.to_string(), b.action, b.key), b.value))
            .collect();
        // A binding that's begun to count (bound, its context on, a key taken
        // from or given back to another context) while its key was already held
        // waits for the key to be let go of.
        for (binding, _) in &live {
            let new = !self.live.contains(binding) && self.held_before.contains(&binding.2);
            if new && !self.keep_held.contains(&binding.0) {
                self.ignored.insert(binding.clone());
            }
        }
        self.live = live.iter().map(|(b, _)| b.clone()).collect();
        let still = &self.live;
        self.ignored.retain(|b| held.contains(&b.2) && still.contains(b));
        self.keep_held.clear();
        self.held_before = held.clone();

        let mut values: HashMap<String, Vec3> = HashMap::new();
        for (binding, add) in live {
            let add = match binding.2 {
                // An axis isn't held: it gives what it moved, every frame.
                InputKey::MouseAxis(axis) => axis.value(input.mouse_moved, add),
                _ if held.contains(&binding.2) && !self.ignored.contains(&binding) => add,
                _ => Vec3::ZERO,
            };
            *values.entry(binding.1).or_default() += add;
        }
        self.paused = paused;
        if !paused {
            go_on(&mut self.game_actions, &values);
        }
        go_on(&mut self.actions, &values);
    }

    /// What `action` does this frame for the game; all zero for one that's not
    /// bound or held, and for every action while the game is paused.
    pub fn state(&self, action: &str) -> ActionState {
        if self.paused {
            return ActionState::default();
        }
        self.game_actions.get(action).copied().unwrap_or_default()
    }

    /// What `action` does this frame, also while the game is paused, for a
    /// class that ticks then ([`Actor::TICKS_WHEN_PAUSED`](crate::actor::Actor::TICKS_WHEN_PAUSED)).
    /// Unreal: an action with `UInputAction::bTriggerWhenPaused`.
    pub fn state_when_paused(&self, action: &str) -> ActionState {
        self.actions.get(action).copied().unwrap_or_default()
    }

    /// Makes the project's mapping contexts (`project.ron`'s `input`): each
    /// context with its keys bound, turned on with its priority when it's on at
    /// start. Contexts and keys already made stay, and one in both gets the
    /// project's keys added. A binding with no key (an action listed without
    /// one yet) binds nothing. Gives what couldn't be used (a key name it
    /// doesn't know, a binding without an action, a context without a name),
    /// which is left out. The engine calls it as play starts; Unreal: the Enhanced Input
    /// local player subsystem adding the Default Mapping Contexts.
    pub fn add_project_input(&mut self, input: &ProjectInput) -> Vec<String> {
        let mut problems = Vec::new();
        for context in &input.contexts {
            let name = context.name.trim();
            if name.is_empty() {
                problems.push(format!("a mapping context without a name ({} keys) is left out", context.bindings.len()));
                continue;
            }
            self.context_mut(name);
            for binding in &context.bindings {
                let (action, key) = (binding.action.trim(), binding.key.trim());
                match InputKey::from_name(key) {
                    _ if action.is_empty() => problems.push(format!("{name}: the key \"{key}\" has no action")),
                    _ if key.is_empty() => {} // listed without a key yet
                    Some(found) => self.bind_key(name, action, found, Vec3::from_array(binding.value)),
                    None => problems.push(format!("{name}: {action}: no key is called \"{key}\"")),
                }
            }
            if context.on_at_start {
                self.add_context(name, context.priority, true);
            }
        }
        problems
    }

    /// The keys bound to `action` in the contexts that are on and that count
    /// (none taken by a context of higher priority), highest priority first.
    /// Unreal: `QueryKeysMappedToAction`.
    pub fn keys_for_action(&self, action: &str) -> Vec<InputKey> {
        let mut keys = Vec::new();
        for (_, b) in self.live_bindings() {
            if b.action == action && !keys.contains(&b.key) {
                keys.push(b.key);
            }
        }
        keys
    }
}

/// The actions' states one frame on, with their new `values`.
fn go_on(actions: &mut HashMap<String, ActionState>, values: &HashMap<String, Vec3>) {
    // Those no longer bound go up too.
    for (name, state) in actions.iter_mut() {
        if !values.contains_key(name) {
            *state = ActionState { completed: state.down, ..default() };
        }
    }
    for (name, &value) in values {
        let down = value != Vec3::ZERO;
        let was = actions.get(name).is_some_and(|s| s.down);
        if down || was {
            actions.insert(name.clone(), ActionState { value, down, started: down && !was, completed: !down && was });
        } else {
            actions.remove(name);
        }
    }
    actions.retain(|_, s| s.down || s.completed);
}

/// Each frame's action values, from the keys and buttons held and the mouse's
/// movement, when the game reads them (none while a text box has the keys or in
/// [`InputMode::Widgets`]: what's held then goes up). The mouse moves nothing
/// while it isn't the game's ([`LookDelta`] is zero then).
fn update_actions(world: &mut World) {
    let mut input = HeldInput::default();
    if game_reads_keys(world) {
        if let Some(keys) = world.get_resource::<ButtonInput<KeyCode>>() {
            input.keys.extend(keys.get_pressed().map(|k| InputKey::Key(*k)));
        }
        if let Some(buttons) = world.get_resource::<ButtonInput<MouseButton>>() {
            input.keys.extend(buttons.get_pressed().map(|b| InputKey::Mouse(*b)));
        }
        // The screen's y goes down; the axis's up.
        let moved = world.get_resource::<LookDelta>().map_or(Vec2::ZERO, |l| l.0);
        input.mouse_moved = Vec2::new(moved.x, -moved.y);
    }
    let paused = crate::pause::frame_paused(world);
    world.get_resource_or_init::<InputActions>().update(&input, paused);
}

/// The project's keys as play starts ([`InputActions::add_project_input`]), what
/// can't be used said in the log, and the keys the player chose on top of them
/// and of those game code binds (their settings', [`UserSettings::player_keys`]).
fn use_project_input(
    project: Option<Res<ProjectSettings>>,
    settings: Option<Res<UserSettings>>,
    mut actions: ResMut<InputActions>,
) {
    if let Some(settings) = settings {
        actions.set_player_keys(settings.player_keys().clone());
    }
    let Some(project) = project else { return };
    for problem in actions.add_project_input(&project.input) {
        warn!("Project Settings > Input: {problem}");
    }
}

/// Another level opened while playing: the mapping contexts are on and off as play
/// starts (the project's that are on at start, at their priority; the rest off), the
/// keys bound to them kept (those the player bound too), so the new level's classes
/// begin as they would in a game started there. Unreal: a new player controller's
/// pawn adding its mapping contexts again.
fn contexts_as_at_start(project: Option<Res<ProjectSettings>>, mut actions: ResMut<InputActions>) {
    for context in &mut actions.contexts {
        context.priority = None;
    }
    let Some(project) = project else { return };
    for context in project.input.contexts.iter().filter(|c| c.on_at_start && !c.name.trim().is_empty()) {
        actions.add_context(context.name.trim(), context.priority, true);
    }
}

/// The project's keys and the game's code make the contexts again when it plays again.
fn forget_actions(mut actions: ResMut<InputActions>) {
    *actions = InputActions::default();
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;

    use super::*;
    use crate::{
        player::set_input_mode,
        testing::{key, run, stop, test_app},
    };

    #[test]
    fn names_go_both_ways() {
        let names = [
            "E", "7", "F12", "Space", "Enter", "Escape", "Tab", "Shift", "Ctrl", "Alt", "RightShift", "RightCtrl",
            "RightAlt", "Up", "MouseLeft", "MouseRight", "MouseMiddle", "MouseBack", "MouseForward", "MouseX",
            "MouseY", "MouseXY",
        ];
        for name in names {
            let key = InputKey::from_name(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(key.name(), name);
        }
        assert_eq!(InputKey::from_name("e"), Some(KeyCode::KeyE.into()));
        assert_eq!(InputKey::from_name("mouseleft"), Some(MouseButton::Left.into()));
        assert_eq!(InputKey::from_name("nothing"), None);
        assert_eq!(InputKey::from(KeyCode::Numpad1).name(), "Numpad1");
    }

    #[test]
    fn every_keys_name_goes_both_ways() {
        // Every key Bevy names, by the name it shows (what keys_just_pressed
        // gives C++), in any case, and by Bevy's own name.
        for &code in ALL_KEYS {
            let name = InputKey::from(code).name();
            assert_eq!(InputKey::from_name(&name), Some(code.into()), "{name}");
            assert_eq!(key_code(&name.to_ascii_lowercase()), Some(code), "{name} in small letters");
            assert_eq!(key_code(&format!("{code:?}")), Some(code), "{code:?}");
        }
        assert_eq!(ALL_KEYS.len(), 194, "every KeyCode but Unidentified");
        for name in ["Comma", "Delete", "Home", "PageUp", "Numpad1", "F13", "F35", "CapsLock"] {
            assert_eq!(InputKey::from_name(name).map(InputKey::name).as_deref(), Some(name));
        }
        assert_eq!(key_code("ArrowUp"), Some(KeyCode::ArrowUp));
        assert_eq!(InputKey::from(KeyCode::ArrowUp).name(), "Up", "ours first");
        assert_eq!(key_code("F36"), None);
        // Mouse buttons past the five, too.
        let other = InputKey::from(MouseButton::Other(7));
        assert_eq!(other.name(), "MouseOther7");
        assert_eq!(InputKey::from_name("mouseother7"), Some(other));
    }

    fn keys(list: &[InputKey]) -> HeldInput {
        HeldInput::keys(list.iter().copied())
    }

    const E: InputKey = InputKey::Key(KeyCode::KeyE);
    const W: InputKey = InputKey::Key(KeyCode::KeyW);
    const S: InputKey = InputKey::Key(KeyCode::KeyS);
    const D: InputKey = InputKey::Key(KeyCode::KeyD);
    const SPACE: InputKey = InputKey::Key(KeyCode::Space);
    const MOUSE: InputKey = InputKey::Mouse(MouseButton::Left);

    #[test]
    fn held_keys_add_their_values() {
        let mut actions = InputActions::default();
        actions.bind_key("Walk", "Move", W, Vec3::NEG_Z);
        actions.bind_key("Walk", "Move", D, Vec3::X);
        actions.bind_key("Walk", "Move", S, Vec3::Z);
        actions.update(&keys(&[W, D]), false);
        assert_eq!(actions.state("Move"), ActionState::default(), "a context that's off does nothing");

        actions.update(&keys(&[]), false);
        actions.add_context("Walk", 0, true);
        assert!(actions.has_context("Walk") && !actions.has_context("Drive"));
        actions.update(&keys(&[W, D]), false);
        let move_ = actions.state("Move");
        assert_eq!(move_.value, Vec3::new(1.0, 0.0, -1.0));
        assert!(move_.down && move_.started && !move_.completed);
        actions.update(&keys(&[W, D]), false);
        assert!(actions.state("Move").down && !actions.state("Move").started, "started only once");

        // W and S cancel out: zero is up.
        actions.update(&keys(&[W, S]), false);
        assert!(!actions.state("Move").down && actions.state("Move").completed);
        actions.update(&keys(&[]), false);
        assert_eq!(actions.state("Move"), ActionState::default());
        assert_eq!(actions.state("Nothing"), ActionState::default());
    }

    #[test]
    fn a_binding_gives_back_its_value() {
        let mut actions = InputActions::default();
        actions.bind_key("Walk", "Move", W, Vec3::NEG_Z);
        actions.bind_key("Walk", "Move", S, Vec3::Z);
        actions.bind_key("Drive", "Move", W, Vec3::X);
        assert_eq!(actions.binding_value("Walk", "Move", W), Some(Vec3::NEG_Z));
        assert_eq!(actions.binding_value("Walk", "Move", S), Some(Vec3::Z));
        assert_eq!(actions.binding_value("Drive", "Move", W), Some(Vec3::X), "each context its own");
        assert_eq!(actions.binding_value("Walk", "Move", D), None, "not bound");
        assert_eq!(actions.binding_value("Walk", "Use", W), None, "not to that action");
        assert_eq!(actions.binding_value("Swim", "Move", W), None, "no such context");
        // Rebinding one key keeping its value: off context, on too.
        actions.unbind_key("Walk", "Move", W);
        actions.bind_key("Walk", "Move", KeyCode::ArrowUp, Vec3::NEG_Z);
        assert_eq!(actions.binding_value("Walk", "Move", W), None);
        assert_eq!(actions.binding_value("Walk", "Move", KeyCode::ArrowUp), Some(Vec3::NEG_Z));
    }

    #[test]
    fn keys_change_and_contexts_turn_off() {
        let mut actions = InputActions::default();
        actions.bind_key("Game", "Use", E, Vec3::X);
        actions.add_context("Game", 0, true);
        assert_eq!(actions.keys_for_action("Use"), [E]);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Use").started);

        // Rebound while held: it goes up, and the new key works.
        assert!(actions.unbind_key("Game", "Use", E));
        assert!(!actions.unbind_key("Game", "Use", E), "already gone");
        actions.bind_key("Game", "Use", MOUSE, Vec3::X);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Use").completed);
        actions.update(&keys(&[MOUSE]), false);
        assert!(actions.state("Use").started);
        assert_eq!(actions.keys_for_action("Use"), [MOUSE]);

        // Bound again, the value changes rather than adding a second binding.
        actions.bind_key("Game", "Use", MOUSE, Vec3::Y * 2.0);
        actions.update(&keys(&[MOUSE]), false);
        assert_eq!(actions.state("Use").value, Vec3::Y * 2.0);

        actions.remove_context("Game");
        actions.update(&keys(&[MOUSE]), false);
        assert!(actions.state("Use").completed && actions.keys_for_action("Use").is_empty());
        actions.update(&keys(&[]), false);
        actions.add_context("Game", 0, true);
        actions.unbind_action("Game", "Use");
        actions.update(&keys(&[MOUSE]), false);
        assert!(!actions.state("Use").down && actions.keys_for_action("Use").is_empty());
    }

    #[test]
    fn a_higher_context_takes_its_keys_from_lower_ones() {
        let mut actions = InputActions::default();
        actions.bind_key("Walk", "Use", E, Vec3::X);
        actions.bind_key("Walk", "Jump", SPACE, Vec3::X);
        actions.bind_key("Menu", "Close", E, Vec3::X);
        actions.add_context("Walk", 0, true);
        actions.add_context("Menu", 1, true);
        actions.update(&keys(&[E, SPACE]), false);
        assert!(actions.state("Close").down && !actions.state("Use").down, "E is the menu's");
        assert!(actions.state("Jump").down, "keys the menu doesn't bind still work");
        assert!(actions.keys_for_action("Use").is_empty());

        // Of equal priority, both get it (once it's pressed again: see below).
        actions.add_context("Menu", 0, true);
        actions.update(&keys(&[]), false);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Close").down && actions.state("Use").down);
    }

    #[test]
    fn a_key_held_as_its_binding_goes_live_waits_to_be_pressed_again() {
        // E uses something, which turns on a vehicle's context where E gets out:
        // the E still held doesn't get out at once.
        let mut actions = InputActions::default();
        actions.bind_key("Walk", "Use", E, Vec3::X);
        actions.add_context("Walk", 0, true);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Use").started);
        actions.bind_key("Vehicle", "Exit", E, Vec3::X);
        actions.add_context("Vehicle", 1, true);
        actions.update(&keys(&[E]), false);
        assert!(!actions.state("Exit").down && actions.state("Use").completed, "E held through: nothing");
        actions.update(&keys(&[E]), false);
        assert!(!actions.state("Exit").down);
        actions.update(&keys(&[]), false);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Exit").started, "pressed again, it counts");

        // The vehicle's context off with E held: E isn't Use again until pressed again.
        actions.remove_context("Vehicle");
        actions.update(&keys(&[E]), false);
        assert!(!actions.state("Use").down && actions.state("Exit").completed);
        actions.update(&keys(&[]), false);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Use").started);

        // A key bound while held, in a context that's on, waits too.
        actions.bind_key("Walk", "Inspect", E, Vec3::X);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Use").down && !actions.state("Inspect").down);

        // Unless the context is turned on keeping held keys.
        actions.bind_key("Menu", "Close", SPACE, Vec3::X);
        actions.update(&keys(&[SPACE]), false);
        actions.add_context("Menu", 2, false);
        actions.update(&keys(&[SPACE]), false);
        assert!(actions.state("Close").started, "held keys count at once");
        // A key pressed only after its binding went live counts at once.
        actions.bind_key("Menu", "Back", W, Vec3::X);
        actions.update(&keys(&[SPACE, W]), false);
        assert!(actions.state("Back").started);
    }

    #[test]
    fn the_mouse_gives_what_it_moved_each_frame() {
        let mut actions = InputActions::default();
        // As a game's Look: turning by 0.01 a pixel, and the mouse's y the other way.
        actions.bind_key("Game", "Look", MouseAxis::XY, Vec3::new(0.01, -0.01, 0.0));
        actions.bind_key("Game", "Turn", MouseAxis::X, Vec3::Z * 2.0);
        actions.bind_key("Game", "Tilt", MouseAxis::Y, Vec3::X);
        actions.add_context("Game", 0, true);
        let moved = |x: f32, y: f32| HeldInput { mouse_moved: Vec2::new(x, y), ..default() };
        actions.update(&moved(10.0, 20.0), false);
        let look = actions.state("Look");
        assert!(look.value.abs_diff_eq(Vec3::new(0.1, -0.2, 0.0), 1e-6), "{}", look.value);
        assert!(look.down && look.started);
        assert_eq!(actions.state("Turn").value, Vec3::Z * 20.0);
        assert_eq!(actions.state("Tilt").value, Vec3::X * 20.0);
        actions.update(&moved(-5.0, 0.0), false);
        assert!(actions.state("Look").down && !actions.state("Look").started);
        assert!(actions.state("Tilt").completed, "still across: up and down is zero");
        actions.update(&moved(0.0, 0.0), false);
        assert!(actions.state("Look").completed, "the mouse still: up");
        assert_eq!(actions.keys_for_action("Look"), [InputKey::MouseAxis(MouseAxis::XY)]);

        // Moving while bound counts at once: it isn't a key held through.
        actions.bind_key("Game", "Aim", MouseAxis::XY, Vec3::ONE);
        actions.update(&moved(1.0, 1.0), false);
        assert!(actions.state("Aim").started);
    }

    #[test]
    fn the_mouse_moves_actions_only_while_it_turns_the_view() {
        use crate::player::MouseCaptured;
        use bevy::input::mouse::MouseMotion;
        let mut app = test_app(60.0);
        app.world_mut().resource_mut::<InputActions>().bind_key("Game", "Look", MouseAxis::XY, Vec3::new(1.0, 1.0, 0.0));
        app.world_mut().resource_mut::<InputActions>().add_context("Game", 0, true);
        let look = |app: &App| app.world().resource::<InputActions>().state("Look").value;
        app.world_mut().send_event(MouseMotion { delta: Vec2::new(30.0, 10.0) });
        app.update();
        assert_eq!(look(&app), Vec3::new(30.0, -10.0, 0.0), "the mouse down is the axis's -y");
        app.update();
        assert_eq!(look(&app), Vec3::ZERO, "moved once");

        // The mouse freed (Esc, a mode with widgets): nothing.
        app.world_mut().resource_mut::<MouseCaptured>().0 = false;
        app.world_mut().send_event(MouseMotion { delta: Vec2::new(30.0, 10.0) });
        app.update();
        assert_eq!(look(&app), Vec3::ZERO, "a free mouse turns nothing");
        set_input_mode(app.world_mut(), InputMode::GameAndWidgets);
        app.update();
        app.world_mut().send_event(MouseMotion { delta: Vec2::new(30.0, 10.0) });
        app.update();
        assert_eq!(look(&app), Vec3::ZERO, "the cursor's for widgets");
        set_input_mode(app.world_mut(), InputMode::Game);
        app.update();
        app.world_mut().send_event(MouseMotion { delta: Vec2::new(30.0, 10.0) });
        app.update();
        assert_eq!(look(&app), Vec3::new(30.0, -10.0, 0.0), "the game's mode takes it back");
    }

    fn project_input() -> ProjectInput {
        use crate::project::{ProjectInputContext, ProjectKeyBinding, PLAIN_PRESS};
        let binding = ProjectKeyBinding::new;
        ProjectInput {
            contexts: vec![
                ProjectInputContext {
                    name: "Walk".into(),
                    bindings: vec![
                        binding("Move", "W", [0.0, 1.0, 0.0]),
                        binding("Move", "s", [0.0, -1.0, 0.0]),
                        binding("Use", "E", PLAIN_PRESS),
                        binding("Look", "MouseXY", [1.0, 1.0, 0.0]),
                        binding("Use", " Elbow ", PLAIN_PRESS),
                        binding(" ", "Space", PLAIN_PRESS),
                        binding("Jump", " ", PLAIN_PRESS),
                    ],
                    ..default()
                },
                ProjectInputContext {
                    name: "Menu".into(),
                    priority: 1,
                    on_at_start: false,
                    bindings: vec![binding("Close", "E", PLAIN_PRESS)],
                },
                ProjectInputContext { name: " ".into(), bindings: vec![binding("Use", "F", PLAIN_PRESS)], ..default() },
            ],
            ..default()
        }
    }

    #[test]
    fn the_projects_contexts_are_made_with_their_keys() {
        let mut actions = InputActions::default();
        let problems = actions.add_project_input(&project_input());
        assert_eq!(
            problems,
            [
                "Walk: Use: no key is called \"Elbow\"",
                "Walk: the key \"Space\" has no action",
                "a mapping context without a name (1 keys) is left out",
            ]
        );
        assert!(actions.has_context("Walk") && !actions.has_context("Menu"), "Menu waits for game code");
        assert_eq!(actions.binding_value("Walk", "Move", S), Some(Vec3::NEG_Y), "names in any case");
        assert_eq!(actions.binding_value("Menu", "Close", E), Some(Vec3::X), "made, off");
        assert_eq!(actions.keys_for_action("Use"), [E]);
        assert!(actions.keys_for_action("Close").is_empty());
        assert!(actions.keys_for_action("Jump").is_empty(), "listed without a key: nothing, and no problem");
        actions.update(&HeldInput { keys: [W, E].into(), mouse_moved: Vec2::new(2.0, 3.0) }, false);
        assert_eq!(actions.state("Move").value, Vec3::Y);
        assert_eq!(actions.state("Look").value, Vec3::new(2.0, 3.0, 0.0));
        assert!(actions.state("Use").started);

        // Game code turns the Menu on with a priority of its own (the file's
        // counts only with On at Start): 1 takes E from Walk's 0.
        actions.add_context("Menu", 1, false);
        actions.update(&keys(&[E]), false);
        assert!(actions.state("Close").down && !actions.state("Use").down);
    }

    #[test]
    fn play_starts_with_the_projects_keys_and_game_code_rebinds_on_top() {
        use crate::project::ProjectSettings;
        let mut app = test_app(60.0);
        app.insert_resource(ProjectSettings { input: project_input(), ..default() });
        app.update();
        assert!(app.world().resource::<InputActions>().has_context("Walk"), "made as play starts");
        key(&mut app, KeyCode::KeyE, ButtonState::Pressed);
        app.update();
        assert!(app.world().resource::<InputActions>().state("Use").started);
        key(&mut app, KeyCode::KeyE, ButtonState::Released);
        app.update();

        // An options menu rebinds Use to F while playing.
        let mut actions = app.world_mut().resource_mut::<InputActions>();
        assert!(actions.unbind_key("Walk", "Use", E));
        actions.bind_key("Walk", "Use", KeyCode::KeyF, Vec3::X);
        assert_eq!(actions.keys_for_action("Use"), [InputKey::Key(KeyCode::KeyF)]);

        // Played again: the project's keys, as they were.
        stop(&mut app);
        assert!(!app.world().resource::<InputActions>().has_context("Walk"), "forgotten");
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert_eq!(app.world().resource::<InputActions>().keys_for_action("Use"), [E]);
    }

    /// The player's keys sit on the game's bindings, made before or after: a
    /// row's keys (by context, action and value) played as the player's, the
    /// game's left as they are, a row with no key reaching nothing, reset back.
    #[test]
    fn the_players_keys_are_played_in_place_of_the_games() {
        const UP: InputKey = InputKey::Key(KeyCode::ArrowUp);
        const Q: InputKey = InputKey::Key(KeyCode::KeyQ);
        let mut actions = InputActions::default();
        actions.bind_key("Walk", "Move", W, Vec3::Y);
        actions.bind_key("Walk", "Move", S, Vec3::NEG_Y);
        actions.bind_key("Walk", "Move", InputKey::Key(KeyCode::ArrowDown), Vec3::NEG_Y);
        actions.add_context("Walk", 0, true);
        let mut player = PlayerKeys::default();
        assert!(player.bind("Walk", "Move", UP, Vec3::Y));
        assert!(player.bind("Walk", "Move", Q, Vec3::new(0.0, -1.0, 0.0004)), "near enough is the same row");
        assert!(!player.bind("", "Move", UP, Vec3::Y) && !player.bind("Walk", "", UP, Vec3::Y));
        assert!(!player.bind("Walk", "Move", UP, Vec3::NAN));
        assert_eq!(player.rows().len(), 2);
        actions.set_player_keys(player.clone());

        assert_eq!(actions.keys_for_action("Move"), [UP, Q], "both of a row's keys played as its one");
        assert_eq!(actions.binding_value("Walk", "Move", UP), Some(Vec3::Y));
        assert_eq!(actions.binding_value("Walk", "Move", W), None, "W replaced");
        actions.update(&keys(&[W]), false);
        assert_eq!(actions.state("Move").value, Vec3::ZERO);
        actions.update(&keys(&[UP]), false);
        assert_eq!(actions.state("Move").value, Vec3::Y);
        actions.update(&keys(&[Q]), false);
        assert_eq!(actions.state("Move").value, Vec3::NEG_Y);

        // BACK chosen as W, FORWARD's own key: the player's wins, W goes back and
        // FORWARD (the game's W) has none left, whichever row comes first.
        let mut back_to_w = PlayerKeys::default();
        back_to_w.bind("Walk", "Move", W, Vec3::NEG_Y);
        actions.set_player_keys(back_to_w);
        assert_eq!(actions.keys_for_action("Move"), [W]);
        assert_eq!(actions.binding_value("Walk", "Move", W), Some(Vec3::NEG_Y));
        actions.update(&keys(&[W]), false);
        assert_eq!(actions.state("Move").value, Vec3::NEG_Y, "W walks back");
        actions.update(&keys(&[]), false);
        actions.set_player_keys(player.clone());

        // Bound by game code after: played as the player's too.
        actions.bind_key("Hands", "Use", E, Vec3::X);
        actions.add_context("Hands", 0, true);
        player.bind("Hands", "Use", SPACE, Vec3::X);
        actions.set_player_keys(player.clone());
        assert_eq!(actions.keys_for_action("Use"), [SPACE]);
        // A row with no key: the action isn't reached through it.
        player.unbind("Walk", "Move", Vec3::Y);
        actions.set_player_keys(player.clone());
        assert_eq!(actions.keys_for_action("Move"), [Q]);
        assert_eq!(player.key("Walk", "Move", Vec3::Y), Some(None));
        // Reset: the game's keys again, which stayed as they were.
        assert!(player.reset("Walk", "Move", Vec3::Y));
        assert!(!player.reset("Walk", "Move", Vec3::Y), "none chosen now");
        actions.set_player_keys(player.clone());
        assert_eq!(actions.keys_for_action("Move"), [W, Q]);
        player.reset_all();
        actions.set_player_keys(player);
        assert_eq!(actions.keys_for_action("Move"), [W, S, InputKey::Key(KeyCode::ArrowDown)]);
        assert_eq!(actions.keys_for_action("Use"), [E]);
        // A row with no binding under it does nothing.
        let mut player = PlayerKeys::default();
        player.bind("Gone", "Nothing", E, Vec3::X);
        actions.set_player_keys(player);
        assert_eq!(actions.keys_for_action("Nothing"), []);
    }

    /// As play starts the keys in the player's settings are played over the
    /// project's.
    #[test]
    fn play_starts_with_the_players_keys_from_their_settings() {
        use crate::{project::ProjectSettings, settings::UserSettings};
        let mut app = test_app(60.0);
        let mut settings = UserSettings::default();
        settings.player_keys_mut().bind("Walk", "Use", InputKey::Key(KeyCode::KeyF), Vec3::X);
        app.insert_resource(settings);
        app.insert_resource(ProjectSettings { input: project_input(), ..default() });
        app.update();
        let actions = app.world().resource::<InputActions>();
        assert_eq!(actions.keys_for_action("Use"), [InputKey::Key(KeyCode::KeyF)], "the player's, over the project's E");
        key(&mut app, KeyCode::KeyF, ButtonState::Pressed);
        app.update();
        assert!(app.world().resource::<InputActions>().state("Use").started);
    }

    fn app_with_use() -> App {
        let mut app = test_app(60.0);
        let mut actions = app.world_mut().resource_mut::<InputActions>();
        actions.bind_key("Game", "Use", KeyCode::KeyE, Vec3::X);
        actions.bind_key("Game", "Fire", MouseButton::Left, Vec3::X);
        actions.add_context("Game", 0, true);
        app
    }

    #[test]
    fn actions_follow_the_keys_and_mouse_while_playing() {
        let mut app = app_with_use();
        key(&mut app, KeyCode::KeyE, ButtonState::Pressed);
        app.update();
        let state = app.world().resource::<InputActions>().state("Use");
        assert!(state.started && state.down && state.value == Vec3::X);
        app.update();
        assert!(!app.world().resource::<InputActions>().state("Use").started);
        key(&mut app, KeyCode::KeyE, ButtonState::Released);
        app.update();
        assert!(app.world().resource::<InputActions>().state("Use").completed);

        app.world_mut().send_event(bevy::input::mouse::MouseButtonInput {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
            window: Entity::PLACEHOLDER,
        });
        app.update();
        assert!(app.world().resource::<InputActions>().state("Fire").started);
    }

    #[test]
    fn the_widgets_mode_lets_go_of_actions_and_stop_forgets_them() {
        let mut app = app_with_use();
        key(&mut app, KeyCode::KeyE, ButtonState::Pressed);
        app.update();
        assert!(app.world().resource::<InputActions>().state("Use").down);
        set_input_mode(app.world_mut(), InputMode::Widgets);
        app.update();
        assert!(app.world().resource::<InputActions>().state("Use").completed, "goes up, as Unreal's flush");
        run(&mut app, 0.1);
        assert!(!app.world().resource::<InputActions>().state("Use").down);

        stop(&mut app);
        let actions = app.world().resource::<InputActions>();
        assert!(!actions.has_context("Game") && actions.keys_for_action("Use").is_empty());
    }
}
