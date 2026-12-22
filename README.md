# Nostic Engine

A game engine for **PS2-era looking first / third person games**, built on
[Bevy](https://bevyengine.org) (Rust), with an editor that works the way **Unreal users** expect.

The goal: short first-person horror games in the style of *Alternate Watch* and
*The Gretlow Tapes*, with an old school look.

* **[`docs/CODING.md`](docs/CODING.md)**: how to write your game's classes
* **[`docs/manual`](docs/manual/README.md)**: instruction manual, every function
  your game code can call, with examples
* **[`docs/FEATURE_COMPLETE.md`](docs/FEATURE_COMPLETE.md)**: what's done and
  what's missing for such a game
* **[`docs/ROADMAP.md`](docs/ROADMAP.md)**: what's next

## The test level

![The editor with the test level open](docs/images/editor-2026-12c.png)

The editor: Scene with the level's objects in folders, the level with the
lights, sounds and the security camera shown as lines, Properties of the
selected sofa, and the Asset Tray with pictures of the assets.

`assets/levels/Apartment.level.ron`, which grows with each feature. Pictures
straight from the engine at 1280x720: per-vertex lighting baked by
the engine, 16-bit colour with dither, fog, nothing touched up afterwards.

| | |
|---|---|
| ![Living room and kitchen](docs/images/apartment-overview-2026-12b.png) | ![Sofa under the neon sign](docs/images/apartment-neon-2026-12b.png) |
| Living room and kitchen, lit by the neon sign and tube lights | Neon light baked into the walls and sofa |
| ![Kitchen](docs/images/apartment-kitchen-2026-12b.png) | ![Security monitor](docs/images/apartment-cctv-2026-12b.png) |
| Kitchen under a fluorescent strip | A security camera in the storage room, live on a monitor |
| ![Bedroom](docs/images/apartment-bedroom-2026-12b.png) | ![Woods outside the window](docs/images/apartment-window-2026-12b.png) |
| Bedroom by the bedside lamp | Rain on wet grass and dark woods outside the window, the night sky through a gap in the trees |

### Per-vertex vs per-pixel

The same level and the same placed lights, lit both ways (Project Settings >
Rendering > Lighting Method, or the viewport's View Mode to compare):
**per-vertex** on the left, the PS2 way and the default, with light and
shadows baked into the vertices; **per-pixel** on the right, real-time lights
with highlights, the sofa's normal and roughness maps, a share of each
lamp's light bounced back from the room, real-time shadows, and the effects:
tone mapping, bloom around the neon, ambient occlusion in the corners and
volumetric fog, the moonlight's shaft through the window from a gap in the woods
outside (tone mapping on,
the others at Medium, as they start). Straight from the editor's viewport, scaled down to 480 px wide.

| Per-vertex | Per-pixel |
|---|---|
| ![Living room, per-vertex](docs/images/lighting-living-per-vertex-2026-12.png) | ![Living room, per-pixel](docs/images/lighting-living-per-pixel-2026-12.png) |
| ![Kitchen, per-vertex](docs/images/lighting-kitchen-per-vertex-2026-12.png) | ![Kitchen, per-pixel](docs/images/lighting-kitchen-per-pixel-2026-12.png) |
| ![Bedroom, per-vertex](docs/images/lighting-bedroom-per-vertex-2026-12.png) | ![Bedroom, per-pixel](docs/images/lighting-bedroom-per-pixel-2026-12.png) |
| ![Neon sign, per-vertex](docs/images/lighting-neon-per-vertex-2026-12.png) | ![Neon sign, per-pixel](docs/images/lighting-neon-per-pixel-2026-12.png) |
| ![Window, per-vertex](docs/images/lighting-window-per-vertex-2026-12.png) | ![Window, per-pixel](docs/images/lighting-window-per-pixel-2026-12.png) |

Camera spots (`--camera x,y,z,turn,tilt`, with `--lighting per-vertex` or
`per-pixel` and `--screenshot`): living room `-3.2,1.7,1.6,-90,-10`, kitchen
`-2.0,1.65,-0.6,0,-12`, bedroom `3.0,1.7,3.6,0,-12`, neon sign
`-1.1,1.55,1.6,-90,2`, window `0.4,1.6,0.6,130,-8` (with the Player hidden in
Scene, as its stand-in is in the way).

### Baked per pixel (lightmaps)

Lit per pixel, Build > Bake Lighting bakes the Baked lights into lightmaps, with
soft shadows and light bounced off the walls, and into light probes that light
what moves; once baked they cost nothing while playing, and only the Dynamic
lights (the flashlight, the flickering kitchen tube and TV, the moonlight) stay
real time. The living room from the same spot, the same settings as above:

| Per-vertex | Per-pixel, live | Per-pixel, baked |
|---|---|---|
| ![Living room, per-vertex](docs/images/lightmaps-living-per-vertex-2026-12.png) | ![Living room, per-pixel, live](docs/images/lightmaps-living-live-2026-12.png) | ![Living room, per-pixel, baked](docs/images/lightmaps-living-baked-2026-12.png) |
| Light baked into the vertices | Every lamp real time, with sharp shadows | Lamps from the lightmaps: softer shadows, the sign's light bounced onto the walls |

In the Apartment's game (a development build, 1600x900, the effects at High) a frame takes about
12 ms per vertex, 28 ms live per pixel and 20 ms baked per pixel.

## What's in it

| Feature | Where | Notes |
|---|---|---|
| Per-vertex (Gouraud) lighting | `nos_engine/src/render/` | Custom WGSL material; up to 8 dynamic lights evaluated per vertex |
| Lights placed in the level | `render/` | Point, tube (light bars, neon) and spot lights, each baked or dynamic, with or without shadows |
| Baked lighting in vertex colours | `render/` + `bake.rs` | Uses `COLOR_0` from Blender **or** the in-engine baker (soft shadows and one bounce of reflected light, via ray casts) |
| Sound | `sound/` | Placed sounds with attenuation, muffled by walls, random variation, groups, footsteps by floor |
| Lights from code | `actor/light.rs`, `actor/attach.rs` | A spot light drawn per pixel added to any object (`light.add_spot_light`), any light's settings changed while playing, attachments that catch up with a lag, the view arm's root at the eyes to attach to (`camera.arm_object`): the Apartment's `Flashlight` class is made from them |
| Baked light on moving objects | `object_light.rs` | Doors, characters and props pick up the room's light, with shadows |
| Dynamic shadows | `shadows.rs` | Blob shadows ray-cast to the ground and aligned to its normal (the classic PS2 approach) |
| PS2 framebuffer look | `render/` | the picture at the window's own size, or a lower render scale from `project.ron` (`rendering.render_scale`, 0.1 to 1, like Unreal's screen percentage) for the PS2's big pixels with a nearest upscale; screen widgets drawn sharp over it at the screen's own size, as Unreal's UI; RGB555 colour quantisation, 4x4 Bayer dither, per-vertex fog, no MSAA, no tonemapping |
| Blender import | glTF (`.glb`) | `StandardMaterial`s are auto-converted to the PS2 material, textures blocky up close, with mipmaps so they don't sparkle far away |
| Skeletal animation | `anim/mod.rs` | `AnimatedModel` loads every clip in a glTF by name; `PlayAnimation` cross-fades |
| Mixamo import | `tools/blender/mixamo_to_glb.py` | Merges a character + any number of animation FBXs into one `.glb` with named clips |
| Sequencer | `anim/sequence.rs` + editor | Object & bone transform tracks, keyframes, scrub/play, save/load RON, convert to `AnimationClip` |
| Bake clip → editable keys | `SkeletonBakeJob` | "Bake to control rig": samples a clip per frame into one track per bone, then you hand-edit on the timeline |
| Video textures | `video.rs` | `VideoScreen` on any mesh (e.g. a TV). Test pattern built in; real files with `--features video-ffmpeg` |
| First / third person controller | `player.rs`, `character.rs` | Capsule that slides along walls, walks slopes, climbs steps and jumps, told by game code (`motion.add_input`, `movement.jump`); the view on an arm from the eyes (`camera.set_arm_length`: 0 is first person) that pulls in on walls. The keys are the game's (the Apartment's `PlayerCharacter`) |
| Collision | `physics.rs` | `avian3d`. Level meshes get exact static colliders automatically while playing. Crates, barrels and any object with **Physics** on fall and can be pushed |
| Actor classes | `actor.rs` + `test_level/src` | Write classes like in Unreal C++, in C++ or Rust (`on_begin`, `on_tick`, `on_event`, members grouped by system: `transform.location()`, `tags.has`), built on `nos::Pawn` or `nos::Character`. Their fields (numbers, true / false, text, sounds, and arrays of them) are editable in Details. The test level's are C++ (`include/nos/actor.hpp`) |
| Sky and clouds | `render/sky.rs` | Objects in the level: gradient or panorama, stars, moon or sun, lightning, volumetric clouds, in PS2 colours |
| Crosshair and prompt | `hud.rs` | A dot, and "[E] Open" when you look at something you can use |
| Particles | `particles.rs` | Emitters as objects in the level; they also run while editing |
| Editor | `crates/editor` | Menu bar and main toolbar as Unreal's (Save, Selection Mode, Quick Add, Play/Stop), and as tabs that dock, float and close: Outliner, Details, World Settings, Content Browser, Sequencer, game-res viewport with UE-style RMB fly cam |

