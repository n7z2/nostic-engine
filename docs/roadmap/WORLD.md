# World building (the Add menu)

Goal: everything you need to put a level together, inside and outside, is under
**+ Add**, as in Unreal's Place Actors panel and Quick Add menu (rule 15). The list is
in `crates/editor/src/add.rs`. Models come finished from Blender; this plan is about
what's placed around them.

What there is: shapes to block out rooms, skies, volumetric clouds, rain, snow and
mist, particle emitters, sound zones, lights, cameras, TVs, players and stand-ins,
helpers (invisible wall, empty), and the game's own classes under Custom Scripts.

## 1. Shapes
- [x] Cube, plane, sphere, cylinder, capsule, cone, ring, pipe, ramp, stairs
- [x] Wall with a door or window opening
- [ ] Spiral stairs, arch, curved wall, fence, railing
- [ ] Pipes and cables along a line you draw (Unreal's splines)
- [ ] Text in the world: signs, writing on a wall
- [ ] Decals: blood, dirt, posters on any surface (with decals' materials, a Decal kind: [Materials](MATERIALS.md), "Later (decals, part 6)")

## 2. Sky and light for the whole level
Unreal 5 lights a level with placed actors, not World Settings; we move to the same
([EDITOR.md](EDITOR.md) 5).
- [x] Night, dusk, day and storm, all adjustable; stars, moon or sun, lightning
- [x] A panorama picture as the sky
- [x] Directional Light: the sun or moon as an object you turn with the gizmo (item 38 part 1)
- [x] Sky Light: the light from the sky, also baked (item 38 part 1: our **Ambient Light**,
      a colour and brightness; taken from the sky's colours is Later in EDITOR.md)
- [x] Height fog as an object: thicker lower down, its colour from the sky (item 38 part 1)
- [ ] Skyboxes of six pictures
- [x] Time of day: sky and light change together, set on the Sky or from game code (roadmap item 28 part 3b, [Rendering](RENDERING.md) 7)

## 3. Clouds
- [x] Volumetric: height, thickness, cover, density, wind, colours
- [ ] Shadows of clouds on the ground
- [ ] Flying through them

## 4. Weather
- [x] Rain, snow, mist
- [ ] Rain stops at roofs and follows the player
- [ ] Wet ground, drops on the camera
- [ ] Thunder after lightning; weather that changes while playing

## 5. Particles
No Niagara-style graph of modules (see [EDITOR.md](EDITOR.md), "Left to Blender"):
emitters with settings, kept together in particle systems (roadmap item 50). Effects
can also be pictures in frames or animated meshes made in Blender, played by an emitter.
- [x] Emitter with smoke, dust, fire, sparks; everything adjustable
- [ ] Flipbook pictures (frames in one texture) and meshes from Blender as particles
- [x] Bursts, switched on and off by events and code (item 50 part 1: Burst, Gives off
      for, Repeats, Waits; `particles.activate` / `deactivate`)
- [x] Bounce off the floor (item 50 part 3b: an emitter's Collision, Bounce or Die, while playing)
- [ ] Trails
- [x] Attach to a moving object (item 50 part 1: `particles.spawn_attached`; a Particles
      component or attached object moves with its object already)

### Roadmap item 50 in parts (planned 2026-12-30)
The effects editor (Unreal: Niagara). What Unreal 5.8 has, as far as we know it: a
Niagara System asset holds emitters, each a stack of modules (spawn rate and bursts,
lifetime, velocity, colour, size and velocity scaled by curves over a particle's
Normalized Age, gravity, drag, curl noise, a sprite renderer); a Niagara Component plays
a system (Auto Activate, `Activate(bReset)`, `Deactivate`, `IsActive`); C++ spawns one
with `UNiagaraFunctionLibrary::SpawnSystemAtLocation` / `SpawnSystemAttached` (Auto
Destroy once it completes); emitters' Loop Behavior (Once / Infinite), Loop Duration and
Loop Delay; Event Handlers spawn particles in another emitter on a particle's death,
birth or collision; User Parameters are set from code (`SetVariableFloat`); the Niagara
editor shows the system in a preview viewport with a timeline, the emitters side by side
and their modules' settings in a details panel. Ours keeps the engine's emitter (its
settings, not a graph of modules), the PS2 look (squares facing the camera, worked out
on the processor, nearest-filtered pictures) and our own names: the asset is a
**Particle System** (`.particles.ron`), the group `particles`.
1. [x] Particle systems as files, played (done 2026-12-30): `ParticleSystem` (emitters,
   each a name, On and a Particles object's settings) read once and again when saved
   in the editor; the emitter's Burst, Gives off for (duration), Repeats and Waits
   (delay), and size, colour and speed over a particle's life as keys (`size_over_life`,
   `color_over_life`, `speed_over_life`); Properties > Particles > Particle System on a
   Particles object or component (its own settings hidden while one is chosen) and
   Burst, Gives off for, Repeats, Waits there; `particles.spawn_at`, `spawn_attached`,
   `activate`, `deactivate`, `is_active` in Rust and C++ (C API 86), spawned ones gone
   once done, with the level and at Stop, everything started again as play starts and
   stops; `AssetKind::ParticleSystem` for class fields; Assets knows the kind (its icon,
   name, Where It's Used, moves). The Apartment: its kitchen tube sparks and smokes as
   it dies (`Particles/Tube Sparks.particles.ron`, two emitters with keys over their
   life, played by the EventZone's new `particle_system` / `particle_system_at`).
   Written by hand until part 2.
2. [x] The Particle System tab (done 2026-12-30): opened by a double click in Assets, made
   with New > Particle System (one Smoke emitter); its Emitters listed (+ Emitter from a
   starting point, On, F2 / double click rename, Ctrl+D, Delete, Move Up / Down), the chosen
   one's settings in Emitter, Timing, Spawn, Movement, Look (Properties' rows) and Over
   Life (Size, Colour, Speed keys as lists: curves under EDITOR.md's Later); a preview
   playing it alone over a floor (`ModelLook::particles`: orbit, pan, zoom, Restart, Loop,
   the time and particles out), started again as a change is written; written once let go
   of with its own Undo / Redo, as the Animation States tab (nothing left unsaved, so no
   Save of its own); what plays it in the level plays an edit at once
   (`particles::play_edited`). The Apartment's Tube Sparks: its Sparks' burst raised to 60
   in the tab (checked in the tab and the game). Also part 1's review: a burst-only
   emitter with no Gives off for is warned of, a hidden one-shot finishes, `--start-at=`.
3. [x] Systems that start others, and user parameters (split in three, 2026-12-30; all done):
   - 3a. [x] Emitters that start others (done 2026-12-30): an emitter's **Starts** (`starts`:
     on a particle's Birth or Death, another emitter of the system by name gives off
     Count particles there, with its own settings, Chance of the times; Unreal: Death /
     Location events and the receiving emitter's Event Handler, Unity: Sub Emitters); an
     emitter giving off nothing by itself is done whenever it has nothing out, the system
     only once what was started is gone; a start naming no emitter, a loop of starts (A
     starts B starts A) and two emitters of one name said. The tab's Starts section (On,
     Emitter, Count, Chance, + Start, a bin), the list's note "started by ..."; renaming an
     emitter (the list, or its Name row once typing ends) keeps names unique and renames
     what starts it. The Apartment's Tube
     Sparks: a wisp of smoke where most sparks burn out (their life shortened to 0.45 to
     0.8 s so most do so above the floor).
   - 3b. [x] Hitting the level (done 2026-12-31): an emitter's **Collision** (`collision`:
     Collides, On Hit Bounce with Bounciness and Friction or Die; a Sight ray each a frame
     against the play-time physics, at most 4000 a frame; Unreal's Collision module, Unity's
     Collision module), a **Hit** event for Starts, and a start playing another particle
     system there (`system`, its up along what was hit; at most 16 a frame and 64 at once;
     Unity's sub-emitter systems), a system that plays itself through them said, the loop
     warning leaving out emitters that are off. The tab's Collision section, Hit in On, and
     Particle System in a start's Emitter dropdown with its picker under the row. The
     Apartment's Tube Sparks: sparks live 0.5 to 1.1 s again and die on the kitchen floor
     and counters, their wisps there, half the hits playing Spark Splash (sparklets that
     bounce).
   - 3c. [x] User parameters (split in two, 2026-12-31; both done):
     - 3c1. [x] In the engine and game code (done 2026-12-31): a system's **parameters**
       (named numbers and colours with defaults) and an emitter's **bindings** (Rate,
       Burst, Life, Size, Speed times a number, Colour times a colour); set on what plays
       by game code (`particles.set_number` / `set_colour`, Unreal
       `UNiagaraComponent::SetVariableFloat` / `SetVariableLinearColor`), forgotten at
       Stop; `spawn_at_with` / `spawn_attached_with` with Auto Destroy and Auto Activate
       (`ParticleSpawnOptions`; C API 87). 3b's review: rays shared out by particles out and
       given in turn, played systems gone as what played them starts again (and at Play),
       a played system that never ends said. The Apartment: Tube Sparks' Amount (its
       burst), set to 1.5 by the kitchen's EventZone from C++. Written by hand until 3c2.
     - 3c2. [x] In the editor and the level (done 2026-12-31): the Particle System tab's
       **Parameters** under the emitters (+ Parameter: Number or Colour; name typed in
       place, bindings following a rename; default; a bin taking what's bound with it) and
       the emitter's **Bindings** section (Rate, Burst, Life, Size, Speed, Colour: a
       dropdown each of None and the parameters of its kind); the preview plays the
       defaults. Properties > Particles: a row per parameter of the chosen system on a
       Particles object or component, kept in the level's `Particles::parameter_values`
       only while it differs from the default (Unreal's User Parameters in the
       component's Details), the level's under game code's, Stop forgetting only game
       code's. Properties' search finds a class's fields by their names (EDITOR.md's known
       bug). The Apartment: Dust Motes (faint specks drifting in the living room's
       moonlight, by the window; a number Amount on its rate and a colour Tint), its
       Particles object giving Amount 0.5 and a moonlit Tint of its own.
4. [x] Many particles drawn by the graphics card (split in two, 2026-12-31: the engine's
   part, about 10 files, stands on its own, written in the file; the editor and the
   Apartment come after; both done):
   - 4a. [x] In the engine (done 2026-12-31): an emitter's **Simulate On** (`simulate_on`:
     Processor, Graphics Card; Unreal: an emitter's Sim Target CPU Sim / GPU Compute Sim,
     Unity: the VFX Graph, Godot: GPUParticles3D). On the graphics card the processor still
     says when and how many are given off (rate, burst, rounds, delay, parameters), and a
     compute shader (`particles/gpu_particles.wgsl`, run once a frame before the views) gives
     them off into a ring of room for the most out at once (at most 131072 an emitter) and
     moves them (speed, spread, gravity, drag, wander, size, colour and speed over life, the
     first 8 keys of each); they're drawn by the engine's own material from quads made once
     and shared, facing each view or streaked (the same light, fog, colour levels, dither and
     blending as the processor's), unsorted and casting no shadow. Collision, Starts (its own
     and others' of it) stay the processor's: the file's problems say so. What's out is
     counted by when they were given off.
   - 4b. [x] The editor and the Apartment (done 2026-12-31): **Simulate On** in the
     Particle System tab's Emitter section and in Properties > Particles (a dropdown with
     radio buttons, Processor / Graphics Card), a note of what's left out there; the
     preview checked with it. 4a's review: a ring only grows (those out copied into the
     larger one on the graphics card), steps wait as long as the compute shader is being
     made (only those nobody would see left out), quads of a room no one uses let go of
     and kept only on the graphics card. The Apartment's rain on the graphics card, frame
     times before and after in the log.

Later (part 4b):
- [ ] A fixed room per emitter on the graphics card, **Most Out** (Unity VFX Graph's
      Capacity, Godot's `amount`, Niagara's Allocation Mode: Manual Estimate), for one
      whose rate game code sets far up and down: its ring then never grows while playing
      (it grows as needed now, those out copied over)

Later (part 4a):
- [ ] Particles on the graphics card hitting the level by the view's depth (Niagara's GPU
      depth-buffer collision; Unity VFX Graph's Collide with Depth Buffer), and Starts there
      (Niagara's GPU events, Unity's GPU events)
- [ ] Particles on the graphics card sorted from far to near (Niagara's Sort Mode on GPU
      sprites), for see-through ones that aren't added
- [ ] Particle random seeds come from entity indices, so any level edit reshuffles every
      effect: an optional fixed seed per object or emitter (Niagara's Deterministic and fixed
      seed; Unity's Random Seed / Auto Random Seed)

Later (part 3c1):
- [ ] Bindings that replace a setting outright, and more settings bound (gravity, drag,
      wander, the area, a key of a curve), as Niagara links any module input
- [ ] Reading a user parameter back from game code (`particles.number_of`): not sure
      Unreal 5.8's `UNiagaraComponent` has a getter beside its override parameters, so
      kept out until that's looked up or a game needs one
- [ ] Vector and true/false parameters (Niagara's Vector, Bool user parameters)

Later (part 1; Properties' extras are under EDITOR.md's "Later"):
- [ ] Curves other than straight lines between keys (Unreal's cubic keys)
- [ ] Warm-up time per system (Unreal's Warmup Time): steady emitters of the level are
      shown as if there a while, others start empty

## 6. Outside
- [ ] Landscape mode: terrain raised, lowered, smoothed and painted with layers
- [ ] Foliage mode: grass, bushes and trees (models from Blender) painted on
- [ ] Water with waves
- [ ] Roads along a line

## 7. Volumes
Boxes that block nothing and change something inside them, as Unreal's volumes.
They are made from the collision volumes of [GAME_CODE.md](GAME_CODE.md) 3.
- [x] Sound zones: echo, and outside sounds muffled inside
- [ ] Trigger volume: tells game code who enters and leaves
- [x] Post-process volume: the look inside it (fog, colour, screen effects) (Effect Volume,
      items 20 and 38 part 3; Everywhere for the whole level)
- [ ] Blocking volume (exists as Invisible Wall), Kill Z volume, pain volume
- [ ] Music and ambience volumes; camera volumes (fixed cameras, [CAMERAS.md](CAMERAS.md) 4)
- [ ] Ladders, climbing, water
- [ ] Navigation bounds and areas where enemies can't go ([ENEMIES.md](ENEMIES.md) 2)
- [ ] Every volume drawn and resized by dragging its faces in the viewport

## 8. The menu
- [x] Sorted with icons, in the menu bar and the toolbar
- [x] Helpers (engine) and Custom Scripts (the game's classes) apart
- [ ] Place Actors panel as Unreal's: a dockable tab with categories down the side
      (Recently Placed, Basic, Lights, Shapes, Visual Effects, Volumes, All Classes),
      search, drag into the level
- [ ] Quick Add (+) in the main toolbar with the same lists
- [ ] Right-click in the viewport to add there

### Roadmap item 38 in parts (planned 2026-12-21)
Split where the systems part: the level's light, its rules, its look. Each part builds,
passes the tests and keeps both lighting methods working.
- [x] Part 1, the level's sun, light from all around and fog as objects placed in it,
  as Unreal 5's Directional Light, Sky Light and Exponential Height Fog (done
  2026-12-21). Decided:
  - Named **Directional Light**, **Ambient Light** (Unreal's Sky Light also captures the
    sky; ours is a colour and brightness, as Level Settings' Ambient was) and **Height
    Fog**, in Create > Lights and Create > Sky and weather. The first shown of each, lowest
    in the list, lights the whole level (`render::world_light`), written each frame into
    the level's light that everything reads, so per vertex and per pixel, the bake and
    moving objects all follow. None: no sun, no ambient light, no fog, and a black
    background where there's no sky (Unreal's empty level is black)
  - The sun shines along the object's forward (-Z), turned with the gizmo; a Sky with a
    Time of day still turns it. The fog keeps the PS2's start / end, with Thinning (a
    metre, above the object's height; thicker below) and Strength (at most how much it
    hides), and Colour from sky (the Sky's horizon, at its time of day too)
  - Older levels' Level Settings sun, ambient light and fog become these objects as the
    level loads, first in its list, and are saved as objects from then on; one that gave
    nothing (no sun, no ambient light, fog off with a black colour) makes none; fog off with
    a colour becomes a Height Fog at Strength 0, keeping its background. New levels and the demo start
    with the engine's own three
  - Game code changes them with the `light` functions (shown, intensity, colour; the
    sun's shadows and fog glow), put back on Stop; `sky.set_sun_shadows` / `sun_fog_glow`
    are gone (C API 58), as Unreal sets those on the light
  - The Apartment: its moonlight (through the living room window, turned by the night's
    time) is a Directional Light, its fog a Height Fog, both under Outside; it has no
    ambient light, as before. Its fog stays as thick at every height (Thinning 0), so the
    rooms look as they did
- [x] Part 2, Level Settings for the level's rules (EDITOR.md 5, GAME_CODE.md 5), in two,
  as they are two systems:
  - [x] 2a, the World section (done 2026-12-21): Gravity and Kill height (ticked when the
    level has its own) and Time scale, saved as the level's `world`, undone, put back on
    Stop (`world_rules`, Unreal's `AWorldSettings` `GlobalGravityZ`, `KillZ`,
    `TimeDilation`); `world.set_gravity` / `gravity`, `set_time_scale` / `time_scale`
    and the event `on_fell_out_of_level` (Unreal's `FellOutOfWorld`: its own removes it,
    as Unreal's destroys) in Rust and C++ (C API 59); characters fall with it times their
    gravity scale. Decided: **Kill height**, as our up axis is Y; **Time scale**, as Unity
    and Godot say; told once per fall, for characters and physics objects not attached to
    anything. The Apartment's kill height is 10 m under it; its PlayerCharacter puts
    itself back where it began
  - [x] 2b, the Game Mode section (done 2026-12-21): Level Settings > Game's Rules, Player
    and HUD class, each the level's own when ticked, else Project Settings > Levels >
    Default Classes; as play starts the rules and HUD classes are made on objects of their
    own (`world.game_rules`, `world.hud`, C API 60) and a Player without a class gets the
    player class. The engine's put-back 50 m under the start (`FALL_LIMIT`) is gone: without
    a kill height what falls off falls on. A level's World values are made good once as it
    loads. The Apartment's PlayerCharacter and Hands are its Game classes. Decided:
    **Game** for the section and **Rules class** for the game mode itself; a Player with
    its own class keeps it, as an Unreal pawn placed in the level
- [x] Part 3, the level's look in Effect Volumes, as Unreal 5 has no look in World
  Settings (done 2026-12-21): Level Settings' Picture (exposure to occlusion radius),
  volumetric fog, colour levels and dither in an Effect Volume set to Everywhere, older
  levels' moved into one as they load. Decided:
  - An Effect Volume's Picture has **Colour levels** and **Dither** too, counted only when
    it's set to Everywhere (greyed otherwise), in both lighting methods: lit per vertex
    every surface is drawn in them for all views at once. Blended by priority and weight
    from the engine's own (31, dither on); the dither switches at half way in
  - A level without an Effect Volume is drawn with the engine's own picture, as Unreal's
    without a post-process volume. An older level's Level Settings picture, colour levels
    and dither (only what isn't the engine's own) become one Effect Volume set to
    Everywhere, first after the light objects, at the lowest priority of its volumes, so
    it's blended first as the level's settings were. A placed Camera's picture leaves out
    the Exposure of volumes set to Everywhere (the TV showing it gets it), as it left out
    the level's. No game code changed (none set Level Settings' picture; cameras keep
    `screen.set_picture_value`), so no new C API
  - The Apartment's 16-bit dithered colour is its own "Effect Volume: Everywhere"
    (the engine's values, so it looks as before), under its rooms' volumes

## Outdoors from Blender (roadmap item 30)
Terrain and plants are made in Blender, not with in-editor sculpting and foliage
tools (decided 2026-12-16; modelling stays in Blender, EDITOR.md "Left to
Blender"). The engine shows them well:
- [x] Ground textures blended by vertex colours or a mask painted in Blender
- [x] Many copies of a model (grass, plants, trees scattered in Blender) drawn in
      batches; small ones hidden with distance
- [x] Wind sway as a material option
- [x] Cut-out leaves and grass sorted and lit right in both lighting methods
- [x] Big areas split into chunks in Blender so far parts can be skipped
- [x] The Apartment: a small yard or patch of woods outside, from Blender

### Roadmap item 30 in parts (planned 2026-12-17)
Each part builds, passes the tests, and leaves what's there as it was in both
lighting methods.
- [x] Part 1, ground textures blended where they're painted in Blender: up to three
  over a surface's own (Properties > Texture Layers; saved in the object's `Look`).
  Decided:
  - Painted red, green and blue are the layers, black the surface's own texture.
    Read from the mesh's Color Attribute, or from a Mask image if one's chosen. All
    of Blender's exporter settings stay at their defaults: no custom properties or
    special names to remember
  - Blender 5.0 writes a fake all-white `COLOR_0` and the painted one as `COLOR_1`
    when the material's nodes don't use it, which Bevy's loader leaves out: our
    `ModelLoader` (`models.rs`) wraps Bevy's and reads both. A white `COLOR_0`
    counts as not painted
  - The weights have a place of their own on the mesh (`PAINTED_WEIGHTS`, shader
    location 8), as vertex colours are where light is baked. Models with painted
    colours and no layers chosen look as before
  - Plain blending by weight. Layers have colour only: where one's painted, the
    surface's own normal, roughness and metal maps fade out
  - Textures in the per-pixel surface shader: at most **15 of the 16** every
    graphics card allows (Bevy's view 10, or 11 on cards that allow more; the
    surface's own 3; the layers 1, an array; the mask 1; was 13). Every surface
    is given them, but the shader of one without layers doesn't read the last two.
    One is left for parts 2 and 3
  - A model exported again while the editor runs is built anew and its light baked
    again; Bevy alone left baked copies as they were
- [x] Part 2, many copies of a mesh in a model, drawn together, hidden with
  distance (`copies.rs`; Properties > Copies of ..., saved in the object's `copies`).
  Decided:
  - Found by themselves: a mesh that's in a model's file 50 times or more
    (`LEAST_COPIES`), however Blender scattered it. Linked duplicates and particles
    export with the exporter's defaults. Geometry Nodes need Data > Scene Graph >
    Geometry Nodes Instances on: without it Blender leaves them out and the file
    doesn't say so, so it's in the tooltip of Properties > Model. GPU Instances
    works too (`models/listed_copies.rs`)
  - No drawing path of our own: Bevy draws what shares a mesh and a material with
    one draw. So copies keep theirs (no baked mesh each, one material for a `Look`)
  - Lit per vertex, each copy has one colour of light with a direction in its
    `MeshTag`, as moving objects have: no shader change and 4 bytes a copy. A light
    for each corner would need a mesh or a texture for each copy. Seen from above
    only, at five places in it, so it's as bright as the ground it stands on. A
    copy isn't in its own way
  - Copies of 1 m or more cast baked shadows, smaller ones none (the ground is lit
    every half metre or so); per pixel all do. Cast shadows turns it off
  - Chunks: ground is cut into objects in Blender, each left out by itself when out
    of view. Copies aren't grouped: Bevy leaves out each by itself, by view and by
    distance, which is finer
  - What they cost (dev build): for each 10,000 copies about 2.4 ms a frame lit per
    vertex and 5 ms per pixel, and 14 to 25 KB of memory each (two entities a copy).
    So keep to about 10,000 in a level lit per pixel and 20,000 per vertex, thinned
    out far away: a judgement from those costs, not a limit that was measured. Many
    more need grouping ("Later" below)
  - Hidden with distance: each copy goes at one of 16 distances between the two
    set, fading out by dither: all are whole up to the first, none are there from the
    second. Off unless set. Not in the flat views (Top, Front).
    Any object has Rendering > Hide beyond, which hides at once
  - Solid unless set (Solid), as every part of a model was before, except a mesh whose
    materials are all cut out or see-through in the file: grass, reeds, leaf litter.
    Not by size: a small step or tile would be fallen through. A tree with an opaque
    trunk is solid, leaves too. Read as the model is placed, from the file's own
    materials, so a Look or PS2 Materials changes nothing. Wire fences and glass
    panes, 50 or more of them, need Solid set; so do tiles whose image's alpha is
    linked in Blender though nothing in it is see-through. Small opaque things (pebbles) are
    solid: each 1,000 cost about 0.5 ms a frame while playing, as the physics looks at
    each, and unticking Solid saves it. A physics object has the shape of all its
    parts, whatever Solid says
  - Copies of an object that isn't Static are lit with it as it moves, in one colour
    for all of it, as its other parts are
- [x] Part 3a, swaying in the wind (`render/wind.rs`, `wind.wgsl`; Properties >
  Wind, saved in the object's `Look`; Properties > Copies of ... > Sway of their own,
  saved in its `copies`; Level Settings > Wind; `sky.set_wind_strength`,
  `set_wind_direction`). Decided:
  - Three settings: how far (metres at the top, in a wind of strength 1), swings a
    second, and As painted. Level Settings has how hard it blows and where to. 0 m,
    the default, is at rest
  - Held by height: the bottom stays put, the higher up the more it bends. Measured
    from the object's origin for a shape or a model (all parts of it together, so a
    trunk and its leaves stay joined, linked copies of a leaf too), from each copy's
    own only for copies with Sway of their own (corrected in part 3b: leaves linked 50
    times or more came off their trunk)
  - Or as painted: the red of the Color Attribute, black held, white free. White
    counts as red, so plain greys work. On ground with texture layers it'd be the same
    paint as the first layer. A part with nothing painted stays still, and Properties
    says so; one painted white all over moves all the way (until part 3b it counted as
    not painted). Not the paint's alpha, as first thought: Vertex Paint hardly shows it
  - Copies have their own setting because scattered grass is in one model with its
    ground, which would sway too
  - Gusts are patches of about 7 m rolling with the wind, worked out from where a thing
    stands: no texture (one of 16 is still left). Each copy swings out of step
  - One function moves the corners in every pass, so the picture, all shadow maps and
    the depth ambient occlusion looks at agree. Swaying surfaces have their own shader
    for shadows and depth; what doesn't sway keeps Bevy's and pays nothing
  - What changes each frame is 32 bytes, the same for every surface: no material
    changes, so copies stay one draw
  - Bounds grow by how far it can go, along the ground, so nothing vanishes at the
    picture's edge. Clicking, collision and baked light are of it at rest
  - It stands still when the game's time does, with Show > Wind off, and in the
    view modes that draw edges or collision (Bevy draws those at rest). In hidden
    runs (`--screenshot`, `--unattended`) it moves 1/60 s a frame, so pictures repeat
- [x] Part 3b, cut-out leaves and grass lit and drawn right in both lighting methods
  (`render/leaves.rs`; Properties > Leaves, saved in the object's `Look`; Properties >
  Copies of ... > Leaves of their own, saved in its `copies`). Decided:
  - Three settings, all off by default, so nothing there was changes: Lit as (Itself,
    The ground, A round crown; Unreal: a foliage material's normals), Show both sides
    (Unreal: Two Sided), Stay full far away (Unreal: a texture's Scale Mips for Alpha
    Coverage). Not read from Blender: it writes `doubleSided` on nearly everything
  - Lit as gives the mesh other normals, as custom normals in Blender would: up from
    the object (for copies, their up), or out from the middle of a crown, as of an
    ellipsoid as wide and high as its box. A crown is a Blender object's, all its
    materials together; copies with leaves of their own are each their own; copies
    without are parts of the whole object's crown, as leaves linked all over a tree
    (Alt D) are, worked out in the shader so they stay one mesh drawn together
    (`InCrown`, `NOS_CROWN`). Only cut-out parts (Alpha Clip) follow it if what it's
    set on has any, so a trunk, the ground and see-through parts keep theirs. It
    works with baking and both methods alike; a Static object is baked anew
  - Both sides: backs drawn in every pass (picture, depth, shadows, swaying or not),
    lit as a face turned the other way. With other normals both sides are lit alike,
    and shadows are looked up off the face on the light's side. Per vertex the backs
    get their own light from lamps and the sky; baked light is the front's
  - Full far away: a copy of the texture whose smaller copies are as much there as it
    (alpha-weighted colours, a little grain so a grey doesn't turn all there or all
    gone), used down to 8 pixels across. Only for cut-out materials with the setting,
    so no texture slot more (15 of 16) and no level that has it off changes
  - The LeavesTest level (`test_level/tools/make_leaves_test.py`, and LeavesTestOff
    without the settings): wet grass, a wood with fog and a gap for the moon, a lamp,
    a cloth seen from its back
- [x] Part 4, the Apartment's yard or woods (`test_level/tools/make_woods.py`, which
  makes `Meshes/Outside/woods_ground.glb`, `woods_trees.glb` and the ground's layer
  textures in `Textures/Outside/`; placed as Woods Ground and Woods Trees in the
  Outside folder). To know: ground cut into squares of about
  half a metre takes baked light and painted edges well;
  `test_level/tools/make_layers_test.py` is an example of such ground
  - Decided with the user: woods, seen from the living room window. A strip of wet
    grass, then dark trees with fog between them. Outside is only sky, clouds and rain
    now, so below the horizon the window shows a black plane
  - A gap in the trees where the moon shines in (its way comes from Night Sky, and
    moves with the time of day), so the shaft and the window's shadow on the floor
    stay. Per pixel, a few branches at the gap's edges may cast swaying shadows inside
  - To look at only for now: no way out, nothing to walk on. Walking in it is later,
    if the user asks
  - Done so: ground from the wall to 45 m out, 64 m wide, in 16 chunks (half-metre
    squares up to 16 m out, metre squares beyond, the edge between them without
    cracks), painted wet grass, forest floor and mud (Texture Layers); 2600 clumps of
    wet grass near the house and along the moon's way, lit as the ground, both sides,
    full far away, swaying, thinned out from 14 to 22 m (where the fog has them);
    spruces and alders (139 and 85 copies) from 9.5 to 44 m, lit as round crowns,
    swaying. The level's own wind (none set, so 1 to +X, as the rain blows). Both
    models have No collision. No engine change
  - The gap: worked out by the script from the level's Night Sky (03:14) to Passing
    Night's `until` (04:30), through the window's opening: no tree stands in the
    moon's way, crowns reach into its edges by 0.25 m at most. No branch shadow was
    seen inside: the shaft and the window's shadow are as they were, at 03:14 and 04:30
  - Wet is Roughness 0.35 (grass) and 0.45 (ground) in the files: per pixel the moon
    glints on them; per vertex they're dark. Needles are 0.8: wet needles looked like
    snow. The rain was already there and falls on to the grass by the window
  - Cost (dev build, hidden 1920x1080, no vsync, the woods shown and hidden in turns
    within one run, medians; the old build of 7569839 for "before"): baked light
    1.1 s before, 1.5 s after (47,142 vertices, was 40,546), and 14 ms for the copies.
    Facing the window per vertex 6.1 ms before, 8.8 with the woods (7.1 hidden); per
    pixel at Medium 14.3 before, 18.7; at High 17.0, 24.4. Facing into the room per
    vertex 6.1 before, 8.0; per pixel at High 27.0 before, 30.7: the trees cast the
    moon's shadows even when out of view (about 1 ms of it the alders', 1 ms the
    spruces'). 4,200 clumps packed against the wall cost 2.7 ms per vertex where
    2,600 spread further cost 0.4 (the grass alone): grass close to the camera is
    what costs
  - Cast shadows off for the Copies of Grass was tried (the ground shown and hidden
    in turns, per pixel at High): facing the room 1.5 ms for the ground with their
    shadows, 0.0 without; facing the window 3.4 and 2.3. Per vertex no difference
    (within noise). Left on: without them the moonlit grass seen from the window is a
    flat pale sheet, not blades
  - Through hairline gaps where walls meet, a few pixels now show the dark woods
    where the sky's black was (old, in the walls; "Known" below)

Later (left out of part 3b):
- [ ] Light through leaves (Unreal's Two Sided Foliage subsurface colour): the back
      of a leaf lit by what's behind it
- [ ] Baked light for the backs of faces per vertex (now the front's on both sides:
      a cloth lit from behind shows the light on its other side)
- [ ] Full far away pictures made in the background: now made as the texture loads,
      2048 pixels across take 0.6 s (dev build), 256 take 10 ms
- [ ] Leaves set from game code (Unreal's material parameters on a dynamic
      instance), as for sway
- [ ] Copies drawn apart (Draw together off) without leaves of their own are each
      their own crown, not the object's
- [ ] Lit as for a crown set from a shape other than a box's middle (Unreal: a pivot
      painter's), and per material of a mesh

Later (left out of part 3a):
- [ ] How far one object sways, from game code (Unreal's material parameters on a
      dynamic instance). The level's wind can be set
- [ ] Wind from a place (Unreal's point wind), and things moved by who walks through
- [ ] Parts of a model that are there fewer than 50 times each held at their own
      origin, without painting

Later (left out of part 2):
- [ ] Game code: adding, removing and counting copies (Unreal's
      `UInstancedStaticMeshComponent::AddInstance`). Nothing needs it yet, and a copy
      added in play needs light of its own, lit per vertex. And Hide beyond from game
      code (Unreal's `SetCullDistance`): when one distance changes or goes, every mesh
      that has one is sent to the graphics card again, so a game changing them each
      frame beside a big scatter would pay for all of it each time
- [ ] Many more copies than 20,000: groups of them as one thing to leave out, to light
      and to bump into, with one list of places on the graphics card (Unreal's
      hierarchical instanced static mesh)
- [ ] Simpler meshes far away (Unreal's LODs), and Hide beyond fading out
- [ ] A mesh under 50 times in a file drawn together when asked for (Unreal's
      instanced static mesh takes any number)

Later (left out of part 1):
- [ ] Normal, roughness and metal maps for each layer (Unreal's landscape layers
      have them): one array of packed maps fits in the last texture left
- [ ] Sharper edges between layers by height (Unreal's LB Height Blend)
- [ ] More than three layers

Known (found in review of part 1, not fixed yet):
- [ ] An animated model exported again while the editor runs keeps its old list of
      clips until the level is opened again, and goes back to its autoplay clip
- [ ] While playing in the editor, a model file loaded both animated and not is read
      twice, and its placed copies are built anew in the middle of play (not in a game)
- [ ] A layer whose file was missing stays off when the file appears, until the object
      is edited or the level opened again
- [ ] When another texture is chosen for a layer, the ground shows without its layers
      until that file has loaded (read in the code, not seen): keep the old ones until
      then

Known (found in part 4, older):
- [ ] Where the Apartment's walls meet there are hairline gaps a pixel wide that show
      what's outside (a few dark dots at corners, seen in pixel comparisons only)
- [ ] The woods cost per pixel even when not in view, as they cast the moon's shadows
      into the room's cascades (about 3.7 ms at High): a cheaper way for far casters
      (Unreal's distance field shadows, or shadows cached for what doesn't move)
- [ ] Lit per vertex the woods cost about 1.9 ms facing away from them (8.0 against
      6.1 before), and hidden they still leave 7.1 against 6.1 facing the window:
      cause not found (not their drawing alone, as hidden they still cost; more
      baked vertices and a few thousand copies' entities are guesses, not measured)
- [ ] Lit per pixel, a bright line a few pixels high runs across the ground at the
      fog's end (22 m in the Apartment: at the foot of the far trees in the gap).
      It moves with the fog's end (at 30 m it's there) and goes with the fog far
      off, or with rough ground; it isn't the ground's end (ground out to 120 m
      changed nothing), nor volumetric fog, bloom or ambient occlusion. A guess,
      not proven: the sun's shadows stop at the fog's end (`sun_cascades`), so the
      wet ground just there is lit by the moon without the trees' shadows and its
      glint shows through the last of the fog. A fix in the engine: shadows
      reaching a little past the fog's end, or the fog full a little before it

Known (found in part 2, older):
- [ ] Lit per vertex, Wireframe and Lit Wireframe draw stray lines for everything
      that's baked (LayersTest shows it, also in the build before)
- [ ] Lit per pixel, a texture is now and then drawn (it seems) without its smaller copies for the
      whole run, if it loads in the frame its material is made (session 118's log,
      "Found, not fixed": what fixes it in `mipmap.rs`, and why it isn't): once in 7
      runs of one view, in the build before too. Makes picture comparisons stray
