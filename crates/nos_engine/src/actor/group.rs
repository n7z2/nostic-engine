//! What an actor calls, grouped by the system it belongs to (rule 16):
//! `ctx.tags().has(door, "Open")`, `ctx.transform().location()`,
//! `ctx.world().despawn(thing)`. In C++ the same groups are members of
//! `nos::Actor`: `tags.has(door, "Open")`.
//!
//! A group is a short-lived view of the [`ActorContext`]; each call uses it up,
//! so write `ctx.tags()` again for the next one. Guide:
//! `docs/manual/ActorContext.md`.

use std::sync::Arc;

use bevy::{
    ecs::{component::Mutable, entity_disabling::Disabled},
    prelude::*,
};

use super::{Actor, ActorContext, ActorRegistry, AttachRules, Hit, SpawnedInPlay};
use crate::{
    anim::states,
    character::{Character, CharacterMotion, Pawn},
    level::{clean_tag, components::component_entities, spawn_object, LevelObject, LevelObjectData, ListOrder, ObjectComponent, Tags},
    material::MaterialQuality,
    input_actions::{ActionState, InputActions, InputKey, PlayerKeys},
    player::{InputMode, PlayerController, PlayerInput, VIEW_PITCH_LIMIT},
    render::{
        draw_mode::{DrawMode, ShowFlag, ShowFlags},
        picture::{self, EffectQuality, PictureSetting},
        screen_effect,
    },
    nav::{self, MoveResult, MoveStatus},
    settings::{self, UserSettings, WindowMode},
    sound::{self, SoundPlace, SoundSource, Voice},
    widget::{
        self, element::{self, Listen}, model::{self, ModelView}, Align, Anchor, Change, CheckFunction, ClickFunction, CommitFunction, Ease,
        TextFunction, ValueFunction, WidgetType,
    },
    world_rules::{clamp_time_scale, WorldRules},
};

