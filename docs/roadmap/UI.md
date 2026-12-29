# Widgets and screen effects

Goal: any game builds its own interface (menus, a camcorder's REC and clock, notes,
health, subtitles, a keypad's display) **from game code**, out of engine building
blocks, like building UMG or Slate widgets in Unreal C++, or Unity's UI Toolkit from
script. The engine has no look of its own built in.

**Changed (2026-12-12):** the first version was designed in an editor (the Widget
Designer) and saved as `.widget.ron` files. It was hard to use (a text set to the
centre stayed at the top left) and kept the interface away from the code that runs
it. It is replaced: widgets are made and changed from code only, and the designer,
widget files and their loading are removed. What was learnt stays: anchors,
alignment, padding, pixel fonts, the PS2 look, and the three places a widget shows.

Terms, as in Unreal:
- **Screen space**: drawn flat over the player's view (added to the viewport).
- **World space**: a flat panel in the level that you can walk around, such as a
  sign, a computer screen or a keypad on a wall (a Widget Component in *World*
  space).
- **On a camera**: drawn over a placed camera's picture, so it shows on the TVs
  that show that camera (a widget drawn into a render target).

### Roadmap item 16 in parts (planned 2026-12-13)
Each part builds, passes the tests and leaves the Apartment and editor working; the
old system (files, designer) stays until the Apartment no longer needs it.
- [x] **Part 1: elements and the `widgets` group from code, over the player's view.**
      Each element is an entity (its handle); game code makes a root over the
      player's view and adds elements to it, then changes them while playing:
      `widgets.create_on_screen(z_order)` (Unreal `CreateWidget` +
      `AddToViewport`), `add(parent, WidgetType, name)` (`ConstructWidget` +
      `AddChild`), `remove` (`RemoveFromParent`), `find(under, name)`
      (`GetWidgetFromName`), `set_text`, `set_visible`, `set_colour`, `set_image`,
      `set_progress`, `set_anchor`, `set_position`, `set_size`, `set_alignment`,
      `set_padding`, `set_gap`, `set_columns`, `set_font`, `set_shadow`, and
      `on_clicked(button, function)` (`UButton::OnClicked`), in Rust, the C API
      (`NOS_API_VERSION` 13, a new class event `on_clicked`) and C++, in the manual,
      tested through the C++ path. Element types: canvas, row, column, overlay, grid,
      scroll box, text, image, box, button, progress bar, spacer. Text, visibility and
      a bar's value change in place; anything else builds the root's nodes again.
      The old `widgets.set_text(widget, part, text)` for widget files is now
      `set_part_text`. The Apartment's crosshair and prompt (Hands) are made from
      code; `hands.widget.ron` is gone.
- [x] **Part 2: screen widgets at the screen's size** (the decision below): screen
      roots, World Settings' screen widgets and `widgets.show` draw into a picture of
      their own the size of the window (game) or viewport (editor), on top of the 3D
      picture; the mouse in that picture's pixels. Built as the **screen**
      (`NosRenderTarget::screen`, drawn by a `NosScreenCamera`): the window's or
      viewport's real pixels whatever the render scale, the 3D picture stretched
      over it sharp, the widgets drawn on top; the game's window and the editor's
      viewport show it, and F12 / `--screenshot` save it, widgets included. The
      VHS look's writing stays with the 3D picture (a post-process of the camera,
      as Unreal's run before the upscale; the same on a security camera), so at a
      low render scale it's chunky like the tape; sharp writing is a widget, as
      the Apartment's camcorder is.
- [x] **Part 3: in a level and on a camera**: `widgets.create_on_panel(object)` on a
      level object "Panel" (size, lines, glow), `create_on_camera(camera)` over a
      placed camera's picture; the use key on a panel's button reaches `on_clicked`.
      Built as: the placed object **Panel** (was "Widget"; older level files still
      load; Add > Things > Panel, Details > Panel), whose code-made roots are laid
      out in its own pixels (Unreal's widget component draw size); camera roots in
      480-line design pixels, over the camera's picture and its VHS look. The
      engine's own "E presses a placed widget" is gone (rule 13): a general pointer
      for panels, `widgets.aim_pointer(start, end, ignore)`, `press_pointer`,
      `release_pointer` (Unreal `UWidgetInteractionComponent`, `PressPointerKey`,
      `ReleasePointerKey`), in Rust, the C API (`NOS_API_VERSION` 14) and C++; the
      Apartment's `Hands` aims it where the player looks and E presses it (the
      keypad works through it). Used for the keypad and CCTV in part 4.
- [x] **Part 4: the rest of the looks and controls, and the Apartment in C++**, in two
      (split 2026-12-13):
  - [x] **4a: the engine's remaining looks and controls.** Text outline
        (`widgets.set_outline(text, size, colour)`, Unreal `FFontOutlineSettings`),
        box edge and corners (`set_edge`, `set_corners`, the brush's
        `OutlineSettings`), button colours (`set_button_colours`, `FButtonStyle`);
        check box, slider and text box as `WidgetType`s with `set_checked` /
        `is_checked`, `set_value` / `value` / `set_range`, `set_hint` /
        `set_max_length` / `text`, and value callbacks `on_check_changed`,
        `on_value_changed`, `on_text_changed`, `on_text_committed` (Unreal
        `OnCheckStateChanged`, `OnValueChanged`, `OnTextChanged`,
        `OnTextCommitted`; what the player did is kept in the element, so a root
        drawn again keeps it); over time, changing what's drawn, never building it
        again: `set_opacity`, `set_translation` (Unreal `SetRenderOpacity`,
        `SetRenderTranslation`), `play_blink`, `play_fade`, `play_move` with an
        `Ease`, `stop_animations`, `is_animating` (Unreal widget animations,
        `PlayAnimation`, `StopAllAnimations`, `IsAnyAnimationPlaying`). In Rust, the C API
        (`NOS_API_VERSION` 15, a class event `on_changed`) and C++ (`nos::Ease`,
        `nos::Vec2`). `on_text_committed` says how (`TextCommit::Enter`,
        `FocusLost`, `Escape`, Unreal `ETextCommit`); while a text box is typed in
        the game reads no keys (`input`, the player), as Slate gives a focused text
        box the keys. A hidden Panel (it or what it's on `Visibility::Hidden`) is no
        longer aimed at by `widgets.aim_pointer`, as Unreal's hidden widget
        components get no hits.
  - [x] **4b: the Apartment's widgets rebuilt in C++**, in two (split 2026-12-13):
    - [x] **4b-1: keypad, camcorder and battery, CCTV overlay, storage notice.** Each
          made by its class from code, its `.widget.ron` gone, and shot beside how it
          looked before (pixel for pixel the same): `Keypad` makes its display and
          keys on its own Panel (`create_on_panel`; sizes halved, as the old file's
          480-line design was drawn on the 240-line panel), each key's `on_clicked`
          types it, still pressed with E through Hands' pointer; `Camcorder` makes
          label, REC (the dot with `play_blink`), clock (`set_text`, in place), date
          and the battery over the view (`create_on_screen`; fields `label`, `start`,
          `date`); a new `CctvOverlay` on the Storage Camera blinks "MOTION" over its
          picture (`create_on_camera`; sizes times 2.4, as the file's were for 200
          lines); a new `Notice` on the Storage Notice panel writes `title`, `text` (now `lines`, an array: item 19 part 7b) and
          `signed_by` (fields set in the level). Panels and cameras no longer show
          them in the editor without Play (as a widget made in C++ at begin play in
          Unreal).
    - [x] **4b-2: the options menu**, replacing `options.widget.ron`, the last
          widget file. First the engine's **input modes** (decided 2026-12-14: here,
          not with item 18): `input.set_mode(InputMode::Game / GameAndWidgets /
          Widgets)`, `input.mode()`, `input.set_mouse_cursor_visible`,
          `input.is_mouse_cursor_visible` (Unreal `APlayerController::SetInputMode`
          with `FInputModeGameOnly` / `GameAndUI` / `UIOnly`, `bShowMouseCursor`) and
          `input.release_held_keys` (Unreal `FlushPressedKeys`), in Rust, C
          (`NOS_API_VERSION` 16, `NOS_INPUT_MODE_*`) and C++. `Game` is what play
          was: the mouse taken, Esc frees it, a click takes it back; the other two
          free it for widgets and no click takes it; `Widgets` keeps every key from
          the game (input group, the player, the flashlight). A change of mode, and
          the end of typing in a text box, let go of the keys held (they stay up,
          keyboard repeat too, until pressed again). Then `ScreenOptions` makes the
          menu from code: Tab opens it (mode `Widgets`, cursor shown), FULL SCREEN
          and VSYNC check boxes, a RENDER SCALE slider, an FPS LIMIT text box (Enter
          or a click elsewhere uses it), a WINDOW SIZE list of the monitor's sizes,
          BACK closes it; each change applied and saved through `settings`. The keys
          (Alt+Enter, F10, F11) work as before while it's closed.
- [x] **Part 5: the old system removed**: the Widget Designer, `.widget.ron` files,
      `WidgetLibrary`, World Settings' screen widgets, cameras' widget setting,
      placed widget files, `widgets.show` / `hide` / `set_part_text`; the manual's
      Widget page rewritten for code (its widget-file examples, the camcorder,
      notice, cctv and keypad files, the Panel's `path` and the camera's `widget`,
      go; the Apartment no longer has any). Then item 16 is ticked. Done: also the
      named animations of widget files (`WidgetPlayer`), `Widget::load` / `save`,
      the `Widget` element (a widget file inside another), the Content Browser's
      Widget asset type and New Widget, `--widget`, and `on_event("Clicked <name>")`
      from a placed file's controls; `NOS_API_VERSION` 17. Older level and prefab
      files with `screen_widgets`, a Panel's `path` or a camera's `widget` still
      load, those skipped.

**Units, in one place** (for the rewritten Widget page): sizes and positions in a
root on a **Panel** (`create_on_panel`) are the panel's own pixels, its Sharpness
lines high (240 by default); in a root over the **screen** (`create_on_screen`) or a
**camera's picture** (`create_on_camera`) they are design pixels of a 480-line
picture, scaled to the picture's real height (the screen's at its own size, a
camera's 144 lines at the normal sharpness).

**Decided by the user (2026-12-13): screen widgets are drawn at the screen's own size**, as
Unreal draws UMG and Slate at the window's resolution whatever
`r.ScreenPercentage` is: a low render scale makes only the 3D picture's pixels big,
never the writing. They keep their share of the screen (sizes in pixels of a
480-line picture, scaled by the screen's height). A game that wants chunky widget
pixels uses a pixel font and whole design pixels. Widgets on a panel in the level or
on a camera's picture are part of that picture and stay at its size. Built in part 2.

## 1. Building blocks, made from code
- [x] Elements: text, image, box (background, edge, round corners), button, progress
      bar, spacer; panels that hold others: canvas (anchors), horizontal and vertical
      box, overlay, grid (`UTextBlock`, `UImage`, `UBorder`, `UButton`, `UCanvasPanel`…)
      (all made from code in part 1, `WidgetType`; a box's edge and corners from
      code, and check box, slider and text box, in part 4a)
- [x] Layout: anchors (centre really centres), alignment, offset, padding, size to
      content, fill, fixed size, in pixels of a 480-line picture (`set_anchor`,
      `set_position`, `set_size`, `set_alignment`, `set_padding`, `set_gap`,
      `set_columns`; item 16 part 1)
- [x] Looks: colours, pixel fonts from `assets/`, outline and shadow on text, no
      smoothing (`set_colour`, `set_font`, `set_shadow`, part 1; `set_outline`,
      `set_edge`, `set_corners`, `set_button_colours`, item 16 part 4a)
- [x] Each element has a handle (an entity, `u64` in C++); children are added to a
      parent: `widgets.add(parent, WidgetType::Text, "Prompt")`,
      `widgets.remove(handle)` (`CreateWidget`, `AddChild`, `RemoveFromParent`)
      (item 16 part 1)
- [ ] Later (found in item 48 part 3b1): a text in a Fill column of a vertical box
      is measured as if wrapped word by word, so its row is many lines tall (the
      Apartment's CONTROLS hints work round it with a fixed 15-pixel height,
      `ScreenOptions.cpp`); measure it at the column's width, as UMG's
      `UTextBlock` with auto-wrap off does, then drop that fixed height
## 2. Where widgets show
- [x] Screen space: a root over the player's view (`widgets.create_on_screen(z_order)`,
      item 16 part 1; at the screen's size in part 2)
- [x] World space: a root on a panel in the level, lit or glowing; a level object
      "Panel" (size, lines, glow) that game code fills (`widgets.create_on_panel`,
      item 16 part 3)
- [x] On a camera: a root over a placed camera's picture (`widgets.create_on_camera`,
      item 16 part 3)
- [x] Looking at a world-space button and pressing the game's use key clicks it: the
      game aims a pointer and presses it (`widgets.aim_pointer`, `press_pointer`,
      `release_pointer`); the click reaches the button's `on_clicked` function
      (item 16 part 3)
## 3. Changing them while playing
- [x] `set_text`, `set_colour`, `set_visible`, `set_image`, `set_layout` by handle,
      or by name under a root (UMG bindings): by handle, and `widgets.find(root,
      name)` (item 16 part 1)
- [x] Simple animations from code: blink, fade, move over time (`play_blink`,
      `play_fade`, `play_move`, `set_opacity`, `set_translation`, item 16 part 4a)
- [x] Events back: a button sends an event to the actor that made it (`OnClicked`):
      `widgets.on_clicked(button, function)`, a function of that actor (item 16 part 1);
      check boxes, sliders and text boxes too (`on_check_changed`,
      `on_value_changed`, `on_text_changed`, `on_text_committed`, part 4a)
## 4. Removing the old designer, every function in C++
- [x] The Widget Designer, `.widget.ron` files, `WidgetLibrary` and the editor's
      widget screens removed; World Settings' screen widgets and the cameras' widget
      setting go too (game code shows them) (item 16 part 5)
- [x] The Apartment rebuilt in C++: crosshair and prompt (Hands), keypad (Keypad),
      camcorder and battery (Camcorder), CCTV overlay (CctvOverlay), the storage
      notice (Notice), the options menu (ScreenOptions) (item 16 parts 1, 4b-1, 4b-2)
- [x] Manual page "Widgets" rewritten for code (rule 8); every function in C++ in the
      same commit (rule 11) (item 16 part 5)
## 5. Screen effects (post-process materials)
### Roadmap item 20 in parts (planned 2026-12-15)
Each part builds, passes the tests and leaves the Apartment and editor working.
- [x] **Part 1: screen effects from code.** (done 2026-12-15) A game's `.wgsl` file (its `assets/`)
      with a `Settings` struct (its named settings, a default after `// =`), run
      over a camera's picture after tonemapping, in the order added, mixed in by a
      weight: `screen.add_effect(camera, shader, weight)`, `remove_effect`,
      `set_effect_value`, `effect_value` (Unreal `UCameraComponent::AddOrUpdateBlendable`,
      `RemoveBlendable`, `UMaterialInstanceDynamic::SetScalarParameterValue` /
      `GetScalarParameterValue`), on the player's view or a placed camera, in Rust
      and C++. The Apartment's Storage Camera gets its tape look from its own
      `Shaders/VHS.wgsl` through CctvOverlay, which also writes the label, REC,
      clock and date (the level's camera `vhs` setting off).
- [x] **Part 2: Details: a camera's Post Process Materials.** (done 2026-12-15) A
      Camera's Post Process section: an array of a weight and a shader picker,
      each element's `f32` settings under it with their `///` tooltips (only
      changed ones saved), kept in the level (`SecurityCamera::effects`), on its
      picture in the editor and while playing (code changes them until Stop); a
      Shader asset kind (`.wgsl`) for the Content Browser and class fields
      (`AssetKind::Shader`, `NOS_API_VERSION` 28). The Storage Camera's tape look
      is now its own Post Process Material, so the editor's CCTV TV shows it.
- [x] **Part 3: Post Process Volume.** (done 2026-12-15) A box placed in the
      level (Add > Effects > Post Process Volume) whose Post Process Materials
      work on a view inside it: the player's view, the editor's viewport and
      placed Cameras, faded in over its Blend Radius, times its Blend Weight,
      by Priority (higher later), Enabled, Infinite Extent (Unbound); the
      camera's own effects over them, one shader blended rather than drawn
      twice; saved in the level, its box drawn in the editor. The Apartment's
      storage room has one (`Shaders/Vignette.wgsl`, subtle). Where blending
      differs from Unreal: a volume's partial amount (blend distance times
      Blend Weight) scales its effect's weight, the mix of its picture over
      the one before; Unreal draws a partly-weighted material at full strength
      with its parameters lerped (`OverrideBlendableSettings`). A camera's own
      effect of a shader a volume has takes the volume's place in the order.
