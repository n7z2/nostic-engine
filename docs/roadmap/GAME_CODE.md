# Game code

Goal: writing a game in C++ or Rust feels like Unity's `MonoBehaviour` or Unreal's
`AActor`. A class gets a short, well named function for everything a horror game
needs, so you spend your time on ideas, not on Bevy queries. Each function also
gets a line in [CODING.md](../CODING.md) with the Unity and Unreal name next to it.

Every function sits in the group of the system it belongs to (rule 16): a member
of the C++ class (`tags.has`), `ctx.tags().has` in Rust. The `ctx.` names in the
lines below describe the job, not the final name (rule 16). Every function gets its
C++ version in the same commit (rule 11, [CPP.md](CPP.md)).

Every function here is general (rule 13): it isn't made for one mechanic, and a game
without that mechanic would still use it. Mechanics (picking up, inventory, what E
does, notes) are written by the game from these, never added to the engine.

## 1. Finding and changing objects
- [x] `find("Name")`, `player()`, `get` / `get_mut`, `spawn(&data)`, `destroy(e)`
- [x] Tags, like Unreal's actor tags: any number per object (`Pickup`, `Door`,
      `Readable`, `Enemy`), added in Details and saved in the level. Dotted names
      allowed (`Item.Key.Red`) and matched by their start, like Gameplay Tags.
      `ctx.has_tag(e, "Pickup")`, `ctx.tags_of(e)`, `ctx.find_tagged("Candle")`,
      `ctx.find_all_tagged("Candle")`; in C++ too (`has_tag`, `tag_count` and
      `tag_of(e, i)` to list them) (now `tags.has`, `tags.all`, `tags.count` / `at`,
      `world.first_with_tag`, `world.all_with_tag`: 10). *Wanted for choosing what
      E does by the tag of what the player looks at (see 3)*
- [x] `spawn_prefab("Characters/Rat", at)`, like `Instantiate` / `SpawnActor`,
      with the prefab chosen in Details, not written in code (now
      `world.spawn_prefab(path, at)` and `AssetKind::Prefab`: item 26 part 1)
- [x] `set_solid(e, bool)`; `add_tag`, `remove_tag` while playing (now
      `physics.set_collision_enabled`, `tags.add`, `tags.remove`: 10)
- [ ] `destroy_after(e, seconds)`
- [x] `set_visible(e, bool)` (now `rendering.set_visible`: item 35 part 1)
- [x] Parent and child: `attach(child, to)`, `detach(child)` (Unreal `AttachToActor`), also
      to a bone (now `transform.attach_to`: item 35 part 1)
- [ ] `class_of::<Door>(e)` to call another class's functions directly (`GetComponent<Door>()`)
## 2. Time
- [x] `dt()`, `time()`, `after(seconds, "event")` (now `world.delta_seconds`,
      `world.time_seconds`, `timers.after`: 10)
- [x] Timers you can stop, repeating: `timers.after(seconds, fn)` /
      `timers.every(seconds, fn)` give a `TimerHandle`, `timers.cancel(handle)`,
      `is_active`, `remaining` (10, part 4)
- [x] Sequences without callbacks, like coroutines or Unreal's Delay node:
      `ctx.wait(1.0).then("lights_off").wait(0.5).then("scream")` (now
      routines: `routines.start(Routine::new().then(..).wait(0.5)..)`, item 26 part 2)