macro_rules! groups {
    ($($(#[$doc:meta])* $method:ident -> $name:ident;)*) => {$(
        $(#[$doc])*
        pub struct $name<'a, 'w> {
            pub(crate) ctx: &'a mut ActorContext<'w>,
        }

        impl<'w> ActorContext<'w> {
            $(#[$doc])*
            pub fn $method(&mut self) -> $name<'_, 'w> {
                $name { ctx: self }
            }
        }
    )*};
}

groups! {
    /// Keys, input actions and mapping contexts, like Unreal's `APlayerController`
    /// input functions and Enhanced Input.
    input -> InputGroup;
    /// Events to other actors, their `on_event`.
    events -> EventsGroup;
    /// Playing sounds, like Unreal's `UGameplayStatics` sound functions and `UAudioComponent`.
    sound -> SoundGroup;
    /// Widgets made from code over the player's view, on panels in the level
    /// and over placed cameras' pictures, like Unreal's `CreateWidget`, widget
    /// components and building UMG widgets in C++.
    widgets -> WidgetsGroup;
    /// Where this and other objects are, how big, and what they're attached to,
    /// like Unreal's `AActor` transform functions.
    transform -> TransformGroup;
    /// The game's data assets: files of `assets/` that only hold values, each of a
    /// kind the game declares ([`GameData`](super::GameData)), like Unreal's
    /// `UDataAsset` and `UAssetManager`.
    data -> DataGroup;
    /// The game's data tables: files of `assets/` of named rows, each of a kind of
    /// data the game declares, like Unreal's `UDataTable`.
    tables -> TablesGroup;
    /// The game's curves: files of `assets/` of keys drawn by hand, read at any time
    /// along them, like Unreal's `UCurveFloat`, `UCurveLinearColor` and `UCurveVector`.
    curves -> CurvesGroup;
    /// The level as a whole: time, finding, adding and removing objects, like
    /// Unreal's `UWorld` and `UGameplayStatics`.
    world -> WorldGroup;
    /// The tags set in an object's Details, like Unreal's `AActor::Tags`.
    tags -> TagsGroup;
    /// The components (Rust structs) on any object, like Unreal's `FindComponentByClass`,
    /// and an object's own components (Properties > Components), like `GetComponents`.
    components -> ComponentsGroup;
    /// Collision and what's in a space, like Unreal's `UWorld` overlap queries.
    physics -> PhysicsGroup;
    /// The player's view and the arm it's on, like Unreal's
    /// `APlayerCameraManager` and a character's `USpringArmComponent`.
    camera -> CameraGroup;
    /// Lights: a spot light added to an object, and any light's settings, like
    /// Unreal's `USpotLightComponent` and `ULightComponent` setters.
    light -> LightGroup;
    /// The sky's time of day, its sun's shadows and the wind, like Unreal's
    /// directional light turned from code with the sky following it, and its Wind
    /// Directional Source.
    sky -> SkyGroup;
    /// How the picture is drawn, and screen effects over a camera's picture,
    /// like Unreal's view modes, show flags and post-process materials.
    screen -> ScreenGroup;
    /// Messages in the log with the actor's name, like Unreal's `UE_LOG`.
    log -> LogGroup;
    /// Console commands of this actor's, and commands run as if typed, like
    /// Unreal's `IConsoleManager::RegisterConsoleCommand` and
    /// `APlayerController::ConsoleCommand`.
    console -> ConsoleGroup;
    /// What a pawn is told to do this frame and where it looks, like Unreal's
    /// `APawn` movement input and control rotation.
    motion -> MotionGroup;
    /// Sending a character to a place or an object, like Unreal's
    /// `AAIController` moves, and ways across the level's navigation mesh, like
    /// Unreal's `UNavigationSystemV1`.
    nav -> NavGroup;
    /// How a character moves, like Unreal's `UCharacterMovementComponent`.
    movement -> MovementGroup;
    /// What a pawn can see from its eyes, like Unreal's `AController::LineOfSightTo`.
    sight -> SightGroup;
    /// Noises made with a place and a loudness, and the objects that hear them,
    /// like Unreal's `AActor::MakeNoise` and a `UPawnSensingComponent`'s hearing.
    hearing -> HearingGroup;
    /// What this actor's object sees and hears and has been told of (Properties >
    /// Perception), like Unreal's `UAIPerceptionComponent`.
    perception -> PerceptionGroup;
    /// Whether objects were drawn lately and cast shadows, like Unreal's
    /// `AActor::WasRecentlyRendered` and `UPrimitiveComponent::SetCastShadow`.
    rendering -> RenderingGroup;
    /// This actor's functions called later, once or again and again, like
    /// Unreal's `FTimerManager` (`GetWorldTimerManager()`).
    timers -> TimersGroup;
    /// This actor's routines: steps run one after another with waits between
    /// them, like Unreal's latent actions (`Delay`) and Unity's coroutines.
    routines -> RoutinesGroup;
    /// The player's settings, kept per player: the screen's, the sound volumes
    /// and the game's own values, like Unreal's `UGameUserSettings`
    /// (`GEngine->GetGameUserSettings()`) and a game's config properties on it.
    settings -> SettingsGroup;
    /// The game's own flags and counts by name, kept across levels until play
    /// stops, like variables of Unreal's `UGameInstance` (Gameplay Tags for flags).
    game -> GameGroup;
    /// The game's flags and counts saved in slots of the player's save folder
    /// and read back, like Unreal's `UGameplayStatics::SaveGameToSlot` with a
    /// `USaveGame`.
    saves -> SavesGroup;
    /// A model's animation states and the values that choose between them, like
    /// Unreal's `UAnimInstance` on a `USkeletalMeshComponent` (an Animation
    /// Blueprint's state machine and variables).
    animation -> AnimationGroup;
    /// Sequences (cutscenes) played, paused, skipped and jumped, like Unreal's
    /// `ULevelSequencePlayer`.
    sequences -> SequencesGroup;
    /// Text files of the game's `assets/` read whole, and its files found by name,
    /// like Unreal's `FFileHelper::LoadFileToString` and
    /// `IFileManager::FindFilesRecursive`.
    files -> FilesGroup;
    /// Particle systems played at a place or on an object, and particles started and
    /// stopped, like Unreal's `UNiagaraFunctionLibrary::SpawnSystemAtLocation` and
    /// `UNiagaraComponent::Activate` / `Deactivate`.
    particles -> ParticlesGroup;
}

impl InputGroup<'_, '_> {
    /// True every frame while the key is held. False for every key while the
    /// player types in a text box (its keys are the box's, as Slate takes the
    /// keys of a focused text box) and in [`InputMode::Widgets`]. Unreal:
    /// `APlayerController::IsInputKeyDown`.
    pub fn is_down(self, key: KeyCode) -> bool {
        self.game_reads_keys() && self.ctx.ecs.resource::<ButtonInput<KeyCode>>().pressed(key)
    }

    /// True only in the frame the key went down; never while the player types
    /// in a text box or in [`InputMode::Widgets`]. Unreal:
    /// `APlayerController::WasInputKeyJustPressed`.
    pub fn just_pressed(self, key: KeyCode) -> bool {
        self.game_reads_keys() && self.ctx.ecs.resource::<ButtonInput<KeyCode>>().just_pressed(key)
    }

    fn game_reads_keys(&self) -> bool {
        crate::input_actions::game_reads_keys(self.ctx.ecs)
    }

    /// Who gets the player's mouse and keys: [`InputMode::Game`] (the mouse is
    /// captured for the game, as play starts), [`InputMode::GameAndWidgets`] (the mouse works
    /// widgets, the keys are the game's) or [`InputMode::Widgets`] (the mouse
    /// works widgets, the game reads no keys), for a menu. The mouse is freed or
    /// taken from the next frame; keys held now count as up until pressed again
    /// ([`InputGroup::release_held_keys`]). Back to `Game` when play stops.
    /// Unreal: `APlayerController::SetInputMode` (`FInputModeGameOnly`,
    /// `FInputModeGameAndUI`, `FInputModeUIOnly`).
    pub fn set_mode(self, mode: InputMode) {
        crate::player::set_input_mode(self.ctx.ecs, mode);
    }

    /// Unreal has no getter (it's kept by the game viewport client).
    pub fn mode(self) -> InputMode {
        self.ctx.ecs.get_resource::<PlayerInput>().map(|i| i.mode).unwrap_or_default()
    }

    /// Whether the mouse cursor shows while the mouse is free in
    /// `GameAndWidgets` or `Widgets` (off as play starts: the mouse works
    /// widgets unseen). Unreal: `APlayerController::bShowMouseCursor`
    /// (`SetShowMouseCursor`).
    pub fn set_mouse_cursor_visible(self, visible: bool) {
        self.ctx.ecs.get_resource_or_init::<PlayerInput>().show_mouse_cursor = visible;
    }

    /// Unreal: `APlayerController::ShouldShowMouseCursor`.
    pub fn is_mouse_cursor_visible(self) -> bool {
        self.ctx.ecs.get_resource::<PlayerInput>().is_some_and(|i| i.show_mouse_cursor)
    }

    /// Every key and mouse button held now counts as up until the player lets
    /// go of it and presses it again, so nothing goes on being held into what
    /// comes next. Done by itself when the mode changes and when typing in a
    /// text box ends. Unreal: `APlayerController::FlushPressedKeys`.
    pub fn release_held_keys(self) {
        crate::player::release_held_keys(self.ctx.ecs);
    }

    /// Takes the mouse for the game (hidden, kept in the window, its movement
    /// the game's [mouse axes](crate::input_actions::MouseAxis)) or frees it
    /// (the cursor shows, the axes are still, the keys stay the game's), at once.
    /// Only in [`InputMode::Game`], where it's taken as play starts: the other
    /// modes always have it free, and asking does nothing there. The engine
    /// frees and takes it for no key: a game binds its own (Esc and a click, say).
    /// Unreal: `FViewport::CaptureMouse` (the game viewport client's mouse capture).
    pub fn set_mouse_captured(self, captured: bool) {
        crate::player::set_mouse_captured(self.ctx.ecs, captured);
    }

    /// Whether the mouse is the game's now: taken, in [`InputMode::Game`].
    /// Unreal: `FViewport::HasMouseCapture`.
    pub fn is_mouse_captured(self) -> bool {
        crate::player::is_mouse_captured(self.ctx.ecs)
    }

    /// The keys and mouse buttons that went down this frame, keys first, to see
    /// which one the player pressed (to rebind an action to it, or for "press
    /// any key"). Unlike [`just_pressed`](Self::just_pressed) and the actions,
    /// it works in [`InputMode::Widgets`] too: what a menu reads while the game
    /// reads no keys. None while a text box has the keys, nor one let go of by
    /// [`release_held_keys`](Self::release_held_keys) and still held. Unreal: a
    /// focused widget's `NativeOnKeyDown` (`UInputKeySelector`), or
    /// `UInputComponent::BindKey(EKeys::AnyKey, ...)` with the key it gives.
    pub fn keys_just_pressed(self) -> Vec<InputKey> {
        let world = &*self.ctx.ecs;
        if crate::widget::input::typing(world) || crate::game_window::is_input_away(world) {
            return Vec::new();
        }
        let mut keys: Vec<InputKey> = Vec::new();
        if let Some(input) = world.get_resource::<ButtonInput<KeyCode>>() {
            let mut pressed: Vec<KeyCode> = input.get_just_pressed().copied().collect();
            pressed.sort();
            keys.extend(pressed.into_iter().map(InputKey::Key));
        }
        if let Some(input) = world.get_resource::<ButtonInput<MouseButton>>() {
            // Left, right, middle, back, forward, then the others.
            let order = |b: &MouseButton| match b {
                MouseButton::Left => 0,
                MouseButton::Right => 1,
                MouseButton::Middle => 2,
                MouseButton::Back => 3,
                MouseButton::Forward => 4,
                MouseButton::Other(n) => 5 + u32::from(*n),
            };
            let mut pressed: Vec<MouseButton> = input.get_just_pressed().copied().collect();
            pressed.sort_by_key(order);
            keys.extend(pressed.into_iter().map(InputKey::Mouse));
        }
        keys
    }

    fn actions(&mut self) -> Mut<'_, InputActions> {
        self.ctx.ecs.get_resource_or_init::<InputActions>()
    }

    /// Binds `key` (a [`KeyCode`] or [`MouseButton`]) to `action` in the mapping
    /// context `context` (made if it isn't there yet): while it's held, the
    /// action's value gets `value` added (`Vec3::X` for a plain button; `-Z`,
    /// `X`... for the keys of a direction). Bound again, the value changes. Works
    /// while playing: rebinding is [`unbind_key`](Self::unbind_key) then this.
    /// These are the game's own keys; the keys a player chooses, kept for them,
    /// sit on top ([`bind_player_key`](Self::bind_player_key)).
    /// Unreal: `UInputMappingContext::MapKey`, with Negate / Swizzle / Scalar
    /// modifiers for `value`.
    pub fn bind_key(mut self, context: &str, action: &str, key: impl Into<InputKey>, value: Vec3) {
        self.actions().bind_key(context, action, key, value);
    }

    /// Takes `key` off `action` in `context`; false if it wasn't bound there.
    /// Unreal: `UInputMappingContext::UnmapKey`.
    pub fn unbind_key(mut self, context: &str, action: &str, key: impl Into<InputKey>) -> bool {
        self.actions().unbind_key(context, action, key)
    }

    /// What `key` gives `action` in `context` while held: the `value` it was
    /// bound with ([`bind_key`](Self::bind_key)), `None` if it isn't bound
    /// there. As played: a key the player chose gives its row's value, a key of
    /// the game's they replaced gives none. To rebind one key of an action whose
    /// keys give different values (the four of "Move"): find it by its value,
    /// then `unbind_key` it and `bind_key` the new one with the same value (or,
    /// for the player, `bind_player_key` with it). Unreal: the modifiers of a
    /// key's `FEnhancedActionKeyMapping` (`UInputMappingContext::GetMappings`).
    pub fn binding_value(mut self, context: &str, action: &str, key: impl Into<InputKey>) -> Option<Vec3> {
        self.actions().binding_value(context, action, key)
    }

    /// The player's keys changed, in their settings (kept once saved) and in
    /// what's played, at once.
    fn change_player_keys<R>(&mut self, change: impl FnOnce(&mut PlayerKeys) -> R) -> R {
        let world = &mut *self.ctx.ecs;
        let mut keys = world.get_resource::<InputActions>().map(|a| a.player_keys().clone()).unwrap_or_default();
        let result = change(&mut keys);
        if let Some(mut settings) = world.get_resource_mut::<crate::settings::UserSettings>() {
            *settings.player_keys_mut() = keys.clone();
        }
        world.get_resource_or_init::<InputActions>().set_player_keys(keys);
        result
    }

    /// The player's own key for a row of the game's: in `context`, the keys
    /// bound to `action` that give `value` (`Vec3::X` for a plain button, one
    /// direction of a "Move") are played as `key` instead, from now on and in
    /// every run once the player's settings are saved (`settings.save`). It sits
    /// on top of the game's bindings, whenever they're made (the project file's
    /// as play starts, game code's in `on_begin`), which stay as they are. False
    /// (nothing changed) for an empty context or action. Unreal:
    /// `UEnhancedInputUserSettings::MapPlayerKey`, then `SaveSettings`.
    pub fn bind_player_key(mut self, context: &str, action: &str, key: impl Into<InputKey>, value: Vec3) -> bool {
        let key = key.into();
        self.change_player_keys(|keys| keys.bind(context, action, key, value))
    }

    /// The player takes the row's key off: the keys bound to `action` in
    /// `context` that give `value` are played as none, until bound or reset
    /// again. False for an empty context or action. Unreal:
    /// `UEnhancedInputUserSettings::UnMapPlayerKey`.
    pub fn unbind_player_key(mut self, context: &str, action: &str, value: Vec3) -> bool {
        self.change_player_keys(|keys| keys.unbind(context, action, value))
    }

    /// The row back to the game's own keys; false if the player had chosen
    /// none for it. Unreal: `UEnhancedInputUserSettings::ResetAllPlayerKeysInRow`.
    pub fn reset_player_key(mut self, context: &str, action: &str, value: Vec3) -> bool {
        self.change_player_keys(|keys| keys.reset(context, action, value))
    }

    /// Every row back to the game's own keys. Unreal:
    /// `UEnhancedInputUserSettings::ResetKeyProfileToDefault`.
    pub fn reset_player_keys(mut self) {
        self.change_player_keys(PlayerKeys::reset_all);
    }

    /// Takes every key off `action` in `context`. Unreal:
    /// `UInputMappingContext::UnmapAllKeysFromAction`.
    pub fn unbind_action(mut self, context: &str, action: &str) {
        self.actions().unbind_action(context, action);
    }

    /// Turns the mapping context on, with a priority: a key bound in it is only
    /// its own and that of others of the same priority, not of lower ones (a
    /// menu's context over the game's). Already on, the priority changes. With
    /// `ignore_held_keys` (`true` is Unreal's default), a key held now does
    /// nothing in it until it's let go of and pressed again, so the Tab that
    /// opened a menu doesn't also close it. Unreal:
    /// `UEnhancedInputLocalPlayerSubsystem::AddMappingContext` with
    /// `FModifyContextOptions::bIgnoreAllPressedKeysUntilRelease`.
    pub fn add_context(mut self, context: &str, priority: i32, ignore_held_keys: bool) {
        self.actions().add_context(context, priority, ignore_held_keys);
    }

    /// Turns the mapping context off; its bindings stay for when it's on again.
    /// A held key it took from a lower context counts there once it's pressed
    /// again. Unreal: `UEnhancedInputLocalPlayerSubsystem::RemoveMappingContext`.
    pub fn remove_context(mut self, context: &str) {
        self.actions().remove_context(context);
    }

    /// Unreal: `UEnhancedInputLocalPlayerSubsystem::HasMappingContext`.
    pub fn has_context(mut self, context: &str) -> bool {
        self.actions().has_context(context)
    }

    /// The action this frame, when the game reads keys ([`is_down`](Self::is_down));
    /// `completed` comes through always. While the game is paused, nothing, but
    /// for a class that ticks then ([`Actor::TICKS_WHEN_PAUSED`](super::Actor::TICKS_WHEN_PAUSED)).
    fn action(mut self, action: &str) -> ActionState {
        let reads = self.game_reads_keys();
        let me = self.ctx.entity;
        // While the game is paused, only a class that ticks then reads them.
        let state = if self.ctx.get::<super::TicksWhenPaused>(me).is_some() {
            self.actions().state_when_paused(action)
        } else {
            self.actions().state(action)
        };
        if reads { state } else { ActionState { completed: state.completed, ..default() } }
    }

    /// The values of the action's held keys added up, zero if none is held.
    /// Unreal: `UEnhancedPlayerInput::GetActionValue` (`FInputActionValue`).
    pub fn action_value(self, action: &str) -> Vec3 {
        self.action(action).value
    }

    /// True every frame while a key of the action is held (its value isn't
    /// zero). False in [`InputMode::Widgets`] and while a text box has the keys,
    /// as [`is_down`](Self::is_down). Unreal: `ETriggerEvent::Triggered`.
    pub fn is_action_down(self, action: &str) -> bool {
        self.action(action).down
    }

    /// True only in the frame the action went down. Unreal: `ETriggerEvent::Started`.
    pub fn action_started(self, action: &str) -> bool {
        self.action(action).started
    }

    /// True only in the frame the action went up: its keys let go of, taken
    /// away, or the keys flushed by a mode change. Unreal: `ETriggerEvent::Completed`.
    pub fn action_completed(self, action: &str) -> bool {
        self.action(action).completed
    }

    /// The keys bound to the action in the contexts that are on (and not taken
    /// by one of higher priority), highest priority first, to show the player
    /// which key does it (`InputKey::name`). Unreal:
    /// `UEnhancedInputLocalPlayerSubsystem::QueryKeysMappedToAction`.
    pub fn keys_for_action(mut self, action: &str) -> Vec<InputKey> {
        self.actions().keys_for_action(action)
    }
}

impl EventsGroup<'_, '_> {
    /// Calls `on_event` of another actor next frame, with this actor as `from`.
    /// Unreal has no one function for it (custom events, interfaces).
    pub fn send(self, to: Entity, name: &str) {
        self.ctx.send(to, name);
    }

    /// The names of the events `object` answers: those its class says it does
    /// ([`Actor::answers`](super::Actor::answers)), then the engine's own it answers
    /// for what it is (`turn_on`, `turn_off`, `toggle` on a light; `play`, `stop` on
    /// a sound; `show`, `hide` on any object of the level). None if it's gone. What
    /// Properties offers for an [`EventCall`](super::EventCall). Unreal: a class's
    /// functions (`UClass::FindFunctionByName`); Godot: `Object.get_method_list`.
    pub fn answered_by(self, object: Entity) -> Vec<String> {
        super::answered_by(self.ctx.ecs, object).into_iter().map(|event| event.name).collect()
    }
}

impl SoundGroup<'_, '_> {
    /// Plays a sound once at this actor, following it. `sound` is a file in
    /// `assets/` or a folder to pick from; best a field of the class, so it's
    /// chosen in the editor. Nothing if it's empty. Gives the voice, for
    /// [`SoundGroup::fade_out`]. Unreal: `UGameplayStatics::SpawnSoundAttached`.
    pub fn play(self, sound: &str) -> Option<Entity> {
        let me = self.ctx.entity;
        self.play_with(SoundSource::once(sound), SoundPlace::On(me))
    }

    /// Plays a sound with your own settings, anywhere. Nothing if it's empty,
    /// or [`SoundPlace::On`] an object that's gone (or removed until Stop).
    /// Unreal: `UGameplayStatics::SpawnSoundAtLocation` with its volume and attenuation.
    pub fn play_with(self, sound: SoundSource, place: SoundPlace) -> Option<Entity> {
        self.play_from(sound, place, 0.0)
    }

    /// Plays a sound with your own settings as [`SoundGroup::play_with`], from
    /// `seconds` into its file (past its end none of it is heard, unless it
    /// loops: then from as far round). Unreal: `UAudioComponent::Play(StartTime)`,
    /// `FadeIn`'s start time.
    pub fn play_from(self, sound: SoundSource, place: SoundPlace, seconds: f32) -> Option<Entity> {
        if let SoundPlace::On(object) = place {
            let there = self.ctx.ecs.get_entity(object).is_ok_and(|e| !e.contains::<Disabled>());
            if !there {
                return None;
            }
        }
        let seconds = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
        let voice = sound::play_from(self.ctx.ecs, sound, place, seconds)?;
        self.ctx.ecs.entity_mut(voice).insert(crate::level::opening::MadeBy(self.ctx.entity));
        Some(voice)
    }

    /// Starts a sound placed in the level: `ctx.world().find("Rain")`. Unreal:
    /// `UAudioComponent::Play`.
    pub fn start(self, object: Entity) {
        sound::start_source(self.ctx.ecs, object);
    }

    /// Fades out a voice, or everything that comes from an object, over
    /// `seconds`. Unreal: `UAudioComponent::FadeOut`.
    pub fn fade_out(self, what: Entity, seconds: f32) {
        if let Some(mut voice) = self.ctx.get_mut::<Voice>(what) {
            voice.stop(seconds);
        } else {
            sound::stop_source(self.ctx.ecs, what, Some(seconds));
        }
    }

    /// Brings a voice's volume, or that of everything playing from an object, to
    /// `volume` (0 or more, times the sound's own) over `seconds`, from where it
    /// is; at once for 0. At 0 it's silent but plays on, heard again from where it
    /// has got to: layers of one piece started together stay in step, the one
    /// wanted brought up and the others down. What an object plays after this
    /// starts at its own volume. Unreal: `UAudioComponent::AdjustVolume`.
    pub fn set_volume(self, what: Entity, volume: f32, seconds: f32) {
        for voice in sound::voices_of(self.ctx.ecs, what) {
            if let Some(mut voice) = self.ctx.get_mut::<Voice>(voice) {
                voice.set_volume(volume, seconds);
            }
        }
    }

    /// Whether a voice still plays (also while it fades in or out, or waits for
    /// its file or its next repeat), or anything does from an object. False once
    /// it has ended, faded out or play stopped. Unreal: `UAudioComponent::IsPlaying`.
    pub fn is_playing(self, what: Entity) -> bool {
        !sound::voices_of(self.ctx.ecs, what).is_empty()
    }

    /// Where a voice is in its file, in seconds (round its loop as it's heard):
    /// of an object, one of its voices not fading out. 0 if none plays. Unreal: the
    /// playback time `UAudioComponent::OnAudioPlaybackPercent` tells.
    pub fn time(self, what: Entity) -> f32 {
        let voices = sound::voices_of(self.ctx.ecs, what);
        let voice = |e: &Entity| self.ctx.ecs.get::<Voice>(*e);
        let playing = voices.iter().filter_map(voice).find(|v| !v.is_stopping());
        playing.or_else(|| voices.iter().find_map(voice)).map_or(0.0, Voice::time)
    }

    /// Brings the sound group `group` (by its name in Project Settings > Sound;
    /// empty: the Default Group) to `volume`, 0 to 1, over `seconds`, from where
    /// it is; at once for 0. On top of the group's own volume and Tools > Sound
    /// Volumes, until play stops: a players' options menu's slider, the music
    /// faded out for a cutscene. Unreal: `UGameplayStatics::SetSoundMixClassOverride`.
    pub fn set_group_volume(self, group: &str, volume: f32, seconds: f32) {
        let name = self.group_name(group);
        if let Some(mut mix) = self.ctx.ecs.get_resource_mut::<sound::SoundGroupLevels>() {
            mix.set_from_code(&name, volume, seconds);
        }
    }

    /// The volume game code gave the sound group `group`, where it has got to; 1
    /// if none. Ducking by other groups isn't in it.
    pub fn group_volume(self, group: &str) -> f32 {
        let name = self.group_name(group);
        self.ctx.ecs.get_resource::<sound::SoundGroupLevels>().map_or(1.0, |mix| mix.from_code(&name))
    }

    /// The group a sound naming `group` plays in.
    fn group_name(&self, group: &str) -> String {
        self.ctx.sound_group_name(group)
    }
}

impl ActorContext<'_> {
    /// The group a sound naming `group` plays in: `group`, or the project's
    /// Default Group for an empty one.
    fn sound_group_name(&self, group: &str) -> String {
        match self.ecs.get_resource::<crate::project::ProjectSettings>() {
            Some(project) => project.sound.group_name(group).to_owned(),
            None => group.trim().to_owned(),
        }
    }
}

impl WidgetsGroup<'_, '_> {
    /// A new, empty root over the player's view, filling it, in front of those
    /// with a lower `z_order`; its handle, to [`WidgetsGroup::add`] elements to.
    /// It shows as soon as there's a player view and goes when play stops, with
    /// [`WidgetsGroup::remove`], or when another level opens unless this object is
    /// kept across levels ([`WorldGroup::keep_across_levels`]). Unreal: `CreateWidget`
    /// + `UUserWidget::AddToViewport(ZOrder)`.
    pub fn create_on_screen(self, z_order: i32) -> Entity {
        let root = element::create_on_screen(self.ctx.ecs, z_order);
        self.ctx.ecs.entity_mut(root).insert(crate::level::opening::MadeBy(self.ctx.entity));
        root
    }

    /// A new, empty root on a Panel placed in the level (`panel`, its object),
    /// filling its picture; its handle, to [`WidgetsGroup::add`] elements to.
    /// Sizes and positions in it are the panel's own pixels (its Sharpness
    /// lines high), not a 480-line picture's. Drawn as soon as the panel is;
    /// it goes with the panel, with
    /// [`WidgetsGroup::remove`] or when play stops. None if `panel` isn't a
    /// Panel. Its buttons are pressed with [`WidgetsGroup::aim_pointer`] and
    /// [`WidgetsGroup::press_pointer`]. Unreal: `UWidgetComponent::SetWidget`
    /// on a widget component in World space (sizes in its draw size).
    pub fn create_on_panel(self, panel: Entity) -> Option<Entity> {
        element::create_on_panel(self.ctx.ecs, panel)
    }

    /// A new, empty root over the picture of a Security Camera placed in the
    /// level (`camera`, its object), so it shows on every TV tuned to it; its
    /// handle. Sizes in design pixels of a 480-line picture, like the screen's.
    /// It goes with the camera, with [`WidgetsGroup::remove`] or when play stops.
    /// None if `camera` isn't a placed camera. Unreal has no one function: a
    /// widget drawn into a scene capture's render target (`FWidgetRenderer`).
    pub fn create_on_camera(self, camera: Entity) -> Option<Entity> {
        element::create_on_camera(self.ctx.ecs, camera)
    }

    /// Points the pointer for panels in the level along the line from `start`
    /// to `end` (what the player looks at: from `ctx.camera().view_point()`),
    /// for this frame: call it every frame it should stay. Gives the Panel it's
    /// on, the first one on the line; something solid in front hides a panel
    /// (the wall it hangs on doesn't), leaving out this actor and those in
    /// `ignore`. While it's on a panel its controls light up under it, and
    /// [`WidgetsGroup::press_pointer`] presses them. There is one such pointer;
    /// while it's on a panel the mouse doesn't work widgets. Unreal:
    /// `UWidgetInteractionComponent`'s trace (`InteractionDistance`,
    /// `GetHoveredWidgetComponent`).
    pub fn aim_pointer(self, start: Vec3, end: Vec3, ignore: &[Entity]) -> Option<Entity> {
        let mut left_out = ignore.to_vec();
        left_out.push(self.ctx.entity);
        widget::world::aim_pointer(self.ctx.ecs, start, end, &left_out)
    }

    /// The panel pointer's button goes down, like the mouse's left button, on
    /// what it's aimed at, from the next frame: the game decides which key does
    /// it. Unreal: `UWidgetInteractionComponent::PressPointerKey(EKeys::LeftMouseButton)`.
    pub fn press_pointer(self) {
        widget::world::press_pointer(self.ctx.ecs);
    }

    /// The panel pointer's button comes up: a button it went down on and is
    /// still on is clicked, and its `on_clicked` function called. Unreal:
    /// `UWidgetInteractionComponent::ReleasePointerKey`.
    pub fn release_pointer(self) {
        widget::world::release_pointer(self.ctx.ecs);
    }

    /// A new element of type `kind` in `parent` (a root or another element),
    /// after those already there; its handle. `name` is for
    /// [`WidgetsGroup::find`] and the log. None if `parent` isn't an element or
    /// can't hold others (text). Unreal: `UWidgetTree::ConstructWidget` +
    /// `UPanelWidget::AddChild`.
    pub fn add(self, parent: Entity, kind: WidgetType, name: &str) -> Option<Entity> {
        element::add(self.ctx.ecs, parent, kind, name)
    }

    /// Takes an element away with everything in it; a root leaves the screen.
    /// Nothing if it's gone. Unreal: `UWidget::RemoveFromParent`.
    pub fn remove(self, element: Entity) {
        element::remove(self.ctx.ecs, element);
    }

    /// The first element called `name`: `under` itself or one in it, parents
    /// before their children. Unreal: `UUserWidget::GetWidgetFromName`.
    pub fn find(self, under: Entity, name: &str) -> Option<Entity> {
        element::find(self.ctx.ecs, under, name)
    }

    /// What a text element says. Unreal: `UTextBlock::SetText`.
    pub fn set_text(self, element: Entity, text: &str) {
        element::set_text(self.ctx.ecs, element, text);
    }

    /// Shows or hides an element and what's in it; hidden, it keeps its room.
    /// Unreal: `UWidget::SetVisibility` (`Visible` / `Hidden`).
    pub fn set_visible(self, element: Entity, visible: bool) {
        element::set_visible(self.ctx.ecs, element, visible);
    }

    /// A text's colour, an image's tint, a box's background, a bar's fill, a
    /// button's colour, what's behind a model. Unreal: `SetColorAndOpacity`, `SetBrushColor`,
    /// `SetFillColorAndOpacity`, `SetBackgroundColor`.
    pub fn set_colour(self, element: Entity, colour: Color) {
        element::set_colour(self.ctx.ecs, element, colour);
    }

    /// An image's picture, a file in `assets/`: an image, or a widget material
    /// (`.material.ron` of the kind Widget) drawn from its blocks; "" for a plain
    /// block of its colour. Unreal: `UImage::SetBrushFromTexture`,
    /// `SetBrushFromMaterial`.
    pub fn set_image(self, element: Entity, image: &str) {
        element::set_image(self.ctx.ecs, element, image);
    }

    /// How full a progress bar is, 0 to 1. Unreal: `UProgressBar::SetPercent`.
    pub fn set_progress(self, element: Entity, value: f32) {
        element::set_progress(self.ctx.ecs, element, value);
    }

    /// In a canvas: the point it's placed from, and its own matching point goes
    /// there (`Anchor::Centre` centres it). Unreal: `UCanvasPanelSlot::SetAnchors`
    /// with `SetAlignment` at the same point.
    pub fn set_anchor(self, element: Entity, anchor: Anchor) {
        element::set_layout(self.ctx.ecs, element, "set_anchor", |l| l.anchor = anchor);
    }

    /// In a canvas: moved from its anchor, in design pixels (of a 480-line
    /// picture; on a panel, its own pixels), `x` to the right and `y` down. Unreal: `UCanvasPanelSlot::SetPosition`.
    pub fn set_position(self, element: Entity, x: f32, y: f32) {
        element::set_layout(self.ctx.ecs, element, "set_position", |l| l.offset = [x, y]);
    }

    /// Its size in design pixels; 0 (or less) for as big as what it holds, each
    /// way. Unreal: `UCanvasPanelSlot::SetSize` / `SetAutoSize`.
    pub fn set_size(self, element: Entity, width: f32, height: f32) {
        element::set_layout(self.ctx.ecs, element, "set_size", |l| {
            (l.width, l.height) = (element::length(width), element::length(height));
        });
    }

    /// Where it sits in a row, column, overlay, grid cell, box or button, across
    /// and down; `Align::Fill` takes all the room (along a row or column, shared
    /// with others that fill). Unreal: a slot's `SetHorizontalAlignment` /
    /// `SetVerticalAlignment`, and `SetSize(Fill)` in a box.
    pub fn set_alignment(self, element: Entity, across: Align, down: Align) {
        element::set_layout(self.ctx.ecs, element, "set_alignment", |l| (l.align_h, l.align_v) = (across, down));
    }

    /// Room inside its edges, around what it holds, in design pixels. Unreal:
    /// `UBorder::SetPadding`.
    pub fn set_padding(self, element: Entity, left: f32, top: f32, right: f32, bottom: f32) {
        element::set_layout(self.ctx.ecs, element, "set_padding", |l| l.padding = [left, top, right, bottom]);
    }

    /// Room between the elements of a row (`across`), column or scroll box
    /// (`down`) or grid (both), in design pixels. Unreal has none (each slot's
    /// padding).
    pub fn set_gap(self, element: Entity, across: f32, down: f32) {
        element::set_gap(self.ctx.ecs, element, across, down);
    }

    /// How many cells a grid's rows have, at least 1; its elements fill them in
    /// the order they were added. Unreal: `UUniformGridPanel` slots' row and column.
    pub fn set_columns(self, element: Entity, columns: u32) {
        element::set_columns(self.ctx.ecs, element, columns);
    }

    /// A text's font, a `.ttf` or `.otf` file in `assets/` ("" for the
    /// engine's own), and its height in design pixels (0 keeps it). Drawn without
    /// smoothing. Unreal: `UTextBlock::SetFont`.
    pub fn set_font(self, element: Entity, font: &str, size: f32) {
        element::set_font(self.ctx.ecs, element, font, size);
    }

    /// A copy of a text behind it, moved by `x`, `y` design pixels, in `colour`;
    /// a colour with no alpha takes it away. Unreal: `UTextBlock::SetShadowOffset`
    /// + `SetShadowColorAndOpacity`.
    pub fn set_shadow(self, element: Entity, x: f32, y: f32, colour: Color) {
        element::set_shadow(self.ctx.ecs, element, x, y, colour);
    }

    /// Where the lines of a text are in a box wider than they are (`set_size`, or
    /// words that wrap): at its start, centred, at its end, or with both sides
    /// straight (`Align::Fill`). `set_alignment` places the box itself. Unreal:
    /// `UTextBlock::SetJustification`.
    pub fn set_text_alignment(self, element: Entity, align: Align) {
        element::set_text_alignment(self.ctx.ecs, element, align);
    }

    /// Calls `function` of this actor, with the button, each time `button` is
    /// clicked: `ctx.widgets().on_clicked(ok, Self::pressed)`. One function per
    /// button and actor: another replaces it. Until the button or the actor
    /// goes. Unreal: `UButton::OnClicked.AddDynamic`.
    pub fn on_clicked<T: Actor>(self, button: Entity, function: ClickFunction<T>) {
        let me = self.ctx.entity;
        if self.ctx.get::<T>(me).is_none() {
            let class = std::any::type_name::<T>();
            self.ctx.log().warning(&format!("widgets.on_clicked: this actor isn't a {class}, so it has no such function"));
            return;
        }
        element::bind_click(self.ctx.ecs, button, me, Some(Arc::new(function)));
    }

    /// Binds `function` of this actor (class `T`) to `control`, for `listen`.
    fn bind<T: Actor, F: Send + Sync + 'static>(self, control: Entity, listen: Listen, function: F, what: &str) {
        let me = self.ctx.entity;
        if self.ctx.get::<T>(me).is_none() {
            let class = std::any::type_name::<T>();
            self.ctx.log().warning(&format!("widgets.{what}: this actor isn't a {class}, so it has no such function"));
            return;
        }
        element::bind(self.ctx.ecs, control, me, listen, Some(Arc::new(function)));
    }

    /// Calls `function` of this actor each time the player ticks or unticks
    /// `check_box`, with it and whether it's ticked now:
    /// `ctx.widgets().on_check_changed(subtitles, Self::subtitles_changed)`. Not
    /// when code sets it ([`WidgetsGroup::set_checked`]). One function per check
    /// box and actor; until it or the actor goes. Unreal:
    /// `UCheckBox::OnCheckStateChanged.AddDynamic`.
    pub fn on_check_changed<T: Actor>(self, check_box: Entity, function: CheckFunction<T>) {
        self.bind::<T, _>(check_box, Listen::CheckChanged, function, "on_check_changed");
    }

    /// Calls `function` of this actor each time the player moves `slider` to
    /// another value, with it and the value. Not when code sets it. Unreal:
    /// `USlider::OnValueChanged.AddDynamic`.
    pub fn on_value_changed<T: Actor>(self, slider: Entity, function: ValueFunction<T>) {
        self.bind::<T, _>(slider, Listen::ValueChanged, function, "on_value_changed");
    }

    /// Calls `function` of this actor each time the player types in or rubs out
    /// a letter of `text_box`, with it and its writing now. Not when code sets
    /// it. Unreal: `UEditableTextBox::OnTextChanged.AddDynamic`.
    pub fn on_text_changed<T: Actor>(self, text_box: Entity, function: TextFunction<T>) {
        self.bind::<T, _>(text_box, Listen::TextChanged, function, "on_text_changed");
    }

    /// Calls `function` of this actor when the player is done with
    /// `text_box`, with it, its writing and how ([`TextCommit`]: Enter
    /// pressed in it, the mouse or pointer pressed somewhere else, or Escape,
    /// which keeps what's typed). Unreal:
    /// `UEditableTextBox::OnTextCommitted.AddDynamic` (`ETextCommit`).
    ///
    /// [`TextCommit`]: crate::widget::TextCommit
    pub fn on_text_committed<T: Actor>(self, text_box: Entity, function: CommitFunction<T>) {
        self.bind::<T, _>(text_box, Listen::TextCommitted, function, "on_text_committed");
    }

    /// What a text or text box says now (what the player typed); empty for
    /// anything else. Unreal: `UTextBlock::GetText`, `UEditableTextBox::GetText`.
    pub fn text(self, element: Entity) -> String {
        element::text(self.ctx.ecs, element)
    }

    /// Ticks or unticks a check box, without calling its
    /// [`WidgetsGroup::on_check_changed`] function. Unreal: `UCheckBox::SetIsChecked`.
    pub fn set_checked(self, check_box: Entity, checked: bool) {
        element::set_checked(self.ctx.ecs, check_box, checked);
    }

    /// Whether a check box is ticked; false for anything else. Unreal:
    /// `UCheckBox::IsChecked`.
    pub fn is_checked(self, check_box: Entity) -> bool {
        element::is_checked(self.ctx.ecs, check_box)
    }

    /// Whether the mouse is over the element now: over the box it's drawn in,
    /// shown, on the picture its widget is on. Any element (a button, a box, a
    /// text), also where another covers it; false while it isn't drawn or the
    /// mouse is on no picture (taken by the game). To tell a click on a menu from
    /// one outside it. Unreal: `UWidget::IsHovered`.
    pub fn is_hovered(self, element: Entity) -> bool {
        element::is_hovered(self.ctx.ecs, element)
    }

    /// A slider's value, kept in its range and on a step, without calling its
    /// [`WidgetsGroup::on_value_changed`] function. Unreal: `USlider::SetValue`.
    pub fn set_value(self, slider: Entity, value: f32) {
        element::set_value(self.ctx.ecs, slider, value);
    }

    /// A slider's value, or how full a progress bar is; 0 for anything else.
    /// Unreal: `USlider::GetValue`, `UProgressBar::GetPercent`.
    pub fn value(self, element: Entity) -> f32 {
        element::value(self.ctx.ecs, element)
    }

    /// A slider's smallest and largest value, and the step it moves in (0 for
    /// any value); at first 0 to 1, any value. Unreal: `USlider::SetMinValue`,
    /// `SetMaxValue`, `SetStepSize`.
    pub fn set_range(self, slider: Entity, min: f32, max: f32, step: f32) {
        element::set_range(self.ctx.ecs, slider, min, max, step);
    }

    /// Shown dimmed in a text box while it's empty: "Your name". Unreal:
    /// `UEditableTextBox::SetHintText`.
    pub fn set_hint(self, text_box: Entity, hint: &str) {
        element::set_hint(self.ctx.ecs, text_box, hint);
    }

    /// The most letters the player can type in a text box (and code can set
    /// with `set_text`); what's in it already is cut to it. 0 for no limit.
    /// Unreal has none (Godot: `LineEdit.max_length`).
    pub fn set_max_length(self, text_box: Entity, letters: u32) {
        element::set_max_length(self.ctx.ecs, text_box, letters);
    }

    /// An edge around a text's letters, `size` design pixels thick (at least one
    /// pixel of the picture), in `colour`; a size of 0 or a colour with no alpha
    /// takes it away. Unreal: `FSlateFontInfo::OutlineSettings` (`OutlineSize`,
    /// `OutlineColor`) given with `UTextBlock::SetFont`.
    pub fn set_outline(self, text: Entity, size: f32, colour: Color) {
        element::set_outline(self.ctx.ecs, text, size, colour);
    }

    /// The edge of a box, button, check box or text box: `width` design pixels
    /// (0 for none) in `colour`. Unreal: the brush's `OutlineSettings` (`Width`,
    /// `Color`), `UBorder::SetBrush`.
    pub fn set_edge(self, element: Entity, width: f32, colour: Color) {
        element::set_edge(self.ctx.ecs, element, width, colour);
    }

    /// Round corners on a box or button, of this radius in design pixels (0
    /// for square). Unreal: the brush's `OutlineSettings.CornerRadii`.
    pub fn set_corners(self, element: Entity, radius: f32) {
        element::set_corners(self.ctx.ecs, element, radius);
    }

    /// A button's colour as it is, with the mouse or pointer on it, and held
    /// down on it. Unreal: `UButton::SetStyle` (`FButtonStyle` `Normal`,
    /// `Hovered`, `Pressed`).
    pub fn set_button_colours(self, button: Entity, normal: Color, hovered: Color, pressed: Color) {
        element::set_button_colours(self.ctx.ecs, button, normal, hovered, pressed);
    }

    /// How solid an element is, with everything in it: 1 solid (at first), 0
    /// gone but still there to click. Changed where it's drawn, so cheap every
    /// frame. Unreal: `UWidget::SetRenderOpacity`.
    pub fn set_opacity(self, element: Entity, opacity: f32) {
        element::set_opacity(self.ctx.ecs, element, opacity);
    }

    /// Moves an element from where its panel puts it, `x` design pixels right
    /// and `y` down, without moving anything else. Changed where it's drawn.
    /// Unreal: `UWidget::SetRenderTranslation`.
    pub fn set_translation(self, element: Entity, x: f32, y: f32) {
        element::set_translation(self.ctx.ecs, element, x, y);
    }

    /// Makes an element blink until [`WidgetsGroup::stop_animations`]: shown for
    /// the first `shown` part (0 to 1) of every `every` seconds. Unreal: a
    /// looping widget animation, `UUserWidget::PlayAnimation` with
    /// `NumLoopsToPlay` 0.
    pub fn play_blink(self, element: Entity, every: f32, shown: f32) {
        element::play(self.ctx.ecs, element, Change::Blink { every, shown }, every, Ease::Linear);
    }

    /// Fades an element (and what's in it) from opacity `from` to `to` over
    /// `seconds`; it stays at `to` (its opacity from then on). Another fade
    /// takes its place. Unreal: `PlayAnimation` of a widget animation on
    /// `RenderOpacity`.
    pub fn play_fade(self, element: Entity, from: f32, to: f32, seconds: f32, ease: Ease) {
        element::play(self.ctx.ecs, element, Change::Fade { from, to }, seconds, ease);
    }

    /// Moves an element from translation `from` to `to` (design pixels, as
    /// [`WidgetsGroup::set_translation`]) over `seconds`; it stays at `to`.
    /// Another move takes its place. Unreal: `PlayAnimation` of a widget
    /// animation on `RenderTransform.Translation`.
    pub fn play_move(self, element: Entity, from: Vec2, to: Vec2, seconds: f32, ease: Ease) {
        element::play(self.ctx.ecs, element, Change::Move { from: from.into(), to: to.into() }, seconds, ease);
    }

    /// Stops the blink, fade and move playing on an element; it's back to its
    /// own opacity and translation. Unreal: `UUserWidget::StopAllAnimations`.
    pub fn stop_animations(self, element: Entity) {
        element::stop_animations(self.ctx.ecs, element);
    }

    /// Whether a blink, fade or move is playing on an element (a fade or move
    /// that has ended isn't). Unreal: `UUserWidget::IsAnyAnimationPlaying`.
    pub fn is_animating(self, element: Entity) -> bool {
        element::is_animating(self.ctx.ecs, element)
    }

    /// The 3D model a Model element shows, a file in `assets/` ("" for none), in a
    /// small scene of its own: lit by a light of its own, with nothing of the
    /// level's light, fog or effects, over what's behind the element or its colour
    /// ([`WidgetsGroup::set_colour`]). All of it fits however it's turned; the
    /// rest is as it was (its turn, zoom...). It shows once all of it is loaded;
    /// one that can't be read shows nothing, with a warning. Unreal: a scene
    /// capture's render target in a `UImage`.
    pub fn set_model(self, element: Entity, model: &str) {
        model::change(self.ctx.ecs, element, "set_model", &[], |view| view.model = model.to_owned());
    }

    /// Plays one of the shown model's animation clips, again and again, also
    /// while the game is paused when it's on the screen; "" for none (at first). It
    /// takes over on the model that's shown. The model is framed as it is at rest.
    /// Unreal: `USkeletalMeshComponent::PlayAnimation`.
    pub fn set_model_animation(self, element: Entity, clip: &str) {
        model::change(self.ctx.ecs, element, "set_model_animation", &[], |view| view.animation = clip.to_owned());
    }

    /// Turns the shown model to this many degrees: `yaw` around, to the right;
    /// `pitch` with its top towards the viewer, kept within
    /// [`WidgetsGroup::set_model_limits`]; `roll` over its side. All 0 at first.
    /// The light stays where it is. Unreal: `SetRelativeRotation` of what's
    /// captured.
    pub fn set_model_turn(self, element: Entity, yaw: f32, pitch: f32, roll: f32) {
        model::change(self.ctx.ecs, element, "set_model_turn", &[yaw, pitch, roll], |view| view.turn = Vec3::new(yaw, pitch, roll));
    }

    /// How the shown model is turned now, also by the mouse and its spin: yaw (x),
    /// pitch (y) and roll (z) in degrees, yaw and roll from -180 to 180. 0 for
    /// anything else. Unreal: `GetRelativeRotation`.
    pub fn model_turn(self, element: Entity) -> Vec3 {
        self.ctx.ecs.get::<ModelView>(element).map_or(Vec3::ZERO, |view| view.turn)
    }

    /// Turns the shown model by this many degrees more: a stick's or the keys'
    /// share of a turn each tick. Unreal: `AddRelativeRotation`.
    pub fn turn_model(self, element: Entity, yaw: f32, pitch: f32, roll: f32) {
        model::change(self.ctx.ecs, element, "turn_model", &[yaw, pitch, roll], |view| view.turn += Vec3::new(yaw, pitch, roll));
    }

    /// Spins the shown model by this many degrees of yaw a second until it's 0
    /// again; also while the game is paused when it's on the screen. Unreal:
    /// `URotatingMovementComponent::RotationRate`.
    pub fn set_model_spin(self, element: Entity, degrees_per_second: f32) {
        model::change(self.ctx.ecs, element, "set_model_spin", &[degrees_per_second], |view| view.spin = degrees_per_second);
    }

    /// How close the shown model is: 1 (at first) and all of it fits, 2 twice as
    /// large; kept within [`WidgetsGroup::set_model_limits`]. Unreal: a scene
    /// capture's `FOVAngle`.
    pub fn set_model_zoom(self, element: Entity, zoom: f32) {
        model::change(self.ctx.ecs, element, "set_model_zoom", &[zoom], |view| view.zoom = zoom);
    }

    /// How close the shown model is now, also by the wheel; 0 for anything else.
    pub fn model_zoom(self, element: Entity) -> f32 {
        self.ctx.ecs.get::<ModelView>(element).map_or(0.0, |view| view.zoom)
    }

    /// Where the shown model is seen from: `around` degrees to its right and
    /// `above` degrees over it (30 and 22 at first, as in the editor's Assets), with
    /// a lens of `lens` degrees across the element's shorter side (28 at first;
    /// more bends it as close by, less is flatter). It fits whatever the lens.
    /// Unreal: a scene capture's rotation and `FOVAngle`.
    pub fn set_model_view(self, element: Entity, around: f32, above: f32, lens: f32) {
        model::change(self.ctx.ecs, element, "set_model_view", &[around, above, lens], |view| {
            (view.seen_from, view.lens) = ([around, above], lens);
        });
    }

    /// The shown model's own light: the `direction` it shines in as the viewer
    /// sees it (x to the right, y up, z towards them; from above, the left and
    /// the viewer at first), its `colour`, its `strength` (0.9 at first) and how
    /// much comes from all around (`ambient`, 0.35 at first), as strong as the
    /// level's sun and ambient light of the same numbers. Unreal: a directional
    /// and a sky light in a lighting channel of its own.
    pub fn set_model_light(self, element: Entity, direction: Vec3, colour: Color, strength: f32, ambient: f32) {
        let values = [direction.x, direction.y, direction.z, strength, ambient];
        model::change(self.ctx.ecs, element, "set_model_light", &values, |view| {
            (view.light_colour, view.light_strength, view.ambient) = (colour, strength, ambient);
            if direction != Vec3::ZERO {
                view.light_direction = direction;
            }
        });
    }

    /// Lets the player turn the shown model by dragging it and zoom it with the
    /// wheel: how fast, 1 being half a turn for a drag across the element's
    /// shorter side and a tenth closer for each notch; below 0 the other way, 0
    /// not at all (at first, and then the mouse is left to what's behind it). Also
    /// while the game is paused; on a panel, dragged with the panels' pointer.
    /// Unreal has none (`OnMouseMove` of a `UUserWidget`).
    pub fn set_model_mouse(self, element: Entity, turning: f32, zooming: f32) {
        element::set_model_mouse(self.ctx.ecs, element, turning, zooming);
    }

    /// The least and most pitch (-90 and 90 at first) and zoom (0.5 and 3 at
    /// first) of the shown model, for the mouse and game code alike; it's put
    /// within them at once. Unreal: a camera manager's `ViewPitchMin`, `Max`.
    pub fn set_model_limits(self, element: Entity, min_pitch: f32, max_pitch: f32, min_zoom: f32, max_zoom: f32) {
        let values = [min_pitch, max_pitch, min_zoom, max_zoom];
        model::change(self.ctx.ecs, element, "set_model_limits", &values, |view| {
            (view.pitch_limits, view.zoom_limits) = ([min_pitch, max_pitch], [min_zoom, max_zoom]);
        });
    }
}