- [ ] A volume changed from game code: its Enabled, Blend Weight, Priority and
      Post Process Materials (Unreal: `APostProcessVolume` `bEnabled`,
      `BlendWeight`, `Priority`, `Settings`, writable from Blueprint and C++),
      e.g. fading a volume's weight in during a scare; in Rust and C++.
- [x] **Part 4: hot reload.** (done 2026-12-15) The editor watches the game's
      files (Bevy's `file_watcher`; a game made with `default_plugins` doesn't):
      a shader saved is checked as the renderer will compile it
      (`check_effect_shader`: compiles with its imports, `fragment`, its inputs
      and colour, bindings 0 to 3), then drawn again with its settings read
      again. An effect's own file with a mistake isn't handed to the renderer:
      the last version that worked stays on screen and Details says what's
      wrong, with its line (Unreal keeps the last compiled material). Not
      covered: a game module the effect imports (`#import` of the game's own
      file) is read live by the renderer, which compiles it again on save
      whatever the check says. A compile error there is caught (the effect
      just isn't drawn), but a wrong binding in it still crashes the editor:
      Bevy 0.16 creates the pipeline with no error scope, so wgpu's default
      handler panics. Where we differ: Unreal compiles on Apply in its
      Material Editor; a shader here is written in any text editor and
      compiled when saved.
- [ ] A drawn effect safe from its imports too: the drawn copy keeps its own
      copies of the game modules it imports (checked with it), or the editor
      logs wgpu's uncaptured errors instead of panicking.
- [x] **Part 5: vector settings.** (done 2026-12-15) `vec2` to `vec4` settings set
      from code (`screen.set_effect_vector` / `effect_vector`, Unreal
      `SetVectorParameterValue` / `GetVectorParameterValue`, `NOS_API_VERSION` 29)
      and Details (X / Y / Z / W boxes); a `vec3` / `vec4` marked `// colour`
      (`// colour = 1, 0.8, 0.6`) is a colour, a swatch with the colour picker,
      written as a picker shows it (sRGB) and given to the shader linear. Saved
      only when changed (`vectors`, beside `values`); volumes blend them number
      by number. The Apartment: the storage room's vignette edges a cold blue,
      the Storage Camera's tape a security-camera green.
- [x] **Part 6: the engine's VHS look removed.** (done 2026-12-15) `render/vhs.rs`
      and `vhs.wgsl`, cameras' `vhs` setting (a level that still has one loads,
      the setting skipped), `screen.set_vhs` and Details' VHS section. It was
      never in the C API, so `NOS_API_VERSION` stays 29.
- [x] A shader file in `assets/` (`.wgsl`) with named settings, run over a camera's
      picture (Unreal: post-process material) (item 20 part 1)
- [x] Put one on the player's view, on a placed camera, or on everything inside a box
      in the level (Unreal: Post Process Volume) (from code on a camera: part 1;
      the box: part 3, done)
- [x] Settings changed from Details and from code (from code:
      `screen.set_effect_value`, part 1; Details: part 2; vectors: part 5)
- [x] Hot reload: change the shader file, see it without restarting (part 4)
## 6. The VHS look out of the engine
- [x] The crosshair and "[E] Open" are the Apartment's own (its `Hands` class)
- [x] The VHS look rebuilt in `test_level/`: a post-process shader, a "Camcorder"
      widget made from code and a class that runs the clock. `render/vhs.rs` and the `vhs` setting
      of cameras removed from the engine (item 20 parts 1 and 6)