- [ ] Tick order: tick groups and prerequisites, so one actor can tick after
      another (Unreal: `FActorTickFunction::TickGroup`,
      `AActor::AddTickPrerequisiteActor`). Until then, a class that ticks before
      the player (Hands' aim and prompt) sees the view turned by the mouse one
      frame late (found in item 18 part 3's review)
- [x] Pause: `world.set_paused(true)`, `world.is_paused()`, a class's
      `ticks_when_paused` (roadmap item 34 part 1)
- [x] Slow motion: `ctx.set_time_scale(0.3)` (now `world.set_time_scale`, Level Settings >
      World > Time scale, item 38 part 2a)
- [ ] Tweens: `ctx.move_to(e, point, seconds, Ease::InOut)`, `rotate_to`, `fade_light`
## 3. Physics
- [x] `can_see(e)`, `seen_by_player()` (now `sight.has_line_to`, `rendering.was_drawn`: 10)
- [x] Ray casts: `ctx.ray(from, direction, max)` gives what it hits, where, its normal
      and distance (`Physics.Raycast`, `LineTraceByChannel`); objects to ignore; in C++
      as a flat `NosHit` struct (now `physics.cast_ray(start, end, ignore)`: 10)
- [x] The player's look: `ctx.look_ray(max)`, `ctx.view_transform()`; the same ray from the eyes that E uses
      now, giving the object hit (its root, not a collider), where, and its tags
      (now `camera.view_point()` and `physics.cast_ray` along it: 10)
- [x] Using things by tag, in game code only (rule 13): the engine's own E →
      `interact`, `Actor::interact` / `prompt` and the built-in prompt and crosshair
      go. The Apartment's C++ class on the Player does it: what it looks at
      (a ray along the view) and its tags decide what E does (`Door`: sends it "use";
      `Pickup`: held in front of the view, following it, until E again puts it
      down), and a screen widget shows the prompt and crosshair. Engine functions
      this needs: `look_ray`, `view_transform()` (where the player's view is and
      faces, like `Camera.main.transform`), `set_solid(e, bool)` (now
      `physics.cast_ray`, `camera.view_point()`, `physics.set_collision_enabled`: 10)
- [x] `overlap_box(center, half_size, rotation, ignore)`: the solid objects in a box
      (`BoxOverlapActors`, `Physics.OverlapBox`); `bounds_of(e)` (`GetActorBounds`)
      (now `physics.overlap_box`, `transform.bounds_of`: 10).
      The Apartment's Hands only puts things down where there's room; its doors wait
      for whoever is in their way
- [x] Attaching: `view()`, `attach(child, parent, offset)`, `detach(child)`
      (`AttachToActor`, `transform.SetParent`); what's held follows the view the same frame
      (now `camera.object()`, `transform.attach`, `transform.detach`: 10)
- [ ] `overlap_sphere(at, radius)`, `overlap_capsule` (`SphereOverlapActors`)
- [x] Collision volumes (Next up 15): box, sphere and capsule volumes on any
      object (`CollisionVolume`, one per object), set in Details > Collision Volume
      or with `physics.set_volume(of, volume)` / `physics.remove_volume(of)`, that
      block nothing; the class gets `on_overlap_begin(other)` /
      `on_overlap_end(other)` (also when something in it is removed or the volume
      goes), and `physics.overlapping()`, `overlapping_of(e)`,
      `is_overlapping(other)` say what's inside (Unreal's Box, Sphere and Capsule
      Collision components, `NotifyActorBeginOverlap`, `GetOverlappingActors`,
      `IsOverlappingActor`; Unity's trigger colliders). Which objects count chosen
      per volume: `OverlapAll` or `OverlapOnlyPawn`, and a tag; Static objects (the
      level's walls and floors) never count, as Unreal's static meshes with
      Generate Overlap Events off (per object, and channels: item 30, [Object
      settings](OBJECTS.md) 2). Only while playing,
      forgotten on Stop. The Apartment's `EventZone` (a volume set in Details,
      `on_overlap_begin`) and doors (a volume each gives itself where it sweeps,
      `physics.overlapping()`) use them
- [x] Forces: `add_force`, `add_impulse`, `set_velocity` on props (`AddForce`):
      item 26 part 3
- [x] Callbacks for solid things: `on_hit(other, point, normal, impulse)`
      (`OnCollisionEnter`, `NotifyHit`): item 26 part 4
- [x] Roadmap item 26 in parts (prefabs, sequences, forces, hits; each in Rust,
      the C API and C++ with a test across the border):
      - [x] Part 1, prefabs from code: `world.spawn_prefab(path, at)` (Unreal
        `UWorld::SpawnActor` with a Blueprint class, Unity `Instantiate`), the
        prefab's objects moved, turned and scaled with `at`, given back first
        (main) one first, gone on Stop; a class field of `AssetKind::Prefab`
        picks the file in Details. C `world_spawn_prefab`, `NOS_ASSET_PREFAB`,
        `NOS_API_VERSION` 32. The Apartment's `EventZone` can add a prefab
        (`prefab`, `prefab_at`), none set in the level yet
      - [x] Part 2, sequences, named routines (a sequence is the Timeline's
        asset): `routines.start(Routine)` with steps `wait(seconds)`,
        `then(fn)`, `wait_until(fn)`, `wait_for_event(name)`, giving a
        `RoutineHandle`; `routines.cancel`, `cancel_all`, `is_active` (Unreal's
        latent `Delay` / `FLatentActionManager`, Unity's coroutines). A wait is
        a timer of the actor; gone on Stop and with the actor. C
        `routines_*`, `NosRoutineStep`, the class's `on_routine_step`,
        `NOS_API_VERSION` 34. The Apartment's `EventZone` waits its delay with one
      - [x] Part 3, forces: `physics.add_force` / `add_force_at` (newtons, this
        frame, as an impulse of force × frame time so it's the same at any
        frame rate), `add_impulse` / `add_impulse_at` (newton-seconds, once),
        `add_torque`, `set_velocity` / `velocity`, `is_simulating`, with
        `accel_change` / `velocity_change` (`UPrimitiveComponent::AddForce` /
        `AddImpulse` / `AddTorqueInRadians` / `SetPhysicsLinearVelocity`,
        Unity's `ForceMode`s). Only on objects with Simulate physics (others:
        false and a warning once); impulses and velocity given before the body
        is made wait for it. C `physics_add_force` ..., `NOS_API_VERSION` 35.
        The Apartment's `EventZone` throws a thing at the player (`push`,
        `push_speed`), no zone in the level uses it yet
      - [x] Part 4, hit callbacks: `on_hit(other, point, normal, impulse)` for
        solid things touching (`UPrimitiveComponent::OnComponentHit`,
        `AActor::NotifyHit`, Unity `OnCollisionEnter`): once per contact, both
        told, `impulse` in N·s from the speed they met at, 0 for a character's
        own walking (from its movement's sweeps: walls, landing, bumping);
        level walls as `other`. C class table `on_hit`, `NOS_API_VERSION` 36.
        Hit sounds now from real contacts (no false hit on `set_velocity`,
        `velocity_change`, spawn-and-kick); a sleeping body wakes when pushed
        (tested). No per-object switch yet ([Object settings](OBJECTS.md) 2);
        nothing in the Apartment uses `on_hit` yet
## 4. Input
- [x] `key_pressed(key)`, `key_just_pressed(key)`
- [x] Actions instead of keys (Next up 18 part 1): input actions bound to keys and
      mouse buttons in mapping contexts, made from code while playing and changeable
      then: `input.bind_key(context, action, key, value)`, `unbind_key`,
      `unbind_action` (Unreal `UInputMappingContext::MapKey` with Negate / Swizzle /
      Scalar modifiers as `value`, `UnmapKey`, `UnmapAllKeysFromAction`);
      `input.add_context(context, priority, ignore_held_keys)`, `remove_context`, `has_context`
      (`AddMappingContext`, `RemoveMappingContext`, `HasMappingContext`; a key bound
      in a context that's on isn't a lower one's, Consume Input); `input.action_value`
      (a `Vec3`, the held keys' values added up; `GetActionValue`),
      `is_action_down`, `action_started`, `action_completed` (`ETriggerEvent`
      Triggered, Started, Completed), `input.keys_for_action`
      (`QueryKeysMappedToAction`). Worked out as each frame starts (engine module
      `input_actions`); none while a text box has the keys or in `Widgets`, held
      ones going up then; forgotten on Stop. In Rust, the C API (`NOS_API_VERSION`
      18) and C++. The Apartment's Hands (E as "Use", its prompt showing the key
      bound now), ScreenOptions (Tab, F10, F11) and RoomSwitch (1 to 9) read actions.
      A key held as its binding begins to count (bound, its context on or off, taken
      from or given back to another context) waits to be pressed again, as Unreal's
      `bIgnoreAllPressedKeysUntilRelease` (an option of `add_context`, on unless
      told). Where it differs from Unreal: the keys' values add up (Unreal's
      default for several keys of one action takes the biggest); W and S together
      give zero, which isn't down; contexts of equal priority share a key; a key
      without a name of ours (the number pad's) gets Bevy's name from
      `InputKey::name`, which `from_name` doesn't read back
- [x] Movement keys as the game's actions (Next up 18 part 2): the engine reads
      no WASD, Shift, Space or V. New general functions, in Rust, the C API
      (`NOS_API_VERSION` 19) and C++: `motion.control_rotation()` (where a pawn
      looks, Unreal `APawn::GetControlRotation`), `movement.jump()` /
      `stop_jumping()` (`ACharacter::Jump` / `StopJumping`, no hold time),
      `movement.orient_to_movement()` / `set_orient_to_movement(on)`
      (`bOrientRotationToMovement`; off, it faces where it looks, as
      `bUseControllerRotationYaw`), `camera.arm_length()` / `set_arm_length(metres)`
      (the player's view on an arm from the eyes, `USpringArmComponent::TargetArmLength`
      with its collision pull-in; 0 is first person). Running is
      `movement.set_max_walk_speed`: `Pawn::run` and `Character::run_speed` are
      gone, as Unreal has only `MaxWalkSpeed`. The engine's `player_input`,
      `ViewMode` and V are removed; `PlayerController` has `arm_length` (0 as play
      starts) and the player starts facing where it looks. The Apartment's
      `PlayerCharacter` (C++, on the Player) binds "Move" (W S D A), "Run"
      (Shift), "Jump" (Space) and "SwitchView" (V) in its context "Player", keys
      and speeds as fields; Hands moved to an Empty object of its own ("Hands"),
      as an object has one class. Where it differs from Unreal: the player's
      `PlayerController` is a component on the pawn, not an actor of its own;
      the spring arm is the player's view's, not a component the game adds
- [x] Next up 18, the rest, in parts:
      - [x] Part 3: mouse look as the game's: the mouse's movement as keys of
        `bind_key` (`MouseAxis` `X`, `Y`, `XY`, by name `"MouseX"`, `"MouseY"`,
        `"MouseXY"`; Unreal's `Mouse X`, `Mouse Y`, `Mouse XY 2D-Axis`): pixels this
        frame, up and right +, times the binding's value (`XY` each component;
        Unreal's Scalar / Negate), zero while the mouse isn't the game's (freed,
        `GameAndWidgets`, `Widgets`, typing). New general functions in Rust, the C
        API (`NOS_API_VERSION` 20) and C++: `motion.add_yaw_input` /
        `add_pitch_input` (radians, right and up +; Unreal
        `APawn::AddControllerYawInput` / `PitchInput`, in degrees there) and
        `camera.set_view_pitch_limits` / `view_pitch_min` / `view_pitch_max`
        (`APlayerCameraManager::ViewPitchMin` / `Max`, -89.9° to 89.9° unless set,
        on `PlayerController`). The engine's `player_look` and
        `PlayerController::mouse_sensitivity` removed. The Apartment's
        `PlayerCharacter` binds "Look" to `look_key` ("MouseXY") with
        `look_sensitivity` (0.0025 radians a pixel, as before) and `invert_look`
        as the value, and `pitch_min` / `pitch_max` (±1.45, as before). Where it
        differs from Unreal: radians, not degrees; the yaw and pitch are put on the
        pawn at once, not gathered for the controller's next update; any pawn can
        turn, not only a player-controlled one. Mouse wheel and gamepad sticks as
        axes are left for "Gamepads" below
      - [x] Part 4: the flashlight as an Apartment class: the engine's
        `flashlight` module, its `Flashlight` component and F removed. New general
        functions in Rust, the C API (`NOS_API_VERSION` 21) and C++, a `light`
        group: `light.add_spot_light(of)` (a spot light drawn per pixel on any
        object until Stop, one drawn at a time; Unreal `AddComponentByClass` with a
        `USpotLightComponent`), `set_visible` / `is_visible` (`SetVisibility`),
        `set_intensity` / `intensity` (`SetIntensity`; a flickering light flickers
        around it), `set_colour` / `colour` (`SetLightColor`), `set_range` / `range`
        (`SetAttenuationRadius`), `set_cone_angle` / `cone_angle`
        (`SetOuterConeAngle`), on added and placed lights alike, put back on Stop;
        `transform.set_attach_lag(child, location_speed, rotation_speed)`
        (`USpringArmComponent::CameraLagSpeed` / `CameraRotationLagSpeed`), worked
        out after the player's view has moved, so nothing attached to the view
        aims a frame late; and `camera.arm_object()`, the root of the view's arm
        at the eyes, turned where the player looks, in first and third person
        (attaching to Unreal's `USpringArmComponent` itself rather than its
        socket). The arm's pull-in ray now sees walls shown but out of view too
        (it used to let go of a wall behind the pulled-in view every other
        frame); hidden meshes still don't count. The
        Apartment's `Flashlight` (C++, on an Empty "Flashlight" next to the
        Player) binds F as "Flashlight" in its context "Flashlight", gives its
        object the old beam (fields: 1.8, warm white, 14 m, 24°), attaches it to
        `camera.arm_object()` 0.2 m right and 0.25 m below the eyes, turning
        after the view at `follow_speed` 14 as before, off as play starts
        (`starts_on`); in third person it shines from the eyes whether or not a
        wall pulls the view in. Where it differs from Unreal: the light is on the
        object, not a component of its own (an object has one of each)
      - [x] Part 5: the engine's own Esc / click for the mouse in `InputMode::Game`
        moved to the game's bindings; rebinding keys in the Apartment's options
        menu (`keys_for_action`, `unbind_key`, `bind_key`). The engine reads no
        key or click for the mouse any more. New general functions in Rust, the C
        API (`NOS_API_VERSION` 22) and C++: `input.set_mouse_captured` /
        `is_mouse_captured` (Unreal `FViewport::CaptureMouse` / `HasMouseCapture`,
        Unity `Cursor.lockState`; only in `InputMode::Game`, the other modes
        always free it), `input.keys_just_pressed` (the keys and mouse buttons
        that went down this frame, also in `Widgets`, none while typing; Unreal
        a focused widget's `NativeOnKeyDown` / `UInputKeySelector`,
        `BindKey(EKeys::AnyKey)`) and `input.binding_value(context, action, key)`
        (the value a key was bound with, to rebind one of "Move"'s four keys
        keeping its value; the modifiers of Unreal's
        `FEnhancedActionKeyMapping`). In the editor's Play, as Unreal's PIE, the
        editor's keys come first: Esc stops Play and the game never sees it,
        Shift+F1 frees the mouse (the game's input mode left alone) and a click
        in the viewport takes it back, a click on the editor's panels while it's
        free isn't the game's ([EDITOR.md](EDITOR.md)). The Apartment's
        `PlayerCharacter` binds "FreeMouse" (Escape) and "TakeMouse" (the left
        button) as fields; `ScreenOptions` has CONTROLS beside its options, the
        lines in a field `controls` ("FORWARD:Player:Move:0 1 0, ..."): click one,
        press a key, and it's bound instead with the old key's value; any key,
        by its name (keys without a short name of ours, Delete, Comma,
        Numpad1, F13, by Bevy's `KeyCode` name, which `InputKey::from_name`,
        `key_code` and so C++'s `bind_key` / `is_down` now read back); a mouse
        button by clicking outside the menu. Escape cancels, and so does a
        left click on the menu (BACK, another line, the waiting line again),
        told by a new general `widgets.is_hovered(element)` (Unreal
        `UWidget::IsHovered`, C API 22); in the editor's Play Esc is the
        editor's Stop, so there a click cancels. The key pressed doesn't also do its
        action (read in `Widgets`, and held as the menu closes it waits to be
        pressed again); `start_rebinding` opens it waiting for one line's key.
        Not saved between runs: the engine's saved settings
        (`UserSettings`) are the screen's only, so keeping keys waits for
        "Settings for players" (8). Where it differs from Unreal: no conflict
        check (a key can end up on two actions, as Enhanced Input allows)
- [ ] Chorded actions and other triggers (hold, tap, a key with Alt held; Unreal's
      Chorded Action, Hold, Tap triggers); the actions and their keys edited in
      Project Settings ([EDITOR.md](EDITOR.md) 10)
- [ ] Gamepads: buttons, sticks, rumble
- [ ] Widgets that take keys: a widget gets keyboard focus and is told of keys
      pressed on it (Unreal `UWidget::SetUserFocus`, `SetKeyboardFocus`,
      `UUserWidget::NativeOnKeyDown`), so a menu open in `InputMode::Widgets` (where
      the game reads no keys) can close on Esc, and buttons can be chosen with keys
      and a gamepad
- [ ] Mouse: `ctx.look_delta()`, holding the cursor free for puzzles (the cursor
      freed for widgets is done: `input.set_mode` with `InputMode::Game`,
      `GameAndWidgets`, `Widgets`, `input.set_mouse_cursor_visible`,
      `input.release_held_keys`, item 16 part 4b-2)
## 5. Player and camera
- [x] Game mode as Unreal's: a class per level (chosen in World Settings) that holds
      the rules, which class is the player and which shows the HUD (item 38 part 2b:
      Level Settings > Game, `world.game_rules`, `world.hud`, C API 60)
- [ ] `ctx.freeze_player(bool)`, `ctx.teleport(e, at)`
- [ ] The view arm traces collision (Unreal's spring arm `ProbeChannel`) instead of
      the meshes drawn, so objects without collision and meshes attached in front of
      the camera don't pull it in (now it pulls in on any mesh shown)
- [ ] Camera: `shake(strength, seconds)`, `look_at(e, seconds)`, `set_fov`,
      switching to a placed camera and back (`SetViewTargetWithBlend`)
- [ ] Screen: `fade_out(seconds)`, `fade_in`, `flash(colour)`
## 6. Things on screen
Messages, subtitles, notes and menus are made by the game from widgets (rule 13);
the engine only adds what widgets lack. Widgets are made from code ([Widgets](UI.md),
roadmap item 16).
- [x] `show_widget`, `hide_widget`, `set_text` (also on widgets placed in the level);
      removed with widget files in roadmap item 16 part 5
- [x] Widgets built from code: elements made, changed and taken away while playing
      ([Widgets](UI.md) 1 to 4, roadmap item 16)
- [x] Widgets that give back what was clicked, for menus made by the game
      (`widgets.on_clicked`, `on_value_changed`... roadmap item 16)
- [ ] Game: "It's locked." text, subtitles with who speaks, notes closed with E,
      written in the Apartment
## 7. Sound, light, animation
- [x] `play_sound`, `start_sound`, `stop_sound`
- [ ] `play_sound_at(sound, point)`, music: `play_music(file, fade)`, `stop_music`
- [ ] Lights: `flicker(e, seconds)`, fades (on, off, colour and intensity from code are done:
      the `light` group, Next up 18 part 4)
- [ ] Animation: `play_animation(e, "Open")`, `on_animation_end`, blending
      (`Animator.Play`, `PlayAnimMontage`)
## 8. Game state and saving
- [ ] A `Game` class, one per game, that lives across levels (Unreal `GameMode` and
      `GameInstance`): score, rules, what happens when the player dies
- [ ] Story flags and numbers: `ctx.flag("saw_ghost")`, `ctx.set_flag(...)`, `ctx.count(...)`
- [ ] Saving: fields marked `#[save]` are written to the save file (`SaveGame`, `PlayerPrefs`)
- [ ] `ctx.load_level("Basement")`, keeping flags and inventory (`LoadScene`, `OpenLevel`); and the project's start level read from game code, e.g. for a menu's New Game (Unreal `GetDefault<UGameMapsSettings>()->GetGameDefaultMap()`), in Rust and C++
- [ ] Settings for players: volume, brightness, keys, stored apart from saves
      (the keys rebound in the Apartment's CONTROLS, item 18 part 5, are kept
      only until the game quits: save them here, through
      `input.keys_for_action` / `binding_value`, and bind them again as play starts,
      after the project file's keys (item 22 part 2a), looked up by context and
      action; a saved key whose context or action is gone is dropped and logged, as
      Unreal's `UEnhancedInputUserSettings` key profiles)
## 9. Tools for writing code
- [ ] `ctx.draw_line`, `draw_sphere`, `log` shown in the editor while playing
      (`Debug.DrawLine`, `DrawDebugSphere`)
- [ ] `on_draw_editor()`: a class draws its own lines in the editor (`OnDrawGizmos`)
- [ ] A construction event that also runs while editing (Unreal
      `AActor::OnConstruction`, `UUserWidget::NativePreConstruct`; Unity
      `[ExecuteInEditMode]` / `OnValidate`): a class builds what it shows from its
      fields, so widgets made from code (a keypad, a notice, a camera's overlay)
      show in the editor without Play and change as Details do
- [ ] Buttons in Details from code: `#[button] fn test_scare()` (`[ContextMenu]`,
      `CallInEditor`)
- [ ] Console while playing (\` key): run events, set flags, teleport, god mode
- [ ] Faster turnaround: rebuild only the game crate and reload it, keeping the level
- [ ] A template game crate and one example game in `examples/`, using most of this

## Roadmap item 35 in parts
Four parts, each reviewed by itself. Attaching in the editor (Properties, and by
dragging in the Scene list) isn't among them: it's a setting of the level's objects, in
[Objects](OBJECTS.md) 6 (item 40) and [Editor](EDITOR.md) 3.

- [x] 1. For game code, in Rust and C++ (C API 51):
  - attach to a bone, an empty or an object of a model by its name in Blender
    (`transform.attach_to`, with an offset and what's kept: `AttachRules`), list them
    (`attach_points`), where one is (`attach_point`), what's attached to what
    (`attach_parent`, `attached_to`). It follows after the animations, so in the same
    frame. It hangs from the object and finds the bone by its name, so it survives the
    model's file being read again
  - show and hide (`rendering.set_visible`, `is_visible`), with or without what's
    attached
  - physics on and off (`physics.set_simulating`); attaching ends an object's
    simulation, letting go starts it again; what's attached doesn't push what carries it
  - collision on and off was there already (`physics.set_collision_enabled`)
- [x] 2. Data assets: a game's own kinds of data (an item's name, picture, model) as
  files in its assets. Unreal: `UPrimaryDataAsset`; Unity: ScriptableObject. In two:
  - [x] 2a. For game code, in Rust and C++ (C API 52):
    - a kind declared as a class is (`GameData`, `NOS_DATA`), with a class's fields but no
      object of the level
    - a small readable file each (`Name.data.ron`): its kind and what differs from the
      defaults; what the game no longer knows stays in it and is said in the log
    - a field taking one (`DataRef`), also in a kind of data, and `data.get`, `data.all`
    - read as play starts; changed while playing in the editor, seen at once, in the same
      place in memory; nothing writes a file back; Hot Reload swaps kinds as classes
    - the editor's least: the files in Assets with their own icon, a picker of only that
      kind in Properties, renames and moves followed, the kind's code defaults counted as uses
    - the Apartment's `Item` (name, picture, model) with the tape's file, read by nothing in
      play until part 4
  - [x] 2b. In the editor, where they're called data files:
    - New > Data File in Assets, the kind chosen, the name typed next
    - opened by a double click in a tab of its own, Data File, beside Properties: the rows a
      class has, from the same code (`FieldList`), its own undo, Save (Ctrl+S in it), Save All,
      the unsaved mark and the question on closing the editor
    - only the text of what's edited changes in the file (`DataText`): comments, layout, words
      like `Red` and what the game doesn't know stay, also without the kind
    - unsaved edits are seen at the next Play (viewport, new window, own program) and at once
      while playing; they stay after Stop
    - a file renamed, moved, deleted, changed or broken outside or in Assets while it's open
    - an asset dragged onto any asset picker, with why not; a picker's button that opens its
      data file; arrays of pickers as narrow as the other rows
- [x] 3. A 3D object drawn in a widget: a small scene of its own (the object, its light,
  its camera), turned by game code or the mouse, not in the level's light or fog.
  Unreal: a scene capture to a render target in UMG. In Rust and C++ (C API 53):
  - a `Model` element, `widgets.set_model`: only its path needed, framed by itself, any
    size, several at once, on the screen, on panels and over placed cameras' pictures;
    one of its clips (`set_model_animation`)
  - `set_model_turn`, `model_turn`, `turn_model`, `set_model_spin`, `set_model_zoom`,
    `model_zoom`, `set_model_view`, `set_model_light`; `set_model_mouse` (drag and wheel,
    off at first) within `set_model_limits`; all of it, and a clip, also in the game's pause
    on the screen; a drag goes on when its widget changes, a slider's and a button's too
  - both lighting methods, by a light of its material's own (`OwnLight`); nothing passes
    between it and the level (a test compares the level's picture, pixel for pixel)
  - drawn only while it's seen and something in it changed; goes with its element. Measured:
    20 of 200 by 200 pixels cost 6 to 7 ms a frame spinning, 2 at most still
  - used by part 4; so far the tape's model in a test of the Apartment's
- [x] 4. The Apartment, in C++ only: items from data assets, looking at one turned by the
  mouse, the inventory, keys for locked doors. It also gives part 1's functions their
  use in the Apartment itself, so far only in its tests (rule 4): `rendering.set_visible`
  for an item that's put away in the inventory or being looked at (hidden with what's
  attached, still there to be put back), `physics.set_simulating` for one that's let go of
  where there's nothing to put it on, or that stands still until it's taken
  - `Pickup` says which `Item` an object is; `Inventory` has both screens; `Door` a `key`
  - for game code, in C++ (C API 54; Rust had it): another object's class,
    `components.get<T>`, to read what it says about itself
  - for game code, in Rust and C++ (C API 55): where a text's lines are in its box,
    `widgets.set_text_alignment`

Later, found in part 1:
- [ ] Characters can't be attached (onto a moving platform or a horse): their own movement
      would have to stop, and go on when let go of
- [ ] A point follows its bone's place and turn, not a bone animated in size
- [ ] The wait for a loading model (`has_parts`) can end early when something attached to
      it was destroyed meanwhile, or when the player's camera is attached to it
- [ ] A box physics moves, set exactly on a solid one just as big (their sides flush), is
      pushed off sideways as play starts; on a bigger one, or smaller itself, it rests. Was
      so before this part (avian's contacts between a box and a mesh)
- [x] Points of the object's own besides the model's (Unreal's sockets), placed in the
      editor's Model tab and kept with the model (item 36 part 2a)

Later, found in part 2:
- [ ] Choices (an enum) and colours as fields: neither a class nor a kind of data has them
      yet; both would get them at once (`FieldKind`)
- [ ] A kind built on another kind (a Key that's an Item too, asked for by `all<Item>`)
- [ ] Models, pictures and sounds a data asset names aren't loaded ahead of their first use

Later, found in part 4:
- [ ] No function scrolls a scroll box from code, so a list chosen from with keys can't
      follow the choice: the inventory has pages instead
- [ ] A hidden element keeps its room (Unreal's Hidden); none is hidden without it
      (Unreal's Collapsed)
- [ ] What game code attached to an item stays solid when the item is taken or held:
      `physics.set_collision_enabled` covers the object alone, `rendering.set_visible` what's
      attached to it too

Later, found in part 3:
- [ ] Other things than a model's file in a widget's scene: a prefab, a shape, several
      things, a floor or a picture behind it, a second light (Unreal: any scene captured)
- [ ] Its own textures, colours or parts changed while it's shown (`rendering`'s functions
      for an object of the level); a clip stopped at a moment or played once
- [ ] Between two clips one frame shows the parts at rest; a shape key moved by a clip
      stays as it was when the clip is taken away
- [ ] A clip on a panel that stands still in a pause is still drawn every frame
- [ ] A thin side seen almost edge on is dotted in its texture's average colour (the
      tape's label on its black side): the smallest mipmap is picked. May show on the
      level's objects too. A material of its own for the sides, or a limit on the smallest
      mipmap (`mipmap.rs`)

## 10. Engine functions in our own style (Next up 13, rule 16)

Every function game code can call checked against the Unreal C++ function for the
same job, reshaped to match its inputs, results and object, and named in our style
(grouped by system). The whole old -> new table, with each one's Unreal equivalent,
is in [manual/Cpp.md](../manual/Cpp.md#old-names). In parts, each building, tested
and leaving the Apartment working:

- [x] Part 1, the structure: C++ classes inherit from `nos::Actor` / `nos::Pawn` /
      `nos::Character` and override `on_begin()`, `on_tick(dt)`, `on_event(name,
      from)`, `on_end()` without a context argument; the engine is reached through
      members grouped by system (`input`, `events`, `sound`, `widgets`, `transform`,
      `world`, `tags`, `physics`, `camera`, `screen`, `log`; Rust `ctx.tags()`...,
      plus `components`); every function whose Unreal shape already matched moved
      into its group under its new name, in Rust, the C API (`group_function`,
      version 7) and C++; `world.time_seconds` counts from Play like
      `GetTimeSeconds`; the Apartment's classes, tests and manual moved over
- [x] Part 2, movement: `motion.add_input(direction, scale)` on `nos::Pawn`, a
      per-frame input as `AddMovementInput` (the pawn's input is used up each
      frame; the player's keys go in the same way); `nav.move_to(place, within)` and
      `nav.move_to_object(e, within)` on `nos::Character` returning `MoveResult`
      (`Done` / `AtGoal` / `Failed`, rule 16's names for
      `EPathFollowingRequestResult`), `nav.stop()`, and the event
      `on_move_done(how)` with `MoveEnd` (`Arrived` / `Blocked` / `Stopped`, for
      `EPathFollowingResult`; `OnMoveCompleted`), carried out by the engine's
      `nav` module straight at the goal for now; `movement.max_walk_speed()` /
      `set_max_walk_speed` (`UCharacterMovementComponent::MaxWalkSpeed`). Replaced
      `walk`, `walk_to`, `walk_speed_of`; the Stalker moved over. C API version 8
- [x] Part 3, senses: `sight.has_line_to(e)` / `sight.has_line_from(place, e)` on
      `nos::Pawn` (`AController::LineOfSightTo(Other, ViewPoint)`: to the target's
      eyes, or else its middle, leaving out the two) and `rendering.was_drawn(within)`
      / `was_drawn_of(e, within)` on `nos::Actor`
      (`AActor::WasRecentlyRendered(Tolerance)`), from what the renderer really
      drew: each active 3D camera's `VisibleEntities` after Bevy's visibility check,
      noted per level object every frame (no occlusion culling yet, so behind a wall
      in the view counts). Replaced `can_see` and `seen_by_player`; the Stalker is
      seen when `was_drawn(0.2)` and `has_line_to(player)`. C API version 9
- [x] Part 4, timers and traces: `timers.after(seconds, fn)` / `timers.every`
      giving a handle, `timers.cancel(handle)` (`FTimerManager::SetTimer`,
      `ClearTimer`); `physics.cast_ray(start, end, ignore)` giving a hit
      (`LineTraceSingleByChannel` with `FCollisionQueryParams`), replacing `after`,
      `ray`, `ray_ignoring` and `look_ray` (the player's look is then
      `camera.view_point()` + `physics.cast_ray`); EventZone and Hands moved over.
      Then nothing is left under an old name: tick Next up 13. Done: also
      `timers.is_active` / `remaining` (`IsTimerActive`, `GetTimerRemaining`); a
      Rust timer calls a function of the class (`Self::close`), a C++ one any
      `std::function` (the header keeps it; the engine calls the class's
      `on_timer` with the handle); an actor's timers go when it ends, is removed
      or play stops (Unreal's `EndPlay`); `cast_ray` leaves out the actor itself
      like `overlap_box`. C API version 10


## Roadmap item 49 in parts

Game code as plain Bevy (asked by the user, 2026-12-27): components, systems, queries,
typed events, observers and resources, learned from the Rust and Bevy docs; no C++
classes and no `Actor` / `ActorContext` layer at the end, every feature kept, the
editor's behaviour the same. On the `native-ecs` branch; the old layer keeps working
beside the new until part d deletes it, so every part builds, passes and leaves the
Apartment playing. New game-code functions are Rust only (no C API, no `actor.hpp`)
and named as Bevy would; each still gets its test and a line in
[DOCS_TODO.md](../DOCS_TODO.md).

### Every feature game code reaches today (nothing may be dropped)

Each line is ticked once its plain-Bevy form exists and the Apartment uses it; the
part in brackets gives it.

Classes and their fields (`Actor`, `add_actor`, C++ `nos::Actor` / `nos::Component` /
`nos::Pawn` / `nos::Character`, `ActorData` in levels, `ActorRegistry`):
- [x] A class on a level object, saved with the level, put back by Stop (a1; shown and
      changed in Properties, a3)
- [x] Field kinds Float, Int, Bool, Text (a1 saved, a3 shown)
- [x] Object fields (`ObjectRef`, saved by name, renamed with its object) (a4b2: an
      `Entity` / `Option<Entity>` field, a picker of any object, saved by name, following
      its object, copies of a prefab spawned in play naming their own copy; left: a field
      that takes only objects with a given component, as `ObjectRef<Door>` takes only
      doors: a4c1, `@OnlyWith`)
- [x] Data fields (`DataRef<T>` to a data asset) (a4c1: a `String` with `@DataOf("Item")`, a picker of
      that kind's files, found by Where It's Used and followed on moves)
- [ ] EventCall fields (an object and one of its events) (b1)
- [ ] Arrays of each kind (a3: of numbers, bools and texts; a4b2: of objects; a4b3: of
      structs; a4c1: of data assets; a4c2a: of vectors, rotations, colours and enums;
      a4c2b: of `Option`s, and maps; of event calls b1)
- [x] Per-field info: tooltip from the `///` comment, display name, units, clamp
      min / max, edit condition (a4a)
- [ ] Asset kinds Sound / Texture / Video / Model / Shader / Prefab / AnimationStates /
      Sequence / Material / Level, found by Where It's Used and renamed with their file
      (a4)
- [ ] A field dropped or changed kind after the code changed (`ActorClass::fit`) (a1)
- [ ] `COMPONENT` classes on an object's components, + Add (a3 on objects, a4c3 on an
      object's components; ticked once the Apartment's level uses it, part c)
- [ ] `#[require(Pawn)]` / `Character` making a pawn (b4)
- [ ] `TICKS`, `TICKS_WHEN_PAUSED` (b1: system sets that run or not while paused)
- [ ] `answers`: the events a class offers to event-call dropdowns (b1)
- [ ] Data assets: `DataAsset`, `add_data`, `GameData`, Assets > New data (b5)

Events of a class:
- [ ] `on_begin`, `on_end` (b1)
- [ ] `on_tick(dt)` (b1: a system)
- [ ] `on_event(name, from)` and event calls (b1)
- [ ] A model clip's events (Model tab) (b1)
- [ ] `on_move_done`, `on_move_reached_link` (b1)
- [ ] `on_overlap_begin` / `end`, `on_component_overlap_begin` / `end` (b1)
- [ ] `on_hit` (b1)
- [ ] `on_fell_out_of_level`, by default removed (b1)
- [ ] `on_noise_heard`, `on_perception_changed` (b1)
- [ ] `on_sequence_finished`, `on_subtitle` (b1)

The groups (`ctx.` in Rust, members in C++, the C API's families):
- [ ] `world` (spawn, despawn, find, time, pause, load_level, keep_across_levels, quit),
      `tags`, `components` (attach), `timers`, `routines` (b2)
- [ ] `transform` (b2)
- [ ] `physics` (rays, overlaps, forces, collision), `camera` (view, see_through),
      `light`, `sky`, `rendering` (was_drawn, materials), `screen` (effects) (b3)
- [ ] `input`, `motion`, `movement`, `nav`, `animation` (b4)
- [ ] `sight`, `hearing`, `perception` (b4)
- [ ] `sound`, `widgets`, `sequences` (b5)
- [ ] `settings`, `game` (flags, counts, numbers, texts), `saves` (b5)
- [ ] `log`, `console` (commands), `data` (b5)
- [ ] `events` (b1)

Play and the editor:
- [ ] Stop puts back what play changed: values, components added and taken off,
      resources, what was spawned (a1; the engine's own `BeforePlay`,
      `PartBeforePlay`, `SpawnedInPlay`, destroyed objects revived, kept as they are)
- [ ] Undo of Properties, Duplicate, prefabs keeping game components (a1 through the
      level's data; Properties' own rows a3)
- [ ] Start Here and Keep Changes with game components (a5)
- [ ] Level Settings > Game's rules, player and HUD classes (`GameClasses`) (a5)
- [ ] Messages: a class that can't be made, and a level naming a game component this
      program doesn't have or can't read (a5; a1 only logs it)
- [ ] The profiler's time per class: each game system's time (b1)
- [ ] Where It's Used and renames for the files and objects fields name (a4: files a4b1,
      objects a4b2, data assets a4c1)

Building game code:
- [x] The editor and game exes with the game's code in them (a2)
- [ ] Build > C++'s counterpart: Build > Game Code, rebuilding the game and starting
      again in the same level, also as Hot Reload's place (a5)
- [ ] Tools > New C++ Class's counterpart: a New Component writing a component's file
      and its registration (a5)
- [x] The header tool's tooltips (a4a: from `///` by reflection)
- [ ] Export Game with the game's code (a2 gives the game's own program; Export Game
      itself, which packs it, is item 48 part 2)

### The parts

- [ ] **a. Plain components and resources** in levels, Properties, undo and Play / Stop.
  - [x] a1. The engine side (done): `app.register_game_component::<T>()` for a
        `#[derive(Component, Reflect, Default)]` type, saved in a level object's
        `game_components` (Bevy's reflection, `TypedReflectSerializer`; one the program
        doesn't have, or can't read, kept as written; a field the type lost left out),
        read as the level opens, put back by Stop as play found it (values, ones added
        or taken off, `#[reflect(ignore)]` fields back to their default);
        `app.init_game_resource::<T>()` put back by Stop; both kept before any
        `OnEnter(EngineMode::Playing)` system and put back after every
        `OnExit(EngineMode::Playing)` one; Bevy's `StateScoped(EngineMode::Playing)` for
        what game code spawns. The Apartment's
        first Rust: `test_level/Cargo.toml` (package `apartment`, `ApartmentPlugin`),
        its `Swing` component and `swing` system, for part c's Door; tests in the engine
        and `test_level/tests/swing.rs`.
  - [x] a2. The editor and game exes built with a game's Rust code (done):
        `editor::run(plugins, game_program)` and `nos_game::run(plugins)` (the
        engine's own exes `run((), ...)`, for a game without Rust code), each beside
        the project's C++ until d1; the Apartment's `src/main.rs` (`apartment`) and
        `src/bin/apartment_editor.rs`, In Its Own Program playing in the game's own
        program; `run.cmd` / `run.sh` run them, `run engine` the engine's own editor;
        `--project` still opens its files. Export Game itself is item 48 part 2,
        which packs the game's own program.
  - [x] a3. Properties shows a selected object's game components from the type
        registry (numbers, bools, texts, enums as dropdowns, `Vec3`, colours, lists;
        the same rows as class fields), each change undoable; + Add offers the game's
        components and a row's menu removes one. Checked by eye. Done: a section per
        game component (its title's menu has Remove Component), numbers, check boxes,
        texts and lists by class fields' own rows (`class_field_row`), enums, `Vec2` /
        `Vec3` and colours by Properties' rows, pinned per component, undone, copied
        field by field to the others selected; + Add > Game Components; the engine's
        `game_component_names`, `default_game_component`, `read_game_component`,
        `write_game_component`. Left for a4: an enum variant's own fields, a struct or
        `Option` inside a component (shown "set in code"; an `Option` is a dropdown of
        None / Some for now).
  - [x] a4. Field info from reflection: tooltips from `///` comments (Bevy's
        `documentation` feature), units, limits, display names and asset kinds as
        `#[reflect(@...)]` attributes; an asset field's file found by Where It's Used and
        renamed with it (until then a game component's text is never taken for a path);
        an `Entity` field saved by its object's name and renamed with it; data asset
        fields; game components on an object's components (a light, a model under it);
        from a3, rows for an enum variant's own fields, a struct inside a component and
        an `Option` (a tick and its value). In three:
    - [x] a4a. Field info and rows inside rows (done): a field's `///` comment its
          tooltip (`reflect_documentation`, on through `nos_engine`), `#[reflect(@Unit::...)]`,
          limits as a range (`@0.0..=180.0`, `@0.0..`, `@..=1.0`), `@ShownAs`,
          `@EditableWhen` / `@ShownWhen` (`game_state::field_info`; `Unit` moved there,
          `Reflect`); a struct folded with its fields under it, an enum variant's fields
          under its dropdown, an `Option` a tick with its value under it, a `Quat` in
          degrees; `apply_whole` also into enum variants, tuples, arrays, maps and sets.
          The Apartment's `Swing` says its units, limits and Hinge Offset, and has
          `ease: SwingEase` (`Steady`, `SlowDown { over }`).
    - [x] a4b. Asset and `Entity` fields, in three:
      - [x] a4b1. Asset fields (done): `#[reflect(@AssetKind::Sound)]` on a `String`
            (a list, array or `Option` of them too; `AssetKind` moved to `game_state`,
            `Reflect`) an asset picker as a class's; found by Where It's Used (files,
            the open level, a component's default) and corrected when its file or
            folder moves (`game_state::for_each_asset_path`). The Apartment's `Swing`
            has a `sound` heard as it sets off.
      - [x] a4b2. `Entity` fields (done): an `Entity`, `Option<Entity>` or
            `Vec<Entity>` an object picker as a class's object field; saved by name as
            Bevy's scenes map entities (`game_state::ObjectNames` made once by
            `level_objects`, undo steps, Duplicate and prefabs; `object_data_named`),
            read back once the object is there (a name the level hasn't got held as
            `missing_object`, found when one of that name is spawned or renamed so);
            copies name each other's copies (`rename_objects`). Also an asset kind
            into enum variants' rows, as Where It's Used. The Apartment's `Swing` has
            a `partner` (a double door).
      - [x] a4b3. A list of structs (done): a `Vec` of structs an array as a class's
            (`array_field::array_of_folded`), its items `[0]`, `[1]`... folded with their
            fields' rows under them, added (its type's default, of its own type),
            inserted, deleted, duplicated, dragged and emptied, an item and the whole
            list copied and pasted as the level writes them (`property_menu::RowValue`),
            its rows apart from its other items' and out of Copy All
            (`property_menu::set_item`); `apply_whole` adds items of their own type.
            The Apartment's `Swing` has `creaks` (a sound at an angle). Left: a list of
            vectors, colours or enums, and a map, still "set in code" (a4c).
    - [x] a4c. Data asset fields and game components on an object's components (a
          light, a model under it), + Add on them; an `Entity` field taking only objects
          with a given component (as `ObjectRef<Door>`), said by an attribute; a list of
          vectors, colours or enums (each item shown whole on its row) and a map, now
          "set in code". In three:
      - [x] a4c1. Data fields and objects with a component (done):
            `#[reflect(@DataOf("Item"))]` on a `String` (a list or `Option` of them) a
            class's data picker, found by Where It's Used and followed on moves
            (`AssetKind::Data` in `for_each_asset_path`); `#[reflect(@OnlyWith("Swing"))]`
            on an `Entity` field an object picker of only the objects with that game
            component (`game_state::game_component_names_of`). The Apartment's `Lock`
            (`key`, an Item) holds its `Swing` shut; Swing's `partner` takes only swings.
      - [x] a4c2. A list of vectors, colours or enums, each item shown whole on its row,
            and a map (its keys and values), now "set in code". In two (done):
        - [x] a4c2a. Lists of vectors, rotations, colours and enums (done): an array as a
              class's, each item whole on its row (X / Y / Z boxes, a rotation in degrees,
              a swatch, an enum's dropdown with its variant's fields' rows under it), added
              as its type's default (an enum without one: its first variant), copied and
              pasted as its row's numbers (an enum as the level writes it, or by its
              variant's name). The Apartment's `LightPattern` (`steps`, `colours`,
              `offsets`) takes a lamp through steps of light.
        - [x] a4c2b. Maps and lists of `Option`s (done): a map a row per entry as a
              `TMap` (`map_field`: N entries, +, the bin, reset; the key in the name
              column, a text, whole number, bool or enum; its value beside it, or a struct's
              fields under it; Delete, Duplicate under the next free key; a used key refused
              with a message; Copy / Paste of the map and an entry's value); a list of
              `Option`s a tick per item, its value's row under it; `Vec<Option<Entity>>` an
              object list. `register_game_component` takes a `BTreeMap`'s key and value
              types from the app's registry (Bevy 0.16 doesn't register them). The
              Apartment's `LampMoods` (`moods` by name) and `LightPattern`'s `holds`.
      - [x] a4c3. Game components on an object's components (done): a component's
            `game_components` in its data (`ObjectComponentData`, saved with it, not written
            when empty), on its entity (Bevy: a child's components) as it's built, changed
            in place, kept and put back by Stop, its `Entity` fields written by name as the
            level's saved and copies naming copies; + Add > Game Components puts one on
            the component chosen, its sections in that one's settings (Remove Component,
            undo); moves and renames through all of an object's
            (`LevelObjectData::game_component_maps_mut`). Tested with the Apartment's
            `LightPattern` on a lamp's light component. Part c's note: Swing, Lock,
            LightPattern and LampMoods are so far only checked on project copies and in
            tests; the checklist's "the Apartment uses it" ticks wait until part c places
            them in `Apartment.level.ron`.
  - [ ] a5. The editor's tools with game components: Start Here and Keep Changes (a
        kept change also changes what Stop's last step puts back, which comes after
        Keep Changes today);
        Level Settings > Game's rules, player and HUD classes as components chosen
        there; Messages > Level saying a level names a game component this program
        doesn't have or can't read (as for a class that can't be made), or a file one's
        asset field names isn't there (as a class's, a4b1); Build > Game
        Code (rebuild and start again in the same level, Hot Reload's place) and Tools >
        New Component, so the editor works as now once d1 removes Build > C++ and New
        C++ Class; a game component's name shown split into words (`display_name(&name,
        false)`: "LIGHT PATTERN", not "LIGHTPATTERN") in its section's title and in + Add >
        Game Components, as Unreal's `GetDisplayNameText`, its own name kept for the
        level's keys, Search, pins and Remove (found in a4c2a's review).
- [ ] **b. The engine's features as components, systems and events** (what the groups
  give, each turned into what a Bevy user reaches for, the old group calling the same
  code until part d):
  - [ ] b1. Lifecycle and events: begin / end as observers (`Trigger<OnAdd, T>` at
        play start), typed events and `trigger_targets` for `on_event` and event calls
        (the answers list as type data), a model clip's events, moves done and links
        reached (`on_move_done`, `on_move_reached_link`), overlaps, hits, falling out of
        the level, noises, perception, sequence finished and subtitles as events; system
        sets for game code (playing, not paused, the level read, and while paused); each
        game system's time in the profiler, as each class's is.
  - [ ] b2. The world: spawning, despawning, finding by name and tag, time, pause,
        levels (`load_level`, kept across levels, quit), attachments, tags, timers (Bevy's
        `Timer`) and routines.
  - [ ] b3. Physics, camera, light, sky, rendering and screen effects as system
        params and components (rays and overlaps through a `SystemParam`).
  - [ ] b4. Input, motion, movement, navigation, animation, sight, hearing and
        perception.
  - [ ] b5. Sound, widgets, sequences, subtitles, settings, the game's values and
        saves, console commands, logging, data assets.
- [ ] **c. The Apartment's classes in Rust**, each checked by its existing test
  scenarios (`test_level/tests`), its levels' `actor:` turned into `game_components:`
  (a one-off conversion, re-saved by the editor):
  - [ ] c1. Door first (on `Swing`), with OpenClose, Spin, FloatUpDown,
        MoveBetweenPoints.
  - [ ] c2. Hands, Pickup, Item, Inventory, Placing, Keypad, Notice, EventZone,
        RoomSwitch, GlowSwitch, Flashlight, Clock, NightPassing.
  - [ ] c3. PlayerCharacter, Stalker, Music, Camcorder, CctvOverlay.
  - [ ] c4. MainMenu, PauseMenu, ScreenOptions, LoadingScreen, SaveSlot, Subtitles,
        Cutscene.
- [ ] **d. The old layers deleted, last:**
  - [ ] d1. The C++ bridge: `actor/cpp.rs`, `cpp_game.rs`, `hot_reload.rs`,
        `include/nos`, `nos_header_tool`, the C++ part of `nos_build_tool`, the
        editor's Build C++ / New C++ Class; Hot Reload becomes rebuild and restart into
        the same level.
  - [ ] d2. The `Actor` layer: `Actor`, `ActorContext` and its groups, `ActorData`,
        `add_actor`, class fields, `ActorRegistry`; the Class row of Properties.
        Before it goes: `FieldInfo` (and `Unit`'s place in the prelude, now through
        the actor module) moved into `game_state`, where game components' field info
        is read (a4a).
  - [ ] d3. The docs: the remaining and future items (48 parts 2 and 3, 50 on,
        FUTURE_MILESTONES.md, open items of `roadmap/*.md`) rewritten for Bevy's ECS
        style without C++; README, CLAUDE.md, RULES.md (rules 11, 14, 15 and 16
        rewritten), CODING.md, the manual, DOCS_TODO and the `.claude` instructions.
- [ ] **Final check, last, before `native-ecs` is merged into main:** every tracked
  file searched, each hit left listed with its reason. It passes when none of these
  remain:
  - Files: no `.cpp`, `.h`, `.hpp` or `CMakeLists.txt`; no `nos_header_tool`,
    `cpp_game`, `hot_reload`, nor the `NosApi` / `NOS_*` C interface; no C++ build
    steps in `nos_build_tool`, `run.cmd`, `run.sh` or `Cargo.toml`.
  - Code: no `Actor` trait, `ActorContext`, `ActorRegistry`, `ActorData` or
    `add_actor`, and no wrapper keeping the old style under a new name; comments,
    error messages and tests count too.
  - Editor: no New C++ Class, Build C++ or C++ Classes folder, with a native
    replacement wherever the feature still makes sense.
  - Docs and `.claude` instructions: no C++, Unreal or old-system wording.

  Left alone: old SESSION_LOG entries (history), git history, and the `last-cpp` tag
  on main's last C++ commit.

Later, found in item 49:
- [ ] The startup warning for a map's key or value type the game hasn't registered
      (`register_game_component`, a4c2b) could be an `error!`, as levels can't read the
      component; a component registered twice shows it twice (found in a4c2b's review)
- [ ] `take_registrations` (a4c2b) doesn't walk a `BTreeSet`'s values (Bevy 0.16's `SetInfo`
      gives none): a set of a game's own type registered only by the set isn't taken
      (found in a4c2b's review)
- [ ] A component's game components shown as play has them (a4c3): while playing,
      Properties shows a component's game components as the level has them, as its other
      settings (its light, its place), not play's values as for the object's own; a
      change made there to one field sets its other saved fields back to the level's
      values too, as `set_components` gives the whole text (a component's light does the
      same through `change_component`); what's only for play is kept
- [ ] An object a component's game component names, deleted (a4c3): the name is still
      saved (the component's text keeps it), where an object's own is saved as none (found
      in a4c3's review)
- [ ] `@OnlyWith` (a4c1) looks at the object's own game components, not its components':
      an object whose light has a Swing isn't offered for an `@OnlyWith("Swing")` field
      (found in a4c3)
- [ ] `game_state::write_game_component` gives an error for a value whose type isn't in
      the game's registry (not yet registered by `register_game_component`), instead of
      the text Bevy's serializer falls back to (a `Color` written by reflection, not by its
      `ReflectSerialize`, skipped fields not skipped), which the reader can't read back
      (found in a4c2a's test and review)

Decided (the user, 2026-12-27): play state goes in components and resources, which
Stop resets; a system's `Local` keeps its value between runs, as in plain Bevy (it
lives in the system, not the world, so Stop doesn't reset it). A game component is written in
the level as text (`"Swing": "(open: false, ...)"`): RON 0.8 has no raw values, and
reading it into `ron::Value` would lose enum variants' names.