impl TransformGroup<'_, '_> {
    /// Where this actor is, how it's turned and its size. Unreal:
    /// `AActor::GetActorTransform`.
    pub fn get(self) -> Transform {
        let me = self.ctx.entity;
        self.get_of(me).unwrap_or_default()
    }

    /// Moves, turns or sizes this actor. Unreal: `AActor::SetActorTransform`.
    pub fn set(self, transform: Transform) {
        let me = self.ctx.entity;
        self.set_as(me, transform, "transform.set");
    }

    /// Where this actor is, in metres; Y is up. Unreal: `AActor::GetActorLocation`.
    pub fn location(self) -> Vec3 {
        self.get().translation
    }

    /// Another object's transform; nothing if it's gone. Unreal:
    /// `GetActorTransform` on the other actor.
    pub fn get_of(self, of: Entity) -> Option<Transform> {
        self.ctx.get::<Transform>(of).copied()
    }

    /// Moves, turns or sizes another object; false if it's gone. What physics
    /// moves is put back where its body is: move that with
    /// [`teleport`](Self::teleport). A Baked light can't be moved (its light is
    /// baked where it is): false, and a warning once. Unreal: `SetActorTransform`
    /// on the other actor (a Static one isn't moved, with a warning).
    pub fn set_of(self, of: Entity, transform: Transform) -> bool {
        self.set_as(of, transform, "transform.set_of")
    }