## Layout

```
Cargo.toml                 workspace
crates/nos_engine/         runtime (use this from your game)
  src/render/              PS2 material + shader, render target, glTF conversion
  src/bake.rs              vertex light baker
  src/object_light.rs      baked light for things that move
  src/shadows.rs           blob shadows
  src/video.rs             video textures
  src/anim/                glTF/Mixamo animation, sequencer, clip baking
  src/physics.rs           level collision (avian3d)
  src/actor.rs             actor classes, events, timers
  src/character.rs         Pawn and Character
  src/player.rs            FPS / TPS controller
  src/testing.rs           play levels in tests, without a window
  src/demo.rs              test level
crates/nos_derive/         #[derive(ClassFields)] for Rust classes: field kinds, /// comments as tooltips
crates/nos_header_tool/    build-time tool: a C++ game's /// field comments as tooltips (as Unreal's header tool)
crates/nos_build_tool/     builds a game's C++ with CMake, for the editor and scripts
crates/editor/             the editor: opens any game with `--project`, or none
crates/nos_game/           the game exe: runs any game on its own, without the editor
test_level/                the Apartment, made like a game using the engine (rule 9); the engine never names it
  project.ron              its settings; `--project test_level` opens it
  src/                     its classes (Door, Stalker…), in C++
  tests/                   its automatic tests (the only Rust there)
  assets/                  Meshes/ and Textures/ per room, Lights/ Sounds/ Characters/ Events/, levels/ videos/ sequences/
  tools/                   Blender scripts that make its furniture and textures
tools/blender/             general Blender helper scripts
docs/                      coding guide, goal, roadmap, session log
```

