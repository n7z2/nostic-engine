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
        Not saved between runs then; kept since item 48 part 3b2 (the player's
        keys, "Settings for players", 8). Where it differs from Unreal: no conflict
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
      (volumes and the game's own values for the player, a mouse speed: item 48 part
      3b1, `settings.set_master_volume`, `set_sound_group_volume`, `set_number`,
      `set_flag`, `set_text`, in `game_settings.ron`; keys: 3b2, done:
      `input.bind_player_key`, `unbind_player_key`, `reset_player_key`,
      `reset_player_keys`, rows by context, action and value played over the
      project's and game code's bindings whenever made, as Unreal's
      `UEnhancedInputUserSettings` key profiles; a row whose context or action is
      gone stays, doing nothing; the Apartment's CONTROLS keeps them)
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


## Roadmap item 51 in parts

Data tables and curves (Unreal: `UDataTable` with its row struct, CSV import and
re-import, `FDataTableRowHandle`; `UCurveFloat`, `UCurveLinearColor`, `GetFloatValue`;
Unity: ScriptableObject lists and `AnimationCurve.Evaluate`; Godot: `Resource` and
`Curve.sample`). A table's rows are of a kind of data the game already declares
(`GameData`, `NOS_DATA`), so a row is what a data asset is, many to a file. Three parts:

- [x] 1. Data tables in the engine: `Name.table.ron` (its rows' kind, rows in order, each
  a name and the fields it gives), read as play starts after the data assets and let go
  at Stop; `tables.row<T>(table, row)`, `has_row`, `row_names` in Rust and C++ (C API 88),
  a table by its path or name, rows in any case; `DataTable::from_csv` (columns by field
  name or shown name, cells as their field's kind, lines of a cell for a list of texts,
  what it leaves out said line by line); `AssetKind::DataTable` for class fields, chosen
  in Properties; Assets shows Data Table; exports take every table; moves correct what
  rows name. The Apartment: `Data/Notices.csv` made into `Notices.table.ron`
  (`NoticeText` rows), the Storage Notice reading its row
- [x] 2. The Data Table tab, in three parts:
  - [x] 2a. The tab: Assets' double click opens a table; its rows as a grid (the row's
    number and name first, a column a field of its kind, defaults dimmed), Search rows;
    rows added, duplicated (Ctrl+D), renamed (F2, a double click), deleted (Delete) and
    moved up and down; the chosen row's name and fields under the grid with Properties'
    rows for each kind of field; undo, the unsaved `*`, Save (Ctrl+S while it has the
    keys), closing asks, a file changed outside read again or asked about; Play reads a
    table as the editor has it (`DataAssets::read_instead` takes tables too). Part 1's
    review: `from_csv` finds a row already there with a set, and says a number its field
    can't hold (it takes the `DataKind`); docs of `load` / `save`, on / off, neutral
    examples; a saved table's lines end in `\n` on Windows too. The Apartment:
    `Data/Notices.table.ron` opened and a row edited and saved in the tab (on a copy)
  - [x] 2b. CSV in and out, and changes while playing: Assets' Import of a `.csv` asks
    the rows' kind in an Import Data Table window (Unreal: the DataTable Options dialog),
    showing the rows and what it leaves out, and makes `Name.table.ron` keeping where the
    CSV is (`DataTable::source`, `set_source`); Reimport (Assets' menu, the tab) reads it
    again (`DataTable::reimported`) as a step to undo, what it left out said under the
    bar; Export as CSV... (`DataTable::to_csv`, read back the same); a table changed
    while playing read again at once (`read_table_again`, rows kept where they are, so
    C++ pointers stay good; files changed outside watched too); exports leave a table's
    CSV out. The Apartment: `Notices.table.ron` keeps `Data/Notices.csv` and reimports
    from it
  - [x] 2c. A field choosing a table and one of its rows (Unreal: `FDataTableRowHandle`
    with `RowType`): `RowRef<T>` / `nos::RowRef<T>` (`AnyRow` for any kind), C field kind
    `NOS_ROW_REF` (C API 89), saved `{"table", "row"}`, read with `get(ctx)` /
    `tables.row(field)`; Properties' table picker offers only tables of its kind, a Row
    dropdown with radio buttons under it; moves fix the table, not the row. The Apartment:
    the Notice's `table` and `row` are one `words` field, the level moved over
- [x] 3. Curve assets, in two parts:
  - [x] 3a. The curves in the engine (Unreal: `UCurveFloat` / `UCurveVector` /
    `UCurveLinearColor` of `FRichCurve`s, `GetFloatValue`, `GetTimeRange`; Unity
    `AnimationCurve.Evaluate`, `WrapMode`; Godot `Curve.sample`): `Name.curve.ron`
    (`crate::curve::Curve`), a number, vector or colour curve, a channel of keys a part;
    keys Constant, Linear or Smooth (tangents Auto, never overshooting, or Manual / Split
    as set); before and after the keys Hold, Extend, Repeat, RepeatOffset, PingPong;
    `curves.value` / `colour` / `vector` / `time_range` in Rust and C++ (C API 90), read
    as play starts and again when changed (`read_curve_again`, files watched);
    `AssetKind::Curve` fields, Assets' Curve kind, Export Game takes every curve. The
    particle systems' over-life keys stay straight lines (as the graphics card takes
    them) but share how keys are found (`curve::straight_line_at`). The Apartment: the
    Flashlight flickers on by `Data/Flashlight Switch On.curve.ron`
  - [x] 3b. The Curve tab (Unreal: the Curve Editor of a curve asset): Assets' double
    click opens a curve, New Curve in Assets' menu (its kind chosen); its channels drawn
    on a grid with time and value rulers, zoom and pan, Frame All (F); keys added
    (a double click, or Add Key at the time line), dragged, deleted (Delete), their time
    and value typed; a chosen key's interpolation and tangents from a dropdown with radio
    buttons, tangent handles dragged (Split breaks them); before / after each channel's
    ends; undo, the unsaved `*`, Save (Ctrl+S), closing asks, a file changed outside read
    again or asked about; Play reads a curve as the tab has it (`DataAssets::read_instead`)
    and each change at once (`read_curve_again`). The Apartment: its Switch On curve
    opened and a key moved and saved in the tab (on a copy). Done: `curve_tab.rs` (keys added by a double click on
    the nearest channel shown; Add Key at a time line left for the right-click menu, in
    EDITOR.md's Later), `document.rs` (`Document<T>` shared with the Data Table tab, the
    save window and changed-outside notice with the Data File tab too), New > Curve with
    Number / Vector / Colour, `CurveChannel::tangents` for drawing; 3a's review: the
    particle shader's comment, Extend's doc (the outside tangent), the Flashlight asks
    `curves.value` once, EDITOR.md's Later line for curve fields of a kind