    /// [`Self::set_of`], called as `called` (what a refusal's warning names).
    fn set_as(self, of: Entity, transform: Transform, called: &'static str) -> bool {
        // A Baked light's light stays where it was baked: it can't be moved.
        if self.ctx.get::<Transform>(of).is_some_and(|now| *now != transform) && super::light::refuses_change(self.ctx.ecs, of, called) {
            return false;
        }
        let Some(mut t) = self.ctx.get_mut::<Transform>(of) else { return false };
        *t = transform;
        true
    }

    /// Puts an object somewhere else at once, with the body physics moves or the
    /// character's own movement: nothing between is hit, and it goes on from
    /// there. With `keep_velocity` as fast as it was (through a portal), else from
    /// standing still (back to a checkpoint): put somewhere in its `on_begin`, it
    /// also loses the start speed its Properties give it, unless `keep_velocity` is
    /// true. `to` is as [`get_of`](Self::get_of) gives it: from what it's attached
    /// to, for an attached object, which stays attached there. A character stays
    /// upright and looks the way it's turned, and is lifted out of what it's put
    /// into, up to 2 m, as where play starts. What sleeps wakes, also what lay on
    /// it. False if it's gone, or `to` has a number that isn't one (NaN,
    /// infinite). Unreal: `AActor::SetActorTransform` with
    /// `ETeleportType::TeleportPhysics` (`keep_velocity`) or `ResetPhysics`; Unity:
    /// `Rigidbody.position`; Godot: a body's state `transform` in
    /// `_integrate_forces`.
    pub fn teleport(self, of: Entity, to: Transform, keep_velocity: bool) -> bool {
        if super::light::refuses_change(self.ctx.ecs, of, "transform.teleport") {
            return false;
        }
        crate::teleport::teleport(self.ctx.ecs, of, to, keep_velocity)
    }

    /// Where another object is; nothing if it's gone. Unreal:
    /// `GetActorLocation` on the other actor.
    pub fn location_of(self, of: Entity) -> Option<Vec3> {
        self.get_of(of).map(|t| t.translation)
    }

    /// Metres from this actor to another; infinite if it's gone. Unreal:
    /// `AActor::GetDistanceTo`.
    pub fn distance_to(self, other: Entity) -> f32 {
        let me = self.ctx.entity;
        match (self.ctx.get::<Transform>(me), self.ctx.get::<Transform>(other)) {
            (Some(a), Some(b)) => a.translation.distance(b.translation),
            _ => f32::INFINITY,
        }
    }
}

impl WorldGroup<'_, '_> {
    /// Seconds since the last frame, as `on_tick` is given. Unreal:
    /// `UWorld::GetDeltaSeconds`.
    pub fn delta_seconds(self) -> f32 {
        crate::pause::frame_seconds(self.ctx.ecs)
    }

    /// Pauses the game, or lets it go on, from the next frame: its time stands
    /// still, and with it physics, characters, animations, particles, sounds and
    /// videos; no class gets `on_tick` but those that ask to
    /// ([`Actor::TICKS_WHEN_PAUSED`](super::Actor::TICKS_WHEN_PAUSED)), no input action
    /// does anything for the others, and timers and routines wait. Widgets on the
    /// screen go on (clicks, text boxes, their animations), and events still
    /// arrive, so a menu works; the animations of widgets on panels and placed
    /// cameras' pictures stand still with the world. A sound played while paused
    /// is heard once the game goes on, but at once, as what plays goes on, in a
    /// sound group with Plays While Paused (Project Settings > Sound), as a menu's.
    ///
    /// The game goes on with the keys as they are then: one let go of during the
    /// pause goes up, and one pressed during it and still held goes down
    /// (`action_started`), as if pressed now. A menu closed by a key the game
    /// uses too calls [`release_held_keys`](InputGroup::release_held_keys) as it
    /// ends the pause, and the key counts once it's pressed again
    /// ([`set_mode`](InputGroup::set_mode) to another mode does that by itself).
    ///
    /// Over when play stops. Unreal: `UGameplayStatics::SetGamePaused`;
    /// Unity: `Time.timeScale = 0`; Godot: `SceneTree.paused`.
    pub fn set_paused(self, paused: bool) {
        crate::pause::set_paused(self.ctx.ecs, paused);
    }

    /// Whether the game is paused, as [`set_paused`](Self::set_paused) last said (at
    /// once, though the pause starts with the next frame). Unreal: `UGameplayStatics::IsGamePaused`.
    pub fn is_paused(self) -> bool {
        crate::pause::is_paused(self.ctx.ecs)
    }

    /// Sets how strong gravity is, in metres per second each second along the
    /// up axis (below 0 falls down: -9.81 is Earth's, -1.62 the Moon's), from
    /// the next physics step until play stops: Level Settings > World > Gravity.
    /// Physics objects fall with it times their own Gravity, characters times
    /// their gravity scale (and jump higher when it's weaker). What isn't a
    /// number is left out. Unreal: `AWorldSettings::GlobalGravityZ` with
    /// `bGlobalGravitySet`; Unity: `Physics.gravity`.
    pub fn set_gravity(self, gravity: f32) {
        if gravity.is_finite() {
            let mut rules = self.ctx.ecs.get_resource_or_init::<WorldRules>();
            if rules.gravity != Some(gravity) {
                rules.gravity = Some(gravity);
            }
        }
    }

    /// The gravity in effect, metres per second each second along the up axis:
    /// the level's own, else Earth's (-9.81). Unreal: `UWorld::GetGravityZ`.
    pub fn gravity(self) -> f32 {
        self.ctx.ecs.get_resource::<WorldRules>().copied().unwrap_or_default().gravity()
    }