## Getting started

### 1. Install Rust and system deps

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
# Debian/Ubuntu (WSL included):
sudo apt install pkg-config libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev
```

**WSL note:** under WSL the editor renders on the **CPU** (llvmpipe): Ubuntu's
Mesa has no Vulkan-on-D3D12 driver. Use WSL for coding, Windows for testing.

### Windows (real GPU)

1. `winget install Rustlang.Rustup` (or rustup-init.exe from rustup.rs).
2. Visual Studio (Build Tools or Community) with **Desktop development with
   C++**, including the **MSVC x64/x86 build tools** and a **Windows SDK**.
3. Clone and run:
   ```powershell
   git clone https://github.com/n7z2/nostic-engine.git
   cd nostic-engine
   .\run
   ```
   The first build takes 10 to 15 minutes.

If linking fails with `LNK1104: cannot open file 'msvcrt.lib'`, either add
the MSVC build tools and Windows SDK components in the Visual Studio
Installer, or run cargo from **Developer PowerShell for VS**. The second fix
covers Visual Studio versions newer than Rust's auto-detection.

Day to day, keep the repo on a Windows drive (e.g. `D:\code\nostic-engine`,
which WSL sees as `/mnt/d/code/nostic-engine`). Both sides then share the same
files, so there's nothing to push or pull between coding and testing:

| | Windows terminal | WSL terminal |
|---|---|---|
| Editor (with the Apartment) | `.\run` | `./run.sh` |
| Game, no editor | `.\run game` | `./run.sh game` |
| Editor with no game | `.\run engine` | `./run.sh engine` |
| Unit tests | `.\run test` | `./run.sh test` |

`./run.sh` starts the *Windows* build from WSL. `./run.sh wsl` builds and runs
the editor inside WSL instead (CPU rendering, needs the apt packages above); its
build goes to `~/.cargo-target`, apart from the Windows one.

### 2. Run

```bash
cargo build                                        # the engine and its tools
cargo run --bin nos_build_tool -- test_level       # the Apartment's C++ (run.cmd does these two itself)
cargo run --bin editor -- --project test_level     # the editor, with the Apartment
cargo run --bin nos_game -- --project test_level   # the game, no editor
cargo run --bin editor                             # the editor with no game
```

`--project` takes any game's folder: its `project.ron`, `assets/`, C++ and `Binaries/`.

The first build takes a few minutes (Bevy is big); after that it's quick.

### 3. Import from Blender

1. Model low-poly, with **enough vertices where you want lighting detail**.
   Vertex lighting can only change at vertices.
2. Optional: bake lighting into a **Color Attribute** in Blender (Cycles →
   Bake → target *Active Color Attribute*). The engine treats vertex colours
   as baked light. Or just set the object's **Mobility** to *Static* in Details (Transform) and choose
   **Build > Build Lighting Only**.
3. File → Export → glTF 2.0 (`.glb`) into a folder in your game's `assets/` (here `test_level/assets/`).
4. In the editor: drag it from the Content Browser into the level. For characters,
   right-click it → **Place animated**.

### 4. Mixamo

```bash
blender --background --python tools/blender/mixamo_to_glb.py -- \
  ~/Downloads/ybot.fbx ~/Downloads/idle.fbx ~/Downloads/run.fbx \
  -o test_level/assets/Characters/ybot.glb