    /// Sets how fast the game's time goes, from the next frame until play
    /// stops: 1 as it is, 0.5 half as fast (slow motion), 2 twice; kept within
    /// 0.0001 and 20, what isn't a number left out. Level Settings > World >
    /// Time scale. Physics, characters, animations, particles, timers, routines,
    /// `on_tick`'s seconds and `time_seconds` go with it; sounds, widgets on the
    /// screen and a class's `on_tick` while paused don't. Unreal:
    /// `UGameplayStatics::SetGlobalTimeDilation`; Unity: `Time.timeScale`;
    /// Godot: `Engine.time_scale`.
    pub fn set_time_scale(self, scale: f32) {
        if let Some(scale) = clamp_time_scale(scale) {
            let mut rules = self.ctx.ecs.get_resource_or_init::<WorldRules>();
            if rules.time_scale != scale {
                rules.time_scale = scale;
            }
        }
    }

    /// How fast the game's time goes, as set (the level's own, kept within
    /// 0.0001 and 20). Unreal:
    /// `UGameplayStatics::GetGlobalTimeDilation`.
    pub fn time_scale(self) -> f32 {
        self.ctx.ecs.get_resource::<WorldRules>().map_or(1.0, WorldRules::time_scale_in_use)
    }

    /// Seconds since play started, not counting those the game was paused.
    /// Unreal: `UWorld::GetTimeSeconds`.
    pub fn time_seconds(self) -> f32 {
        let now = self.ctx.ecs.resource::<Time>().elapsed_secs();
        let start = self.ctx.ecs.get_resource::<super::PlayStarted>().map_or(0.0, |s| s.0);
        (now - start).max(0.0)
    }

    /// The first level object with this name in the Outliner. Unreal has no
    /// such function at runtime (names are editor labels there).
    pub fn find(self, name: &str) -> Option<Entity> {
        let world = &mut *self.ctx.ecs;
        let mut query = world.query_filtered::<(Entity, &Name), With<LevelObject>>();
        query.iter(world).find(|(_, n)| n.as_str() == name).map(|(e, _)| e)
    }

    /// The character the player controls. Unreal: `UGameplayStatics::GetPlayerPawn`.
    pub fn player_pawn(self) -> Option<Entity> {
        let world = &mut *self.ctx.ecs;
        let mut query = world.query_filtered::<Entity, With<PlayerController>>();
        query.iter(world).next()
    }

    /// The object running the level's rules: made with Level Settings > Game >
    /// Rules class (else the project's) as play started; none without one.
    /// Unreal: `UGameplayStatics::GetGameMode`.
    pub fn game_rules(self) -> Option<Entity> {
        let world = &mut *self.ctx.ecs;
        let mut query = world.query_filtered::<Entity, With<super::game_classes::GameRulesObject>>();
        query.iter(world).next()
    }

    /// The object showing what's on the screen over the view: made with Level
    /// Settings > Game > HUD class (else the project's) as play started; none
    /// without one. Unreal: `APlayerController::GetHUD`.
    pub fn hud(self) -> Option<Entity> {
        let world = &mut *self.ctx.ecs;
        let mut query = world.query_filtered::<Entity, With<super::game_classes::HudObject>>();
        query.iter(world).next()
    }

    /// A level object's name, as the Scene lists it and [`WorldGroup::find`] finds
    /// it by; "" if it isn't one or it's gone. Unreal: `AActor::GetActorLabel`.
    pub fn name_of(self, object: Entity) -> String {
        let world = &*self.ctx.ecs;
        let named = world.get_entity(object).ok().filter(|e| e.contains::<LevelObject>() && !e.contains::<Disabled>());
        named.and_then(|e| e.get::<Name>()).map(|name| name.as_str().to_owned()).unwrap_or_default()
    }

    /// Opens another level while playing, at the start of the next frame: every
    /// object of this one ends (`on_end`) and goes, but those kept across levels
    /// ([`WorldGroup::keep_across_levels`]), with the screen's widgets (but a kept
    /// object's), a pause, sequences playing, the view through a camera and the
    /// input mode; the new level's objects begin once its files are read
    /// ([`WorldGroup::is_loading_level`]). The game's flags, counts and values stay
    /// ([`GameGroup`]). `path` is a level's file in `assets/` (`levels/Hall.level.ron`,
    /// best a field of [`AssetKind::Level`](super::AssetKind::Level)); the same level
    /// opens anew. False, and nothing changes, if there's no such level. In the
    /// editor's Play, Stop goes back to the level that was open. Unreal:
    /// `UGameplayStatics::OpenLevel`; Unity: `SceneManager.LoadScene`.
    pub fn load_level(self, path: &str) -> bool {
        let Some(file) = crate::level::opening::level_file(path) else {
            self.ctx.log().warning(&format!("world.load_level: there's no level \"{path}\" in the game's assets"));
            return false;
        };
        self.ctx.ecs.get_resource_or_init::<crate::level::opening::LevelToLoad>().0 = Some(file);
        true
    }

    /// The open level's file, in `assets/` (`levels/Hall.level.ron`); "" for a level
    /// that isn't a file. Unreal: `UGameplayStatics::GetCurrentLevelName`.
    pub fn level(self) -> String {
        let current = self.ctx.ecs.get_resource::<crate::level::CurrentLevel>();
        current.and_then(|c| c.path.as_deref()).map(crate::level::opening::level_name_in_assets).unwrap_or_default()
    }

    /// The level the game starts on (Project Settings > Levels > Start Level), in
    /// `assets/`: for a menu's New Game. "" if none is set. Unreal:
    /// `UGameMapsSettings::GetGameDefaultMap`.
    pub fn start_level(self) -> String {
        let project = self.ctx.ecs.get_resource::<crate::project::ProjectSettings>();
        project.and_then(|p| p.start_level()).map(|file| crate::level::opening::level_name_in_assets(&file)).unwrap_or_default()
    }

    /// Ends the game at the end of the frame; in the editor's Play, stops Play.
    /// Unreal: `UKismetSystemLibrary::QuitGame`; Unity: `Application.Quit`.
    pub fn quit(self) {
        let world = &mut *self.ctx.ecs;
        if world.contains_resource::<crate::PlayingOnItsOwn>() {
            world.send_event(AppExit::Success);
        } else if let Some(mut next) = world.get_resource_mut::<NextState<crate::EngineMode>>() {
            next.set(crate::EngineMode::Editing);
        }
    }

    /// Keeps an object (with what's attached to it, its components and the
    /// widgets its class made on the screen) when another level opens
    /// ([`WorldGroup::load_level`]), or not: its class goes on, without
    /// `on_end` and `on_begin`, while the next level loads and after, until play
    /// stops. For a loading screen, music or a game's own data kept across
    /// levels. One attached to another is let go of where it is (as
    /// [`AttachGroup::detach`]), so it doesn't go with what it was on: only a whole
    /// object is kept, as Unity keeps only roots. Nothing if it's gone. Unity:
    /// `Object.DontDestroyOnLoad`; Unreal:
    /// what lives in the `UGameInstance` (or the actors of
    /// `AGameModeBase::GetSeamlessTravelActorList`).
    pub fn keep_across_levels(self, object: Entity, keep: bool) {
        let Ok(mut entity) = self.ctx.ecs.get_entity_mut(object) else { return };
        if entity.contains::<Disabled>() {
            return;
        }
        match keep {
            true => drop(entity.insert(crate::level::opening::KeptAcrossLevels)),
            false => drop(entity.remove::<crate::level::opening::KeptAcrossLevels>()),
        }
        if keep {
            super::attach::detach(self.ctx.ecs, object);
        }
    }

    /// Whether the object is kept across levels ([`WorldGroup::keep_across_levels`]).
    pub fn is_kept_across_levels(self, object: Entity) -> bool {
        self.ctx.get::<crate::level::opening::KeptAcrossLevels>(object).is_some()
    }

    /// Whether the open level's files (its models, materials and textures) are still
    /// being read: its objects haven't begun yet. Objects kept across levels go on
    /// meanwhile, to show a loading screen. Unreal: `IsAsyncLoading` while a map
    /// loads; Unity: `AsyncOperation.isDone`, the other way round.
    pub fn is_loading_level(self) -> bool {
        self.ctx.ecs.get_resource::<crate::level::opening::LevelLoading>().is_some_and(|l| l.is_loading())
    }

    /// How much of the open level's files have been read, 0 to 1 (1 once it's
    /// loaded), for a loading screen's bar. Unreal: `GetAsyncLoadPercentage` (0 to
    /// 100); Unity: `AsyncOperation.progress`.
    pub fn level_loading_progress(self) -> f32 {
        self.ctx.ecs.get_resource::<crate::level::opening::LevelLoading>().map_or(1.0, |l| l.progress())
    }

    /// Adds an object to the level until play stops; its class's `on_begin`
    /// runs next frame. Nothing (and a warning) if it names a class there's
    /// none of. Unreal: `UWorld::SpawnActor` (null for a class it can't make).
    pub fn spawn(self, data: &LevelObjectData) -> Option<Entity> {
        if let Some(actor) = &data.actor {
            if !self.ctx.ecs.resource::<ActorRegistry>().0.contains_key(&actor.class) {
                self.ctx.log().warning(&format!("world.spawn: there is no class \"{}\"", actor.class));
                return None;
            }
        }
        let world = &mut *self.ctx.ecs;
        let entity = spawn_object(world, data);
        world.entity_mut(entity).insert(SpawnedInPlay);
        Some(entity)
    }

    /// Adds the objects of a prefab file (`path` in `assets/`, chosen in
    /// Details with a field of [`AssetKind::Prefab`](super::AssetKind::Prefab))
    /// until play stops, its middle at `at`: each moved, turned and scaled with
    /// it. Gives them in the prefab's order, its first (main) one first; their
    /// classes' `on_begin` run next frame, with fields naming another of them
    /// set to that one (not another copy's). Nothing (and a warning) if the
    /// file can't be read; an object naming a class there's none of is left
    /// out (and a warning), so if that's the first one, the first given is the
    /// next. Unreal: `UWorld::SpawnActor` with a Blueprint class; Unity:
    /// `Object.Instantiate(prefab, position, rotation)`.
    pub fn spawn_prefab(self, path: &str, at: Transform) -> Vec<Entity> {
        let objects = prefab_objects(self.ctx, path, at).unwrap_or_default();
        spawn_all(self.ctx, &objects)
    }

    /// Removes an object until play stops; its class's `on_end` runs, and its
    /// components' classes'. What's attached to it is let go of where it is.
    /// Unreal: `AActor::Destroy`.
    pub fn despawn(self, entity: Entity) {
        let me = self.ctx.entity;
        let world = &mut *self.ctx.ecs;
        for attached in super::attach::attached_to(world, entity) {
            super::attach::detach(world, attached);
        }
        // This actor's struct is in use right now, so its own `on_end` runs on Stop. The
        // classes of its components end with it (Unreal: its components' `EndPlay`).
        super::end_object_classes(world, entity, Some(me));
        // Hidden from everything rather than despawned, so Stop can bring it back.
        // Its timers and routines go (also this actor's own, whose `on_end`
        // waits for Stop).
        super::hide_until_stop(world, entity);
    }

    /// The first object in the Outliner with `tag` (or one under it).
    /// Unreal: the first of `UGameplayStatics::GetAllActorsWithTag`.
    pub fn first_with_tag(self, tag: &str) -> Option<Entity> {
        self.all_with_tag(tag).into_iter().next()
    }

    /// Every object with `tag` (or one under it), in the Outliner's order.
    /// Removed ones aren't in it. Unreal: `UGameplayStatics::GetAllActorsWithTag`.
    pub fn all_with_tag(self, tag: &str) -> Vec<Entity> {
        let world = &mut *self.ctx.ecs;
        let mut query = world.query::<(Entity, &Tags, Option<&ListOrder>)>();
        let mut found: Vec<_> = query
            .iter(world)
            .filter(|(_, tags, _)| tags.has(tag))
            .map(|(e, _, order)| (order.copied(), e))
            .collect();
        found.sort();
        found.into_iter().map(|(_, e)| e).collect()
    }
}

/// What `world.spawn_prefab(path, at)` would add, read from the file; none
/// (and a warning in the actor's log) if it can't be read.
pub(super) fn prefab_objects(ctx: &mut ActorContext, path: &str, at: Transform) -> Option<Vec<LevelObjectData>> {
    match crate::prefab::Prefab::load(&crate::asset_root().join(path)) {
        Ok(prefab) => Some(prefab.objects_at(at)),
        Err(e) => {
            ctx.log().warning(&format!("world.spawn_prefab: {e}"));
            None
        }
    }
}

/// Spawns each object as `world.spawn` does, leaving out those it can't make;
/// fields of one naming another of them link to that one, not to an object of
/// the same name elsewhere (another copy of the prefab).
pub(super) fn spawn_all(ctx: &mut ActorContext, objects: &[LevelObjectData]) -> Vec<Entity> {
    let made: Vec<(Entity, &LevelObjectData)> = objects.iter().filter_map(|object| Some((ctx.world().spawn(object)?, object))).collect();
    // As their fields, one attached to another of them goes on that one.
    super::attach::attach_within(ctx.ecs, &made);
    let made: Vec<Entity> = made.into_iter().map(|(e, _)| e).collect();
    super::object_ref::link_within(ctx.ecs, &made);
    made
}

impl TagsGroup<'_, '_> {
    /// Whether the object has `tag`, or a tag under it: `"Item.Key"` is true
    /// for `Item.Key.Red`. Unreal: `AActor::ActorHasTag`.
    pub fn has(self, of: Entity, tag: &str) -> bool {
        self.ctx.get::<Tags>(of).is_some_and(|tags| tags.has(tag))
    }

    /// The object's tags, as written in its Details. Unreal: `AActor::Tags`.
    pub fn all(self, of: Entity) -> Vec<String> {
        self.ctx.get::<Tags>(of).map(|tags| tags.0.clone()).unwrap_or_default()
    }

    /// Gives the object a tag until play stops: a door can be tagged `Open`
    /// while it is. Nothing if it has it (or the tag is empty). Its other tags
    /// stay as they are. Unreal: `Tags.AddUnique`.
    pub fn add(self, of: Entity, tag: &str) {
        let tag = clean_tag(tag);
        let mut tags = self.ctx.tags().all(of);
        if tag.is_empty() || tags.iter().any(|t| t == tag) {
            return;
        }
        tags.push(tag.to_owned());
        self.ctx.set_tags(of, tags);
    }

    /// Takes a tag off the object until play stops; only that exact tag, not
    /// those under it. Its other tags stay as they are. Unreal: `Tags.Remove`.
    pub fn remove(self, of: Entity, tag: &str) {
        let tag = clean_tag(tag);
        let mut tags = self.ctx.tags().all(of);
        tags.retain(|t| t != tag);
        self.ctx.set_tags(of, tags);
    }
}

impl ActorContext<'_> {
    /// Sets the object's tags as given (no cleaning: an empty or repeated tag
    /// from its Details stays where it is).
    fn set_tags(&mut self, entity: Entity, tags: Vec<String>) {
        let Ok(mut object) = self.ecs.get_entity_mut(entity) else { return };
        if tags.is_empty() {
            object.remove::<Tags>();
        } else if object.get::<Tags>().is_none_or(|t| t.0 != tags) {
            object.insert(Tags(tags));
        }
    }
}

impl<'a, 'w> ComponentsGroup<'a, 'w> {
    /// A component of any object, e.g. `ctx.components().get::<Character>(e)`.
    /// Unreal: `AActor::FindComponentByClass`.
    pub fn get<C: Component>(self, of: Entity) -> Option<&'a C> {
        let ctx: &'a mut ActorContext<'w> = self.ctx;
        let world: &'a World = &*ctx.ecs;
        world.get::<C>(of)
    }

    /// The same, to change it.
    pub fn get_mut<C: Component<Mutability = Mutable>>(self, of: Entity) -> Option<Mut<'a, C>> {
        let ctx: &'a mut ActorContext<'w> = self.ctx;
        ctx.ecs.get_mut::<C>(of)
    }

    /// The component of `of` called `name`, as its Properties lists it under
    /// Components (a light, a sound, a model, a collision volume...): what the
    /// functions of its kind take (`light.set_intensity`, `sound.start`). `None` if
    /// it has none of that name. Unreal: `AActor::GetComponentByClass` and
    /// `FindComponentByTag`; here by its name.
    pub fn find(self, of: Entity, name: &str) -> Option<Entity> {
        let world = &*self.ctx.ecs;
        let named = |e: &Entity| world.get::<ObjectComponent>(*e).is_some_and(|c| c.name == name) && world.get::<Disabled>(*e).is_none();
        component_entities(world, of).into_iter().find(named)
    }

    /// Every component of `of`, in the order Properties lists them, then those
    /// added by [`add`](Self::add); not those removed. None for what isn't an
    /// object or has none. Unreal: `AActor::GetComponents`.
    pub fn list(self, of: Entity) -> Vec<Entity> {
        let world = &*self.ctx.ecs;
        let mut all = component_entities(world, of);
        all.retain(|e| world.get::<Disabled>(*e).is_none());
        all
    }

    /// Adds a component to the object `of` until play stops, `at` its place from
    /// it: of `kind`, one of + Add's kinds (`"Point Light"`, `"Spot Light"`,
    /// `"Sound"`, `"Particles"`, `"Collision Volume"`, `"Model"` without a file
    /// yet; [`COMPONENT_KINDS`](crate::level::components::COMPONENT_KINDS)), or
    /// the name of one of the game's component classes
    /// ([`Actor::COMPONENT`](super::Actor::COMPONENT)), a place with that class on
    /// it, which begins next frame. Called `name`, or the kind's name if empty,
    /// made apart from its others' ("Sound 2"): [`name_of`](Self::name_of) says
    /// which. A light lights as Dynamic. `None` if `of` isn't an object (a
    /// component isn't one), there's no such kind or class (said in the log), or
    /// `at` has a number that isn't one (NaN, infinite). Unreal:
    /// `AActor::AddComponentByClass`.
    pub fn add(self, of: Entity, kind: &str, name: &str, at: Transform) -> Option<Entity> {
        use crate::level::components::{free_name, spawn_component, ObjectComponentData};
        if !(at.translation.is_finite() && at.rotation.is_finite() && at.scale.is_finite()) {
            return None;
        }
        let world = &mut *self.ctx.ecs;
        let object = world.get_entity(of).ok().filter(|o| o.contains::<LevelObject>() && !o.contains::<Disabled>())?;
        let owner_is_static = object.contains::<crate::bake::StaticGeometry>();
        let is_component_class = world.resource::<ActorRegistry>().0.get(kind).map(|class| class.component);
        let mut data = match (ObjectComponentData::new(kind, kind), is_component_class) {
            (Some(made), _) => made,
            (None, Some(true)) => ObjectComponentData::of_class(kind, kind),
            (None, Some(false)) => {
                warn!("components.add: {kind} is an object's class, not a component's (nos::Component)");
                return None;
            }
            (None, None) => {
                warn!("components.add: no component kind or component class called \"{kind}\"");
                return None;
            }
        };
        // Apart from every one it has, also those added or removed while playing.
        let built = component_entities(world, of);
        let taken: Vec<&str> = built.iter().filter_map(|e| world.get::<ObjectComponent>(*e)).map(|c| c.name.as_str()).collect();
        let wanted = if name.trim().is_empty() { kind } else { name.trim() };
        data.name = free_name(wanted, &taken);
        data.transform = (&at).into();
        let made = spawn_component(world, of, &data, owner_is_static);
        world.entity_mut(made).insert(SpawnedInPlay);
        Some(made)
    }

    /// Removes a component of an object until play stops: its class ends
    /// (`on_end`, unless it's the one asking, whose `on_end` waits for Stop), and
    /// what was in its volume and is in none of its object's others leaves it
    /// (`on_component_overlap_end`, `on_overlap_end`) next frame. The components on
    /// it go on what it was on (at its point), where they are, as Properties'
    /// Components list does: they and their classes go on, and Stop puts them back as
    /// the level has them. False if `component` isn't one, or is gone already.
    /// Unreal: `UActorComponent::DestroyComponent` with `bPromoteChildren`.
    pub fn remove(self, component: Entity) -> bool {
        let world = &mut *self.ctx.ecs;
        if world.get::<ObjectComponent>(component).is_none() || world.get::<Disabled>(component).is_some() {
            return false;
        }
        super::promote_components_on(world, component);
        self.ctx.world().despawn(component);
        true
    }

    /// The object a component is of; `None` if `component` isn't one (or is
    /// gone). Unreal: `UActorComponent::GetOwner`.
    pub fn owner_of(self, component: Entity) -> Option<Entity> {
        crate::level::components::owner_of(self.ctx.ecs, component)
    }

    /// Puts `component` on `parent`, another component of its object or the object
    /// itself (its root), at `point` of that one's model (a bone, an empty, a point
    /// added in the Model tab, as [`TransformGroup::attach_points`] lists them; "" for
    /// none), `offset` from it as `rules` say ([`AttachRules`]). From then on it moves
    /// with that one, the same frame its animation moves it, until
    /// [`detach`](Self::detach), another `attach_to` or play stops, which puts it back on
    /// what the level has it on. False, and it stays as it was, if either is gone, they
    /// aren't of one object (an object itself is attached with `transform.attach_to`),
    /// `parent` is on `component`, there's no such point or it's a Baked light (as on a
    /// Static object; the log says why). Unreal: `USceneComponent::AttachToComponent`
    /// with a `SocketName`.
    pub fn attach_to(self, component: Entity, parent: Entity, point: &str, offset: Transform, rules: AttachRules) -> bool {
        // A Baked light's light stays where it was baked: it can't be moved.
        if self.ctx.ecs.get::<ObjectComponent>(component).is_none() || super::light::refuses_change(self.ctx.ecs, component, "components.attach_to") {
            return false;
        }
        match super::attach_component(self.ctx.ecs, component, parent, point, offset, rules, true) {
            Ok(()) => true,
            Err(why) => {
                if let Some(why) = why {
                    self.ctx.log().write(LogLevel::Warning, &format!("components.attach_to: not attached, as {why}"));
                }
                false
            }
        }
    }

    /// Takes `component` off the component it's on (or the point), back onto its object
    /// itself where it is now: it moves with the object from there, until play stops.
    /// Nothing if it's on its object already, or isn't a component. Unreal:
    /// `USceneComponent::DetachFromComponent` with `KeepWorldTransform`, though there a
    /// component let go of stays still in the world; here it's on its object again.
    pub fn detach(self, component: Entity) {
        super::detach_component(self.ctx.ecs, component);
    }

    /// What `component` is on: another component of its object, or the object itself
    /// (also at a point of either). `None` if it isn't a component. Unreal:
    /// `USceneComponent::GetAttachParent` (the root component for one on it).
    pub fn attach_parent(self, component: Entity) -> Option<Entity> {
        super::component_parent(self.ctx.ecs, component)
    }

    /// A component's name; empty if it isn't one. Unreal: `UObject::GetName`.
    pub fn name_of(self, component: Entity) -> String {
        self.ctx.ecs.get::<ObjectComponent>(component).map(|c| c.name.clone()).unwrap_or_default()
    }
}

impl ScreenGroup<'_, '_> {
    /// How surfaces are drawn: lit as in the game, only their light, their
    /// wireframe… until play stops. Unreal: view modes (the `viewmode` command).
    pub fn set_draw_mode(self, mode: DrawMode) {
        self.ctx.ecs.insert_resource(mode);
    }

    /// How surfaces are drawn now.
    pub fn draw_mode(self) -> DrawMode {
        self.ctx.ecs.get_resource::<DrawMode>().copied().unwrap_or_default()
    }

    /// Whether fog, the sky or particles are drawn, and things sway in the wind,
    /// until play stops. Unreal: show flags (the `show` command).
    pub fn set_show_flag(self, flag: ShowFlag, on: bool) {
        self.ctx.ecs.get_resource_or_init::<ShowFlags>().set(flag, on);
    }

    /// Whether fog, the sky or particles are drawn, and things sway, now.
    pub fn show_flag(self, flag: ShowFlag) -> bool {
        self.ctx.ecs.get_resource::<ShowFlags>().copied().unwrap_or_default().get(flag)
    }

    /// Runs `shader` (a `.wgsl` file in the game's `assets/`, such as
    /// `"Shaders/Grey.wgsl"`, or a screen effect material, a `.material.ron` of the
    /// kind Screen Effect, its parameters its settings) over the picture of `camera`: the player's view
    /// (`ctx.camera().object()`) or a Camera placed in the level. It runs after
    /// the effects already on it; if it's on already, only its weight changes.
    /// `weight` from 0 (off) to 1 (all of the effect's picture) mixes it over
    /// the picture before it. It stays until [`ScreenGroup::remove_effect`] or
    /// play stops. False if `camera` isn't a camera. Unreal:
    /// `UCameraComponent::AddOrUpdateBlendable` with a post-process material.
    pub fn add_effect(self, camera: Entity, shader: &str, weight: f32) -> bool {
        screen_effect::add_effect(self.ctx.ecs, camera, shader, weight)
    }

    /// Takes `shader` off `camera`'s picture; false if it wasn't on. Unreal:
    /// `UCameraComponent::RemoveBlendable`.
    pub fn remove_effect(self, camera: Entity, shader: &str) -> bool {
        screen_effect::remove_effect(self.ctx.ecs, camera, shader)
    }

    /// Sets the setting `name` (an `f32` in the shader's `Settings` struct) of
    /// the effect `shader` on `camera`; the others keep the shader's defaults.
    /// False if that effect isn't on `camera`, or (once the shader is loaded)
    /// it has no such setting, which is also logged. Unreal:
    /// `UMaterialInstanceDynamic::SetScalarParameterValue`.
    pub fn set_effect_value(self, camera: Entity, shader: &str, name: &str, value: f32) -> bool {
        screen_effect::set_effect_value(self.ctx.ecs, camera, shader, name, value)
    }

    /// The setting `name` of the effect `shader` on `camera`: as set, else the
    /// shader's default once it's loaded, else 0 (also if the effect isn't
    /// on). Unreal: `UMaterialInstanceDynamic::GetScalarParameterValue`.
    pub fn effect_value(self, camera: Entity, shader: &str, name: &str) -> f32 {
        screen_effect::effect_value(self.ctx.ecs, camera, shader, name)
    }

    /// Sets the vector or colour setting `name` (a `vec2<f32>` to `vec4<f32>`
    /// in the shader's `Settings` struct) of the effect `shader` on `camera`:
    /// x, y, z, w, as many as it has. A setting marked `// colour` takes red,
    /// green, blue (and alpha) as a colour picker shows them (sRGB); the
    /// shader gets it as linear light. False if that effect isn't on `camera`,
    /// or (once the shader is loaded) it has no such setting, which is also
    /// logged. Unreal: `UMaterialInstanceDynamic::SetVectorParameterValue`.
    pub fn set_effect_vector(self, camera: Entity, shader: &str, name: &str, value: Vec4) -> bool {
        screen_effect::set_effect_vector(self.ctx.ecs, camera, shader, name, value)
    }

    /// The vector or colour setting `name` of the effect `shader` on `camera`:
    /// as set, else the shader's default once it's loaded, else 0 (also if the
    /// effect isn't on, or the setting is one number). Unreal:
    /// `UMaterialInstanceDynamic::GetVectorParameterValue`.
    pub fn effect_vector(self, camera: Entity, shader: &str, name: &str) -> Vec4 {
        screen_effect::effect_vector(self.ctx.ecs, camera, shader, name)
    }

    /// Sets how `camera`'s picture is made of its light: its exposure, tone
    /// curve, bloom, ambient occlusion or volumetric fog, over what the Effect
    /// Volumes it's in say, until [`ScreenGroup::reset_picture_value`]
    /// or play stops. Counts when lit per pixel. `camera` is the player's view (`ctx.camera().object()`) or a
    /// Camera placed in the level. Kept in the setting's range; false if
    /// `camera` isn't a camera or `value` isn't a number. Unreal: a camera's
    /// `PostProcessSettings` (`BloomIntensity` and its `bOverride_BloomIntensity`).
    pub fn set_picture_value(self, camera: Entity, setting: PictureSetting, value: f32) -> bool {
        picture::set_picture_value(self.ctx.ecs, camera, setting, Some(value))
    }

    /// Lets the Effect Volumes decide `setting` on `camera` again (the
    /// engine's own where none does); false if it isn't a camera. Unreal: its `bOverride_` switched off.
    pub fn reset_picture_value(self, camera: Entity, setting: PictureSetting) -> bool {
        picture::set_picture_value(self.ctx.ecs, camera, setting, None)
    }

    /// `setting` as `camera`'s picture has it where it is now: its own from
    /// [`ScreenGroup::set_picture_value`], else the Effect Volumes' and the
    /// level's (but the level's exposure isn't in a placed Camera's picture: the
    /// TV showing it gets it); 0 if it isn't a camera. Unreal: the player camera
    /// manager's final post-process settings.
    pub fn picture_value(self, camera: Entity, setting: PictureSetting) -> f32 {
        picture::picture_value(self.ctx.ecs, camera, setting)
    }
}

/// How bad a log message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

impl LogGroup<'_, '_> {
    /// A message in the log, after the actor's name. Unreal: `UE_LOG` with `Display`.
    pub fn info(self, message: &str) {
        self.write(LogLevel::Info, message);
    }

    /// Unreal: `UE_LOG` with `Warning`.
    pub fn warning(self, message: &str) {
        self.write(LogLevel::Warning, message);
    }

    /// Unreal: `UE_LOG` with `Error`.
    pub fn error(self, message: &str) {
        self.write(LogLevel::Error, message);
    }

    pub(crate) fn write(self, level: LogLevel, message: &str) {
        let me = self.ctx.entity;
        let who = self.ctx.get::<Name>(me).map_or_else(|| me.to_string(), |n| n.to_string());
        // The Console's category `game` (Unreal: `LogTemp`).
        match level {
            LogLevel::Info => info!(target: "game", "{who}: {message}"),
            LogLevel::Warning => warn!(target: "game", "{who}: {message}"),
            LogLevel::Error => error!(target: "game", "{who}: {message}"),
        }
    }
}

impl ConsoleGroup<'_, '_> {
    /// Adds the console command `name`, which calls `function` of this actor
    /// (class `T`) with the words typed after it: `ctx.console().add_command("time_of_day",
    /// "Sets the hour: time_of_day 18", Self::set_time_of_day)`.
    /// Typed in any case, in the editor's Console or the game's console, until
    /// this actor ends or [`remove_command`](Self::remove_command). False (and said
    /// in the log) if the name isn't one word of letters, digits, `_`, `.` or `-`,
    /// or another's command has it; one of its own by that name is replaced.
    /// Unreal: `IConsoleManager::RegisterConsoleCommand` with an
    /// `FConsoleCommandWithArgsDelegate`.
    pub fn add_command<T: Actor>(self, name: &str, help: &str, function: crate::console::ConsoleFunction<T>) -> bool {
        if self.ctx.get::<T>(self.ctx.entity).is_none() {
            let class = std::any::type_name::<T>();
            self.ctx.log().warning(&format!("console.add_command: this actor isn't a {class}, so it has no such function"));
            return false;
        }
        self.add_command_calling(name, help, Some(Arc::new(function)))
    }