```

Place it as *animated*. Its clips show up in the Details panel with **Play**
and **Bake → Sequencer** buttons.

### 5. Video on a TV

The demo level (File → New Demo) has a TV showing a test pattern. For real video:

```bash
sudo apt install libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libavdevice-dev clang
cargo run --bin editor --features editor/video-ffmpeg -- --project test_level
```

Drop an `.mp4`/`.webm` in `test_level/assets/videos/`, then drag it from the Content Browser into the level.

### 6. Compare texture sharpness

```bash
python3 test_level/tools/make_texture_test.py path/to/blender   # once, about 40 MB
cargo run --bin nos_game -- --project test_level --level test_level/assets/levels/TextureTest.level.ron
```

The same room with textures of 5, 10 and 22 pixels per cm. **1 / 2 / 3** switch
rooms. To compare at a PS2's resolution, press **F10** in the game for the next
render scale (0.4 is about 448 lines at 1080p; the project's default is
`render_scale` in `test_level/project.ron`). **Alt+Enter** switches between a
window and borderless full screen, **F11** goes through window sizes, and **Tab**
opens the options menu (full screen, vsync, render scale, frame limit, window size;
BACK closes it); the game keeps your choice in `%LOCALAPPDATA%\Apartment\user_settings.ron`.
`--window 1280x720` opens the game or editor at a size in pixels; the game's
`--user-settings file.ron` uses another settings file, and `--screenshot out.png
[--frames N]` saves its window and quits. Runs that take a picture stay hidden and
silent and leave the mouse alone; `--unattended` does the same for any other run.

## Editor controls

| | |
|---|---|
| RMB + WASD / Q E | fly (scroll = speed, Shift = fast) |
| Menu bar | As Unreal's: File, Edit, Window, Tools, Build, Select, Actor, Help, each line with its shortcut at the right |
| File menu | New Level > Empty Level (Ctrl+N) / Demo Level, Open Level, Save Current Level (Ctrl+S), Save Current Level As (Ctrl+Alt+S). Levels live in the game's `assets/levels/*.level.ron`, and the last one reopens on startup (else the first there, else an empty one). Opening another one or closing asks about unsaved changes. After a crash the editor offers the last copy, at most a minute old |
| Tabs and Window menu | Every panel is a tab, as in Unreal: drag it into another tab stack, beside one, or out into a window of its own; its X closes it. **Window** opens a panel again where it was, **Window > Load Layout > Default Editor Layout** puts all back. The layout is yours, kept in the game's `.editor/EditorLayout.ron` |
| Details → Actor class | attach a class from the game's code (`test_level/src`) and set its fields, named as Unreal names properties (`signed_by` is **Signed By**, or as the class says: the Door's `hinge` is **Hinge Offset**). The `///` comment above a field is its tooltip (read by the engine's header tool from C++ headers as the game builds, by `#[derive(ClassFields)]` in Rust). What else the class says about a field (`f.add(...)` in C++, `fn fields` in Rust, as Unreal's `UPROPERTY` meta) shows: its tooltip over its name, its unit after its number (`4.5 m`, `140.0°/s`), its limits (what's dragged, typed or pasted stops there), an asset picker for a text that names a sound, texture, video or model, and an edit condition: greyed out (or hidden) while another true / false field is off, as Screen Options' **start rebinding**, hidden unless **start open** |
| Details → Transform | Location (m), Rotation (°), Scale with its lock (Preserve Scale Ratio: one axis changes the others in proportion); **Mobility**: Static (baked light and shadows, never moves) or Movable (lit live, can move and simulate physics) |
| Details → right-click | on a setting: **Copy**, **Paste**, **Copy Display Name**, **Reset to Default** (the value as text on the clipboard, `1.5`, `(1.0,2.0,0.0)`, `"Door"`); on a section's title: **Copy All**, **Paste All** (a `Name=value` line per setting, pasted by name). Scale's lock doesn't apply to a paste or reset |
| Details → numbers | drag a number's box, or its setting's name (one number only; Shift: ten times faster, Ctrl: ten times slower, as Unreal's), left and right; click it to type a value or a sum (`2*1.5`, `(1+2)/4`, `2^3`) or another unit of the same kind (`50 cm` in metres, `1 rad` in degrees, `500 g`, `250 ms`): it counts on Enter or when you click away, Esc keeps the old value. Each value shows its unit (m, °, kg, s, m/s, %) |
| Details → assets | a texture, sound, video or model is chosen as in Unreal: its thumbnail (click a sound's to hear it), and a dropdown with **Copy**, **Paste**, **Clear** and a search box over the assets of that kind, each with its thumbnail; under it **Use Selected Asset from Content Browser** (the arrow) and **Browse to Asset in Content Browser** (the magnifying glass). A model's **Model** (Model section) swaps its file |
| Details → objects | a setting that names another object (TV → Camera, or a class's field naming one, as the Keypad's door) is chosen as in Unreal, never typed: a dropdown with **Copy**, **Paste**, **Clear** and a search box over the level's objects of that kind (a class's field may take only objects of one class: the Keypad's door, only Doors); beside it **Use Selected Actor from the Level** (the arrow: another object of that kind selected too), **Select Actor in the Level** (the magnifying glass) and the eyedropper, **Pick Actor from scene**: then click the object in the viewport or the Outliner (the mouse says what a click would pick; Esc gives up). Objects are kept by name in the level: renaming one (Outliner, or Details' name box on Enter) renames what names it too, in the same undo step; a name the level has no object for shows in orange |
| Details → arrays | a list (an object's **Tags**, or a class field that's an array: `std::vector<float>` / `<int>` / `<bool>` / `<std::string>` in C++, `Vec<T>` in Rust, as Unreal's `TArray`, such as the Notice's **lines**) is shown as in Unreal: its row says **N Array elements**, **+** adds one at the end, the bin removes all; under it a row per element, **Index [ 0 ]**, **Index [ 1 ]**..., with its value (a tag counts on Enter or when you click away, Esc keeps the old one), a dropdown with **Insert**, **Delete** and **Duplicate**, and a handle on the left to drag it to another place (Esc gives up). Right-click on the array or an element: Copy, Paste, Reset to Default. With several selected that have the same tags, they all get the main one's as they are; otherwise the tags taken off or added are |
| Details → Physics | **Simulate physics**: it falls and can be pushed while playing; Stop puts it back. Mass, gravity, friction, bounciness, locks, hit sound. **Solid** off: you walk through it |
| Details → colours | every colour (a light's, a material's, the sky's and clouds', particles', and World Settings' ambient, sun and fog) is a swatch that opens the **Colour Picker**, as Unreal's: a colour wheel with Saturation and Value bars, **Old** and **New**, R / G / B (and A where the value has one) and H / S / V sliders with number boxes, **Hex Linear** and **Hex sRGB**, an eyedropper (click in the viewport to take that pixel's colour) and a bar of saved colours (drag Old or New onto it; double-click one to use it; kept in `.editor/ColourThemes.ron`). What's chosen shows at once; **OK** (or closing the window) keeps it as one undo step, **Cancel** or Esc puts the colour back with nothing to undo. Not modal, as Unreal's: the viewport, Outliner, Details and shortcuts work while it's open; selecting another object cancels it, Ctrl+Z cancels it and then undoes, Ctrl+S keeps the colour (as OK) and saves |
| Details → Material | colour, see-through, texture, tiling, glow. Or drag a texture from the Content Browser onto the object |
| Details → Shape | size and kind of a shape |
| Outliner | Everything in the level, in folders. Folder button or right-click: new folder; drag things in. F2 or double-click renames. **⋮ > Sort loose objects** files the rest by kind |
| Content Browser | Ctrl+Space (or the status bar's Content Drawer) shows and hides it: the Content Drawer slides up, a click elsewhere puts it away (or, with **Auto-hide**, moving the mouse off it); drag its top or right edge to size it; **Dock in Layout** keeps it as a tab, which Ctrl+Space then hides and shows. Drag a model, prefab, sound or video into the level, or double-click it (sounds play). Right-click to rename, move or place animated. Levels that use a moved asset are corrected, which Windows Explorer doesn't do |
| Status bar, toasts | As Unreal's: the Content Drawer on the left, **1 Unsaved** at the right (click: save the level; the level's name is in the window's title, `*` while unsaved). What happened (saved, lighting built, what went wrong) shows as a toast in the bottom right corner that fades away; work going on has a spinner until it ends. Toasts take no clicks or keys |
| Prefabs | Right-click an object or folder in the Outliner > **Save as asset**. It goes into the folder the Content Browser shows, with all settings, lights and sounds. Placing it makes a copy |
| Toolbar **Quick Add** (green +) | shapes, physics things, lights, sky and weather (volumetric clouds, rain, snow, mist), effects (smoke, fire, sparks, dust), sound, characters, gameplay |
| Click / Alt+click | select object / exact mesh. **Select** menu: Select All (Ctrl+A), Unselect All (Esc), Invert Selection (Ctrl+I) |
| Ctrl or Shift+click | select several, also in the Outliner (Shift: everything in between). Drag over the viewport: everything that fits in the box and isn't behind something. Ctrl+A: all. Move, delete, duplicate and Details then work on all of them |
| H / Ctrl+H | hide the selection while editing / show everything. The game and the baked light aren't affected. Also the eye in the Outliner, for whole folders too |
| Lock (Outliner) | can't be clicked in the viewport, moved or deleted. Good for walls and floors |
| End | drop the selection to the floor, or onto what is below it (Actor > Transform > Snap to Floor) |
| W / E / R | move / rotate / scale gizmo (viewport toolbar: World/Local, snapping steps, view modes, Top/Front/Side views, Show) |
| Viewport ☰ Options | Game View (G), Show FPS, **Screen Percentage** (what it is now, and the viewport's own Custom Override), **Preview Game Resolution**: the view in the game window's shape (black bars around it) and at the game's render scale, as the game will show it. The viewport is sharp at its own size otherwise. Kept in `.editor/viewport.ron` |
| F | focus selection |
| Ctrl+Z / Ctrl+Y (or Ctrl+Shift+Z) | undo / redo (also in the Edit menu) |
| Ctrl+D / Delete / F2 | duplicate / delete / rename |
| Build > Build Lighting Only (Ctrl+Shift+;) | bake the light of Baked lights on Static objects. Tools > Sound Volumes: the volume of each sound group |
| ▶ Play (Alt+P) | the main toolbar's: play in the editor viewport (its ⋮ menu: the play mode, Selected Viewport). Ctrl+S or the toolbar's disk saves the level. WASD, Shift run, Space jump, **E** use, **F** flashlight (the Apartment's `Hands` and `Flashlight`), mouse look (the Apartment's `PlayerCharacter`), **V** first/third person, **Esc** stop, **Shift+F1** frees the mouse (a click in the view takes it back). In the standalone game Esc frees the mouse and a click takes it back (the Apartment's `PlayerCharacter`); Tab's options menu rebinds the keys (CONTROLS) |
| Sequencer | select an object → move it → ◆ Key selected → move the playhead → repeat |

## Long-term plan

This is a **multi-month project**, built up in small, steady steps rather
than in one big push. The full feature list lives in
[`docs/ROADMAP.md`](docs/ROADMAP.md); progress is tracked there by ticking
checkboxes.

### How work is paced

* **One small, self-contained task per session.** Pick the next unticked
  item in the roadmap (or a piece of one), finish it, commit it.
* **Keep each session light.** Aim to use well under half of a day's
  AI-assistant budget (around 40%) per day, so there's always room for
  follow-ups, bug fixes and questions.
* **Leave the repo working at the end of every session.** It should build,
  and the roadmap and session log should be updated, so the next session can
  start cold without re-reading everything.
* **Prefer depth over breadth.** Finishing one feature properly beats
  starting three.

The order of the next steps is at the top of the roadmap.
[`docs/SESSION_LOG.md`](docs/SESSION_LOG.md) records what each session did.

## Why Bevy (and alternatives)

**Bevy (chosen):** Rust ECS that is fast and modular. It has a strong renderer
you can fully override (custom WGSL materials, render graph), glTF + skeletal
animation built in, hot reloading and good docs. The catch is that it has
**no official editor yet**, which is why this repo builds one with egui. Bevy
also makes breaking API changes every ~3 months, so pin versions and upgrade
on purpose.

Alternatives worth knowing:

* **Fyrox** (Rust) already ships an editor with an animation editor and
  scene tools. It's closer to "Unity in Rust" out of the box, but has a
  smaller community.
* **Godot 4** (C++/GDScript/C#) gives you a mature editor, animation tracks
  and good FBX/glTF import today. It's a great choice if the editor matters
  more than owning the engine. A PS2 look is a shader away (vertex lighting is
  a built-in material option).
* **C++ custom** (SDL3 + bgfx or Vulkan, Dear ImGui docking, ozz-animation,
  ufbx for direct FBX/Mixamo import) gives total control and is closest to
  Unreal's architecture, but takes far more work.

Useful Bevy crates to add as the project grows: `bevy-inspector-egui` (reflection-driven Details
panel), `egui_dock` (dockable/tabbed panels like UE), `transform-gizmo-bevy`
(viewport move/rotate/scale gizmo), `bevy_kira_audio` (audio), `leafwing-input-manager`
(input mapping and gamepads).

## Licence

The code is under the [MIT License](LICENSE). Downloaded assets keep their own
licences, listed in the `CREDITS.md` in their folder (such as
[the test level's sounds](test_level/assets/Sounds/CREDITS.md)).