    /// [`add_command`](Self::add_command) for a C++ class, whose header keeps the function.
    pub(crate) fn add_command_calling(self, name: &str, help: &str, function: Option<Arc<dyn std::any::Any + Send + Sync>>) -> bool {
        let me = self.ctx.entity;
        let added = self.ctx.ecs.get_resource_mut::<crate::console::ConsoleCommands>().is_some_and(|mut c| c.add_for_actor(me, name, help, function));
        if !added {
            let why = if crate::console::is_command_name(name) { "another has a command by that name" } else { "a name is one word" };
            self.ctx.log().warning(&format!("console.add_command(\"{name}\"): not added, {why}"));
        }
        added
    }

    /// Takes away this actor's command `name`; false if it has none by that
    /// name (another's stays). Unreal: `IConsoleManager::UnregisterConsoleObject`.
    pub fn remove_command(self, name: &str) -> bool {
        let me = self.ctx.entity;
        self.ctx.ecs.get_resource_mut::<crate::console::ConsoleCommands>().is_some_and(|mut c| c.remove_for_actor(me, name))
    }

    /// Runs `line` as if typed in the console ("stats fps", "time_scale 0.5"), later this
    /// frame, after the actors' turns. Unreal: `APlayerController::ConsoleCommand`,
    /// `UKismetSystemLibrary::ExecuteConsoleCommand`.
    pub fn run(self, line: &str) {
        if let Some(mut input) = self.ctx.ecs.get_resource_mut::<crate::console::ConsoleInput>() {
            input.run(line);
        }
    }
}

impl MotionGroup<'_, '_> {
    /// Moves this pawn in `direction` this frame, `scale` times as fast (1 is
    /// full speed; less walks slower). Call it every frame it should move: what
    /// was added is used up by the movement each frame, and inputs added in the
    /// same frame add up (to full speed at most). Nothing if it isn't a pawn.
    /// Unreal: `APawn::AddMovementInput`.
    pub fn add_input(self, direction: Vec3, scale: f32) {
        let me = self.ctx.entity;
        let input = direction * scale;
        if !input.is_finite() {
            return;
        }
        if let Some(mut pawn) = self.ctx.get_mut::<Pawn>(me) {
            pawn.movement += input;
        }
    }

    /// Where this pawn looks: turned by its yaw, then its pitch (no roll),
    /// turned with [`add_yaw_input`](Self::add_yaw_input) and
    /// [`add_pitch_input`](Self::add_pitch_input); to walk where the view faces, flatten
    /// its `forward` and pass that to [`add_input`](Self::add_input). Identity
    /// if it isn't a pawn. Unreal: `APawn::GetControlRotation`.
    pub fn control_rotation(self) -> Quat {
        let me = self.ctx.entity;
        self.ctx.get::<Pawn>(me).map_or(Quat::IDENTITY, |p| Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.0))
    }

    /// Turns where this pawn looks sideways by `radians`, right for more than
    /// 0, from now on (inputs in one frame add up; a mouse's movement scaled by
    /// a sensitivity, or a stick's times `dt`). Nothing if it isn't a pawn.
    /// Unreal: `APawn::AddControllerYawInput` (in degrees there).
    pub fn add_yaw_input(self, radians: f32) {
        let me = self.ctx.entity;
        if !radians.is_finite() {
            return;
        }
        if let Some(mut pawn) = self.ctx.get_mut::<Pawn>(me) {
            pawn.yaw -= radians;
        }
    }

    /// Turns where this pawn looks up (more than 0) or down by `radians`, kept
    /// within the player's view pitch limits
    /// ([`CameraGroup::set_view_pitch_limits`]);
    /// another pawn's stop just short of straight up and down. Nothing if it
    /// isn't a pawn. Unreal: `APawn::AddControllerPitchInput`, limited by
    /// `APlayerCameraManager::ViewPitchMin` / `ViewPitchMax`.
    pub fn add_pitch_input(self, radians: f32) {
        let me = self.ctx.entity;
        if !radians.is_finite() {
            return;
        }
        let (min, max) = self
            .ctx
            .get::<PlayerController>(me)
            .map_or((-VIEW_PITCH_LIMIT, VIEW_PITCH_LIMIT), |p| (p.view_pitch_min, p.view_pitch_max));
        if let Some(mut pawn) = self.ctx.get_mut::<Pawn>(me) {
            pawn.pitch = (pawn.pitch + radians).clamp(min, max);
        }
    }
}

impl AnimationGroup<'_, '_> {
    /// Plays the animation states of `file` (a `.states.ron` in `assets/`, a class's
    /// field) on `model`'s animated model, in place of its clip, from their start, until
    /// play stops; "" takes them off and it plays its clip again. `model` is the model
    /// itself (an object or a model component), or an object whose first model
    /// component it is. False (and said in the log) if there's no animated model, or
    /// the file can't be read or has no states. Unreal:
    /// `USkeletalMeshComponent::SetAnimInstanceClass`.
    pub fn set_states(self, model: Entity, file: &str) -> bool {
        states::set_states(self.ctx.ecs, model, file)
    }

    /// The file of the animation states `model` plays; "" for none. Unreal:
    /// `USkeletalMeshComponent::GetAnimClass`.
    pub fn states(self, model: Entity) -> String {
        states::states_of(self.ctx.ecs, model)
    }

    /// The state it's in; "" if it plays none. Unreal: `UAnimInstance::GetCurrentStateName`.
    pub fn state(self, model: Entity) -> String {
        states::state_of(self.ctx.ecs, model)
    }

    /// Seconds since it came into that state; 0 if it plays none. Unreal:
    /// `UAnimInstance::GetInstanceCurrentStateElapsedTime`.
    pub fn time_in_state(self, model: Entity) -> f32 {
        states::time_in_state(self.ctx.ecs, model)
    }

    /// Sets a number of its states' values (a flag's on for any but 0), counted from
    /// this frame's transitions and blends; nothing if it plays none, or has no value
    /// of that name (said once). Unreal: setting a float variable of the anim instance.
    pub fn set_number(self, model: Entity, name: &str, value: f32) {
        states::set_value(self.ctx.ecs, model, name, value);
    }

    /// One of its values (a flag 1 when on); 0 if there's none.
    pub fn number(self, model: Entity, name: &str) -> f32 {
        states::value_of(self.ctx.ecs, model, name)
    }

    /// Turns a flag of its values on or off (a number is 1 or 0). Unreal: setting a
    /// bool variable of the anim instance.
    pub fn set_flag(self, model: Entity, name: &str, on: bool) {
        states::set_value(self.ctx.ecs, model, name, f32::from(u8::from(on)));
    }

    /// Whether a flag of its values is on (a number that isn't 0); off if there's none.
    pub fn flag(self, model: Entity, name: &str) -> bool {
        states::value_of(self.ctx.ecs, model, name) != 0.0
    }
}

impl NavGroup<'_, '_> {
    /// Sends this character to `place`, until it's within `within` metres of
    /// it across. Gives `Done` (on its way), `AtGoal` (already there) or
    /// `Failed` (not a character, not a real place, or on a level with a
    /// navigation mesh: it or the place is off the mesh, or there's no way);
    /// then `on_move_done` says how it ended. A new move replaces the one under
    /// way. With a navigation mesh it follows the shortest path across it, round
    /// what's in the way (while the mesh is still being built it waits, and the
    /// move ends `Blocked` if there's no way once it's built); without one it goes
    /// straight there. Unreal: `AAIController::MoveToLocation`.
    pub fn move_to(self, place: Vec3, within: f32) -> MoveResult {
        let me = self.ctx.entity;
        nav::move_to(self.ctx.ecs, me, place, within)
    }

    /// The same toward another object, following it as it moves (its way found
    /// again as it moves on); `Failed` if it's gone, and the move ends `Stopped`
    /// if it goes, `Blocked` if there's no longer a way to it. Unreal:
    /// `AAIController::MoveToActor`.
    pub fn move_to_object(self, goal: Entity, within: f32) -> MoveResult {
        let me = self.ctx.entity;
        nav::move_to_object(self.ctx.ecs, me, goal, within)
    }

    /// Stops the move under way: `on_move_done(Stopped)` comes later this
    /// frame, unless a new move was started by then. Nothing if there's none.
    /// Unreal: `AController::StopMovement`.
    pub fn stop(self) {
        let me = self.ctx.entity;
        nav::stop(self.ctx.ecs, me);
    }

    /// The shortest way from `from` to `to` across the level's navigation mesh,
    /// for any walker of the project's size (`project.ron`'s `navigation`): where it starts on
    /// the mesh, each corner it turns at, and where it ends. Empty if the level has
    /// no mesh (or it's still being built: [`Self::is_building`]), either place is
    /// off it (further than [`nav::DEFAULT_EXTENT`]), or there's no way. Unreal:
    /// `UNavigationSystemV1::FindPathToLocationSynchronously` (its `PathPoints`).
    pub fn find_path(self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        nav::find_path(self.ctx.ecs, from, to)
    }

    /// The nearest place on the level's navigation mesh to `point`, looking as far
    /// as `extent` from it each way (half a box's size, metres; a size of 0 takes
    /// [`nav::DEFAULT_EXTENT`]'s); `None` if there's none there, or no mesh.
    /// Unreal: `UNavigationSystemV1::ProjectPointToNavigation` (its query extent).
    pub fn project_point(self, point: Vec3, extent: Vec3) -> Option<Vec3> {
        nav::project_point(self.ctx.ecs, point, extent)
    }

    /// A random place on the level's navigation mesh that can be walked to from
    /// `origin`, at most `radius` metres from it across; `None` if `origin` is off
    /// the mesh, or there's no mesh. The same places each play. Unreal:
    /// `UNavigationSystemV1::GetRandomReachablePointInRadius`.
    pub fn random_point(self, origin: Vec3, radius: f32) -> Option<Vec3> {
        nav::random_point(self.ctx.ecs, origin, radius)
    }

    /// Whether the level has Navigation Bounds whose mesh isn't built yet: it's
    /// built in the background as play starts, once everything is solid, and as
    /// another level opens; moves asked for meanwhile wait for it. Unreal:
    /// `UNavigationSystemV1::IsNavigationBeingBuilt`.
    pub fn is_building(self) -> bool {
        nav::is_building(self.ctx.ecs)
    }

    /// Sets whether the level's navigation mesh is built round `of` (an object or
    /// a component, and all that's on it), as its level's Affects Navigation
    /// setting does; off for what opens or moves out of the way, as a door. While
    /// playing, a change has the mesh built again in the background (moves wait
    /// for it, as when play starts). False if `of` is gone. Unreal:
    /// `UPrimitiveComponent::SetCanEverAffectNavigation`.
    pub fn set_affects_navigation(self, of: Entity, on: bool) -> bool {
        nav::set_affects_navigation(self.ctx.ecs, of, on)
    }

    /// Whether its own setting has the mesh built round `of` (what it's on may
    /// still leave it out); false if it's gone. Unreal:
    /// `UActorComponent::CanEverAffectNavigation`.
    pub fn affects_navigation(self, of: Entity) -> bool {
        nav::affects_navigation(self.ctx.ecs, of)
    }

    /// Pauses this character's move under way: it stands where it is (not counted
    /// as blocked) until [`Self::resume`], or until [`Self::stop`] or a new move ends
    /// it. For a door to open on its way (`on_move_reached_link`), or anything else
    /// to wait for. False if there's no move under way. Unreal:
    /// `AAIController::PauseMove`.
    pub fn pause(self) -> bool {
        let me = self.ctx.entity;
        nav::pause(self.ctx.ecs, me)
    }

    /// Goes on with the move [`Self::pause`] paused, along the way it had; false if
    /// there's no move under way. Unreal: `AAIController::ResumeMove`.
    pub fn resume(self) -> bool {
        let me = self.ctx.entity;
        nav::resume(self.ctx.ecs, me)
    }

    /// Whether this character's move is under way: `Idle` (none), `Waiting` (for
    /// the level's mesh to be built), `Paused` or `Moving`. Unreal:
    /// `AAIController::GetMoveStatus`.
    pub fn move_status(self) -> MoveStatus {
        nav::move_status(self.ctx.ecs, self.ctx.entity)
    }

    /// Sets whether `of` is a Navigation Link, as its level's setting in
    /// Properties > Collision does: moves that come to it tell their class
    /// (`on_move_reached_link`), as for a door to open. Where it is: the boxes its
    /// meshes fill, as they are at the time. False if `of` is gone. Unreal: a Nav Link
    /// Proxy's smart link made relevant (`SetSmartLinkEnabled`), or a nav area on a
    /// door.
    pub fn set_navigation_link(self, of: Entity, on: bool) -> bool {
        nav::links::set_navigation_link(self.ctx.ecs, of, on)
    }

    /// Whether `of` is a Navigation Link; false if it's gone. Unreal:
    /// `ANavLinkProxy::IsSmartLinkEnabled`.
    pub fn is_navigation_link(self, of: Entity) -> bool {
        nav::links::is_navigation_link(self.ctx.ecs, of)
    }

    /// The Navigation Links the way from `from` to `to` goes through for the
    /// project's walker (`project.ron`'s `navigation`), in the order it comes to them:
    /// along [`Self::find_path`]'s way, or straight on a level without Navigation
    /// Bounds; empty if there's no way, or the mesh is still being built. For a
    /// class asking ahead whether a locked door is in the way. Unreal: the custom
    /// links on a path's points (`FNavPathPoint::CustomNavLinkId`).
    pub fn links_on_path(self, from: Vec3, to: Vec3) -> Vec<Entity> {
        nav::links_on_path(self.ctx.ecs, from, to)
    }
}

impl MovementGroup<'_, '_> {
    /// This character's walking speed, metres per second; 0 if it isn't one.
    /// Unreal: `UCharacterMovementComponent::MaxWalkSpeed`.
    pub fn max_walk_speed(self) -> f32 {
        let me = self.ctx.entity;
        self.max_walk_speed_of(me)
    }

    /// Changes it; nothing if it isn't a character. Below 0 counts as 0.
    /// Unreal: setting `MaxWalkSpeed`.
    pub fn set_max_walk_speed(self, speed: f32) {
        let me = self.ctx.entity;
        self.set_max_walk_speed_of(me, speed);
    }

    /// Another character's walking speed; 0 if it isn't one or is gone. Unreal:
    /// `Other->GetCharacterMovement()->MaxWalkSpeed`.
    pub fn max_walk_speed_of(self, of: Entity) -> f32 {
        self.ctx.get::<Character>(of).map_or(0.0, |c| c.walk_speed)
    }

    /// Changes another character's walking speed; false if it isn't one.
    pub fn set_max_walk_speed_of(self, of: Entity, speed: f32) -> bool {
        let Some(mut character) = self.ctx.get_mut::<Character>(of) else { return false };
        character.walk_speed = if speed.is_nan() { 0.0 } else { speed.max(0.0) };
        true
    }

    /// How fast and which way this character went in its last movement, metres per
    /// second: as far as it got, so walking into a wall it's what it slid along it,
    /// and standing still or before play moves it, zero. Its length is its speed, as
    /// an animation's blend by speed wants. Before collision is ready, and with time
    /// stopped (a time scale of 0), it isn't moved and keeps the last value; held
    /// by a tool (the editor dragging it while playing) or teleported without
    /// keeping its velocity, zero. Zero if it isn't a character. Unreal:
    /// `AActor::GetVelocity` (a character's `UCharacterMovementComponent::Velocity`).
    pub fn velocity(self) -> Vec3 {
        let me = self.ctx.entity;
        self.velocity_of(me)
    }

    /// Another character's; zero if it isn't one or is gone. Unreal:
    /// `Other->GetVelocity()`.
    pub fn velocity_of(self, of: Entity) -> Vec3 {
        self.ctx.get::<CharacterMotion>(of).map_or(Vec3::ZERO, |motion| motion.moved)
    }

    /// The floor this character stands on, as its last movement found it: the object
    /// ([`Hit::object`], the root, as in the Outliner), where its capsule touches it, the
    /// way the floor faces there, its tags and what that part of it is made of
    /// ([`Hit::physics_material`], [`Hit::surface`]: which footstep sound to play; a
    /// character stood on is made of none); `distance` 0. `None` in the air (jumping,
    /// falling), before its first movement (collision isn't ready yet), once what it
    /// stood on is gone, and if it isn't a character. As its velocity, it keeps the last
    /// while time is stopped. Unreal: `UCharacterMovementComponent::CurrentFloor`
    /// (`FFindFloorResult`: `bWalkableFloor` and its `HitResult`, with `PhysMaterial`).
    pub fn floor(self) -> Option<Hit> {
        let me = self.ctx.entity;
        self.floor_of(me)
    }

    /// Another character's floor; `None` if it isn't one or is gone. Unreal:
    /// `Other->GetCharacterMovement()->CurrentFloor`.
    pub fn floor_of(self, of: Entity) -> Option<Hit> {
        let floor = self.ctx.get::<CharacterMotion>(of)?.floor?;
        let world: &World = self.ctx.ecs;
        // What it stood on was removed (or taken out of play) since.
        if world.get_entity(floor.collider).map_or(true, |collider| collider.contains::<Disabled>()) {
            return None;
        }
        let hit = super::looking::hit_on(world, floor.collider, floor.point, floor.normal, 0.0);
        let object_gone = world.get_entity(hit.object).map_or(true, |object| object.contains::<Disabled>());
        (!object_gone).then_some(hit)
    }

    /// Jumps in this frame's movement, as high as its `jump_height`, if it's
    /// standing on something then; asked in the air, nothing happens (the ask
    /// isn't kept until it lands). Nothing if it isn't a character. Unreal:
    /// `ACharacter::Jump` (with `JumpMaxHoldTime` 0, `JumpMaxCount` 1).
    pub fn jump(self) {
        let me = self.ctx.entity;
        if self.ctx.get::<Character>(me).is_some() {
            if let Some(mut pawn) = self.ctx.get_mut::<Pawn>(me) {
                pawn.jump = true;
            }
        }
    }

    /// Takes back a jump asked for this frame that hasn't happened yet. As the
    /// jump doesn't get higher for holding it, that's all it does. Unreal:
    /// `ACharacter::StopJumping`.
    pub fn stop_jumping(self) {
        let me = self.ctx.entity;
        if let Some(mut pawn) = self.ctx.get_mut::<Pawn>(me) {
            pawn.jump = false;
        }
    }

    /// Whether this character turns to face the way it walks; otherwise it
    /// faces the way its controller looks ([`MotionGroup::control_rotation`]'s
    /// yaw). On for characters, off for the player as it starts. False if it
    /// isn't a character. Unreal: `UCharacterMovementComponent::bOrientRotationToMovement`
    /// (and `APawn::bUseControllerRotationYaw` when off).
    pub fn orient_to_movement(self) -> bool {
        let me = self.ctx.entity;
        self.ctx.get::<Character>(me).is_some_and(|c| c.face_movement)
    }

    /// Changes it, from this frame's movement; it turns at its `turn_speed`.
    /// Nothing if it isn't a character. Unreal: setting `bOrientRotationToMovement`.
    pub fn set_orient_to_movement(self, on: bool) {
        let me = self.ctx.entity;
        if let Some(mut character) = self.ctx.get_mut::<Character>(me) {
            character.face_movement = on;
        }
    }
}

impl SettingsGroup<'_, '_> {
    fn chosen(&self) -> settings::ScreenSettings {
        self.ctx.ecs.get_resource::<UserSettings>().map(|s| s.chosen().clone()).unwrap_or_default()
    }

    fn choose(self, change: impl FnOnce(&mut settings::ScreenSettings)) {
        self.ctx.ecs.get_resource_or_init::<UserSettings>().choose(change);
    }

    /// Chooses the screen's size in pixels: a window's inside, or the monitor's
    /// mode in full screen (borderless always uses the monitor's own). Kept to
    /// 64 to 16384 each way. Used once applied. Unreal:
    /// `UGameUserSettings::SetScreenResolution`.
    pub fn set_screen_resolution(self, size: UVec2) {
        self.choose(|s| s.resolution = size);
    }

    /// The chosen screen size, maybe not applied yet. Unreal: `GetScreenResolution`.
    pub fn screen_resolution(self) -> UVec2 {
        self.chosen().resolution
    }

    /// The main monitor's own resolution in pixels; zero if there's no screen.
    /// Unreal: `UGameUserSettings::GetDesktopResolution`.
    pub fn desktop_resolution(self) -> UVec2 {
        settings::desktop_resolution(self.ctx.ecs)
    }

    /// The sizes the main monitor can be switched to for full screen, smallest
    /// first, none under 640 x 480. Unreal:
    /// `UKismetSystemLibrary::GetSupportedFullscreenResolutions`.
    pub fn supported_resolutions(self) -> Vec<UVec2> {
        settings::supported_resolutions(self.ctx.ecs)
    }

    /// Chooses a window, borderless or full screen. Unreal: `SetFullscreenMode`.
    pub fn set_window_mode(self, mode: WindowMode) {
        self.choose(|s| s.window_mode = mode);
    }

    /// Unreal: `GetFullscreenMode`.
    pub fn window_mode(self) -> WindowMode {
        self.chosen().window_mode
    }

    /// Chooses the most frames a second; 0 for no limit. Unreal: `SetFrameRateLimit`.
    pub fn set_frame_rate_limit(self, fps: f32) {
        self.choose(|s| s.frame_rate_limit = fps);
    }

    /// Unreal: `GetFrameRateLimit`.
    pub fn frame_rate_limit(self) -> f32 {
        self.chosen().frame_rate_limit
    }

    /// Chooses to wait for the screen between frames (no tearing). Unreal:
    /// `SetVSyncEnabled`.
    pub fn set_vsync_enabled(self, on: bool) {
        self.choose(|s| s.vsync = on);
    }

    /// Unreal: `IsVSyncEnabled`.
    pub fn vsync_enabled(self) -> bool {
        self.chosen().vsync
    }

    /// Chooses the 3D picture's size as a share of the screen's, 0.1 to 1: less
    /// gives the PS2's big sharp pixels. Unreal: `SetResolutionScaleNormalized`
    /// (screen percentage / 100).
    pub fn set_render_scale(self, scale: f32) {
        self.choose(|s| s.render_scale = scale);
    }

    /// Unreal: `GetResolutionScaleNormalized`.
    pub fn render_scale(self) -> f32 {
        self.chosen().render_scale
    }

    /// Chooses whether light brighter than the screen can show is fitted in
    /// (with the levels' exposure and tone curve) or cut off, when lit per
    /// pixel. Unreal: the Tonemapper show flag, as `r.Tonemapper.Quality`.
    pub fn set_tone_mapping_enabled(self, on: bool) {
        self.choose(|s| s.tone_mapping = on);
    }

    /// Whether tone mapping is chosen.
    pub fn tone_mapping_enabled(self) -> bool {
        self.chosen().tone_mapping
    }

    /// Chooses how the glow around bright things is drawn when lit per pixel:
    /// off, or the bigger the picture it's blurred in, the smoother and the
    /// costlier. Unreal: `UGameUserSettings::SetPostProcessingQuality`
    /// (`r.BloomQuality`).
    pub fn set_bloom_quality(self, quality: EffectQuality) {
        self.choose(|s| s.bloom_quality = quality);
    }

    /// The chosen bloom quality. Unreal: `GetPostProcessingQuality`.
    pub fn bloom_quality(self) -> EffectQuality {
        self.chosen().bloom_quality
    }

    /// Chooses how the darkening of corners and of places where things touch
    /// (ambient occlusion) is drawn when lit per pixel: off, or the more it
    /// looks around each pixel, the finer and the costlier. Unreal:
    /// `UGameUserSettings::SetPostProcessingQuality`
    /// (`r.AmbientOcclusionLevels`).
    pub fn set_ambient_occlusion_quality(self, quality: EffectQuality) {
        self.choose(|s| s.ambient_occlusion_quality = quality);
    }

    /// The chosen ambient occlusion quality. Unreal:
    /// `GetPostProcessingQuality`.
    pub fn ambient_occlusion_quality(self) -> EffectQuality {
        self.chosen().ambient_occlusion_quality
    }

    /// Chooses how volumetric fog (air that light shows up in: shafts, cones,
    /// glows) is worked out when lit per pixel: off, or the finer the costlier.
    /// Only levels that have some show it ([`PictureSetting::VolumetricFog`]).
    /// Unreal: `UGameUserSettings::SetShadowQuality` (its group has `r.VolumetricFog`).
    pub fn set_volumetric_fog_quality(self, quality: EffectQuality) {
        self.choose(|s| s.volumetric_fog_quality = quality);
    }

    /// The chosen volumetric fog quality. Unreal: `GetShadowQuality`.
    pub fn volumetric_fog_quality(self) -> EffectQuality {
        self.chosen().volumetric_fog_quality
    }

    /// Chooses how finely materials are drawn, in either lighting method: what their By
    /// Quality blocks choose by, so Low can leave out what costs (a reflection, a second
    /// texture). Unreal: `UGameUserSettings::SetShadingQuality` (`r.MaterialQualityLevel`).
    pub fn set_material_quality(self, quality: MaterialQuality) {
        self.choose(|s| s.material_quality = quality);
    }

    /// The chosen material quality. Unreal: `GetShadingQuality`.
    pub fn material_quality(self) -> MaterialQuality {
        self.chosen().material_quality
    }

    /// Chooses the volume of every sound, 0 to 1, on top of each group's: a
    /// players' options menu's main slider. Heard once applied, saved for the
    /// player. Unreal: a game's overall volume setting pushed to its master Sound
    /// Class (Lyra: `SetOverallVolume`); Unity: `AudioListener.volume`.
    pub fn set_master_volume(self, volume: f32) {
        self.ctx.ecs.get_resource_or_init::<UserSettings>().choose_volumes(|v| v.master = volume);
    }

    /// The chosen volume of every sound, maybe not applied yet; 1 unless chosen.
    pub fn master_volume(self) -> f32 {
        self.ctx.ecs.get_resource::<UserSettings>().map_or(1.0, |s| s.chosen_volumes().master)
    }

    /// Chooses the volume of the sound group `group` (by its name in Project
    /// Settings > Sound; empty: the Default Group), 0 to 1, on top of its own
    /// volume and what game code fades it to with `sound.set_group_volume`: a
    /// players' options menu's music slider. Heard once applied, saved for the
    /// player. Unreal: a game's volume setting pushed to a Sound Class
    /// (`UGameplayStatics::SetSoundMixClassOverride`, Lyra's `SetMusicVolume`);
    /// Unity: `AudioMixer.SetFloat` on an exposed volume.
    pub fn set_sound_group_volume(self, group: &str, volume: f32) {
        let name = self.ctx.sound_group_name(group);
        self.ctx.ecs.get_resource_or_init::<UserSettings>().choose_volumes(|v| v.set_group(&name, volume));
    }

    /// The chosen volume of the sound group `group`, maybe not applied yet; 1
    /// unless chosen.
    pub fn sound_group_volume(self, group: &str) -> f32 {
        let name = self.ctx.sound_group_name(group);
        self.ctx.ecs.get_resource::<UserSettings>().map_or(1.0, |s| s.chosen_volumes().group(&name))
    }

    /// Keeps a number of the game's for the player, by a name of its own
    /// ("mouse_speed"; capitals count, an empty one is none): kept for later runs
    /// once saved ([`SettingsGroup::save`] or `apply`), apart from saved games.
    /// What isn't a number (NaN, infinite) is left out. Unreal: a `float` config
    /// property of a `UGameUserSettings` subclass, then `SaveConfig`; Unity:
    /// `PlayerPrefs.SetFloat`.
    pub fn set_number(self, name: &str, value: f32) {
        self.ctx.ecs.get_resource_or_init::<UserSettings>().values_mut().set_number(name, value);
    }

    /// The number kept as `name`, or `default` if none is. Unity:
    /// `PlayerPrefs.GetFloat(key, defaultValue)`.
    pub fn number(self, name: &str, default: f32) -> f32 {
        self.ctx.ecs.get_resource::<UserSettings>().and_then(|s| s.values().number(name)).unwrap_or(default)
    }

    /// Keeps a flag of the game's for the player, on or off, by name as a number
    /// is ("invert_mouse"). Unreal: a `bool` config property, then `SaveConfig`;
    /// Unity: `PlayerPrefs.SetInt` with 0 or 1.
    pub fn set_flag(self, name: &str, on: bool) {
        self.ctx.ecs.get_resource_or_init::<UserSettings>().values_mut().set_flag(name, on);
    }

    /// The flag kept as `name`, or `default` if none is.
    pub fn flag(self, name: &str, default: bool) -> bool {
        self.ctx.ecs.get_resource::<UserSettings>().and_then(|s| s.values().flag(name)).unwrap_or(default)
    }

    /// Keeps a text of the game's for the player, by name as a number is (a
    /// language, a name typed in); "" is kept as empty. Unreal: an `FString`
    /// config property, then `SaveConfig`; Unity: `PlayerPrefs.SetString`.
    pub fn set_text(self, name: &str, value: &str) {
        self.ctx.ecs.get_resource_or_init::<UserSettings>().values_mut().set_text(name, value);
    }

    /// The text kept as `name`, or `default` if none is. Unity:
    /// `PlayerPrefs.GetString(key, defaultValue)`.
    pub fn text(self, name: &str, default: &str) -> String {
        let kept = self.ctx.ecs.get_resource::<UserSettings>().and_then(|s| s.values().text(name).map(str::to_owned));
        kept.unwrap_or_else(|| default.to_owned())
    }

    /// Puts what's chosen (the screen's and the volumes) in use and saves it in
    /// the player's files, the game's values too. Unreal: `ApplySettings`.
    pub fn apply(self) {
        self.ctx.ecs.get_resource_or_init::<UserSettings>().apply();
    }

    /// Saves what's chosen and the game's values in the player's files without
    /// using it yet; false if they couldn't be written (or there are none, as in
    /// the editor's Play). Unreal: `SaveSettings`, `SaveConfig`.
    pub fn save(self) -> bool {
        self.ctx.ecs.get_resource::<UserSettings>().is_some_and(UserSettings::save)
    }

    /// Chooses the project's screen settings and full volumes again (then
    /// apply); the game's values stay, for it to set back. Unreal: `SetToDefaults`.
    pub fn reset_to_defaults(self) {
        self.ctx.ecs.get_resource_or_init::<UserSettings>().reset_to_defaults();
    }
}
