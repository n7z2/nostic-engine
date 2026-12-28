# Rendering

Goal: the PS2 look (rule 6) with control over every light, and the settings a
mainstream engine gives a game's rendering. How it's shown in the editor (view modes
such as Wireframe and Lighting Only) is in [EDITOR.md](EDITOR.md) 2.

What there is: placed point, tube and spot lights baked into the vertices with soft
shadows and a bounce, a flashlight, the picture at the window's own size (or a
lower render scale for the PS2's big pixels) at 16-bit colour with dithering and
fog, textures with mipmaps.

## 1. Light
- [x] Placed point, tube and spot lights, baked with soft shadows and a bounce
- [x] Flashlight; baked light on moving things
- [ ] More than 8 dynamic lights: the nearest per object
- [ ] Dynamic lights don't shine through walls
- [ ] Baked light saved with the level, so it opens at once
- [ ] Character shadows projected on the floor
- [ ] Shadows from moving lights (the flashlight) on the world, the PS2 way
- [ ] Light changed from code while playing: colour, brightness, on and off
      (`set_light`, rule 13)
- [ ] Bug: `bake::tests::bakes_work_on_their_own_threads_not_the_frames` is flaky under a
      full test run's load, passing alone each time: in sessions 209 (the VHS sign's tubes)
      and 216 (item 49 part a4c1's review fixes) a bake's work was seen on one of Bevy's
      "Compute Task Pool (N)" threads, and in 207 (item 48 part 1) on another test's
      "lighting bake" thread, which the test was then changed to allow; in 217 (item 49
      part a4c2a) its last check failed instead: what the bake pool itself runs was run
      on another test's "lighting bake" thread, not a "Light bake" one. The cause is still
      to find (how work reaches Bevy's pool from the bake pool's `scope` while other tests
      run, a pool's queued task taken by another test's thread waiting in its `scope`, or
      the test's own `ComputeTaskPool::get_or_init`); not fixed (found in item 49 part
      a4c1's review)

## 2. Surfaces
- [x] Textures with mipmaps, tiling, glow
- [ ] Smooth texture filtering as well as blocky: a switch for the whole game and per material (the Xbox / PC look of 2005, like *Indigo Prophecy*)
- [ ] Material settings in the editor: texture, tint, tiling, glow, transparency
- [ ] Sphere-map reflections, wet floors (sphere maps done as the Reflection UV block, [Materials](MATERIALS.md) 6; wet floors still to come)
- [ ] Decals: blood, dirt, posters
- [ ] PBR-style textures as a switch (rule 6): normal, roughness and metal maps
      from Blender, lit by the same lights, off by default, to compare a more
      modern surface with the plain PS2 one in the same level
## 3. Air and weather
- [ ] Particles: dust, smoke, sparks, breath
- [ ] Rain on windows and outside (its sound is there)
- [ ] Sky dome, lightning
- [ ] Water
## 4. Old hardware
- [x] 16-bit colour, dithering, fog
- [x] The PS2's low resolution as a per-project render scale (Unreal: screen
      percentage), off by default: `project.ron`, `rendering.render_scale`, 0.1 to 1
      (6, part 1). The old fixed 960x672, F9 and `--res` are gone
- [ ] Switches: vertex jitter, affine textures, palettes, interlacing
- [ ] Glow and blur the PS2 way
- [ ] Lightmaps for big flat surfaces: section 9 (roadmap item 39)
## 5. Big levels
- [ ] Level of detail, distance culling
- [ ] Streaming of textures and level parts
- [ ] Sub-levels loaded and unloaded by volumes or code (Unreal's Level Streaming),
      later a world in cells (World Partition)
- [ ] Occlusion: rooms and portals, so what's behind walls isn't drawn
## 6. Settings for players
- [ ] Quality levels (Unreal's Scalability): draw distance, effects, shadows
- [ ] Resolution, window or full screen, frame limit, brightness (gamma)
- [ ] Changed from the game's options menu through code, saved
- [ ] The Lighting Method as a player's choice from game code, if a game wants
      one (Unreal: `r.DynamicGlobalIlluminationMethod`, scalability): the engine
      has `LightingMethodOverride` (the editor's viewport sets it), no game-code
      function yet (item 27, part 1)

**Modern resolution and screen** (roadmap item 14, rule 6), in three parts that
each build, pass the tests and leave the Apartment and the editor working:

- [x] **Part 1: the picture at the screen's size.** The game camera's picture
      (`NosRenderTarget`) is the size of where it's shown times a render scale:
      the window's real pixels in a game (`NosPresentPlugin`), the viewport's in
      the editor, any shape (16:9, 21:9, 4:3). The render scale (Unreal: screen
      percentage, `r.ScreenPercentage`; Unity URP's render scale) is the project's,
      1 by default; less gives the PS2's big pixels, stretched sharp. The project's
      settings are a file, `project.ron` beside `assets/` (Unreal: Project Settings
      in `Config/DefaultEngine.ini`), written by hand until the editor's Project
      Settings window (roadmap item 21). Widgets keep their share of the screen:
      they're sized by the picture's height over their design height (Unreal's DPI
      scaling by the shortest side), and the VHS writing grows with it. F9 and
      `--res` are gone (the picture has no fixed size any more); `--window 1280x720`
      opens the window at a size (Unreal's `-ResX -ResY`), and a game's
      `--screenshot out.png [--frames N]` saves its window and quits
- [x] **Part 2: game settings from code** (Unreal: `UGameUserSettings`): a
      `settings` group in Rust, the C API (`NOS_API_VERSION` 11) and C++, in the
      manual: `set_screen_resolution` / `screen_resolution` (pixels),
      `desktop_resolution`, `supported_resolutions` (Unreal `SetScreenResolution`,
      `GetDesktopResolution`, `GetSupportedFullscreenResolutions`),
      `set_window_mode` (`WindowMode::Windowed / Borderless / Fullscreen`; Unreal
      `SetFullscreenMode`, `EWindowMode`), `set_frame_rate_limit`
      (`SetFrameRateLimit`), `set_vsync_enabled` (`SetVSyncEnabled`),
      `set_render_scale` (`SetResolutionScaleNormalized`), `apply` (also saves, as
      `ApplySettings`), `save`, `reset_to_defaults` (`SetToDefaults`). The player's
      choices are kept in `%LOCALAPPDATA%\<project name>\user_settings.ron` over the
      project's defaults (`project.ron`: `description.name`, `screen` section,
      `rendering.render_scale`). A standalone game's window follows them
      (`NosPresentPlugin`); the editor's Play uses only the render scale. The
      render scale left `NosRenderSettings`; `--window` is in pixels;
      `--user-settings file.ron`. The VHS writing is a 28th of the picture at any
      size. The Apartment's `ScreenOptions` (C++): Alt+Enter, F10, F11
- [x] **Part 3: the editor's preview switch**: the viewport draws sharp at its own
      size (done in part 1); a switch in the viewport's options shows the game's
      resolution shape and render scale while editing (Unreal: the viewport's
      Screen Percentage and the PIE window size), checked by eye next to Unreal.
      Options > Preview Game Resolution (the game window's shape with black bars,
      its render scale) and Options > Screen Percentage (current value and mode,
      a Custom Override 10 to 100%), kept in `.editor/viewport.ron`; editor only,
      no game-code function. `--preview-game`, `--render-scale N` and
      `--viewport-menu options|render-scale` for screenshots
- Decided by the user (2026-12-13, roadmap item 16): screen widgets are drawn at
      the screen's own size, as Unreal draws its UI whatever the screen percentage;
      a low render scale makes only the 3D picture's pixels big. Built in item 16's
      part 2 ([Widgets](UI.md), "Roadmap item 16 in parts"): the screen
      (`NosRenderTarget::screen`) is the window's or viewport's size, the 3D picture
      stretched over it and the widgets on top. The VHS writing stays with the 3D
      picture (a post-process of the camera)

## 7. Lighting Method: per-vertex or per-pixel (rule 6)
Interiors lit like Unreal 4's dynamic lighting, as an option beside the PS2 way,
chosen in Project Settings > Rendering > **Lighting Method** (Unreal's lighting
method settings), overridable in Level Settings, and flipped in the viewport for
a quick comparison without changing the setting. Built on Bevy's own renderer
(`StandardMaterial`, shadows, volumetric fog, bloom, SSAO, tone mapping). Only
the chosen method runs: no cost for the one not used. Outdoors (terrain,
foliage) is left for later.
- [x] **Per-pixel lighting and the switch** (roadmap item 27): materials lit per
      pixel with the same textures (sharp filtering kept, PBR maps used when given);
      placed lights and the flashlight as real-time lights; the setting, the Level
      Settings override and the viewport toggle; the Apartment checked both ways,
      with side-by-side README pictures of the same rooms from the same spots
      (small, per-vertex left, per-pixel right), retaken after items 28 and 29
- [x] Roadmap item 27 in parts (each builds, passes the tests and leaves the
      Apartment and the editor working both ways):
      - [x] Part 1, the setting and per-pixel lighting: `LightingMethod`
        (`PerVertex`, the default, or `PerPixel`) in Project Settings >
        Rendering > Lighting > Lighting Method (`project.ron`
        `rendering.lighting_method`), a level's own in Level Settings > Light >
        Lighting method (Project Setting or either; saved only when set), and
        the viewport's View Mode > Lighting Method to compare (this run only,
        the button says so; `--lighting per-pixel`). Per pixel, placed lights,
        the flashlight, the sun and ambient become Bevy's real-time lights
        (matched to ours a third of the way out) and `NosMaterial` gets its
        `PER_PIXEL` shader (Bevy's physically based lighting, glTF roughness and
        metalness, same textures, fog per pixel, colour levels); Lighting Only
        and Light Count work per pixel. Only the chosen method runs: no bake
        (it waits), no per-vertex lights or moving-object light per pixel; no
        real-time lights per vertex. No game-code function yet
      - [x] Part 2, surfaces and tubes per pixel: a model's normal map and
        roughness / metal map (glTF's, from Blender) on `NosMaterial`, read only
        per pixel (`NOS_NORMAL_MAP`), sharp and mipmapped as base colour;
        roughness and metalness are the material's times the map's (glTF's
        rule, so Blender's `metallicFactor` 1.0 with a Metallic image is metal
        only where the image is); tangents made when a mesh has none. Tube
        lights per pixel as a row of real-time lights along them (one every
        0.25 m, at most 12, sharing the light; Unreal: a point light's Source
        Length). None of the Apartment's models has maps: checked on
        `test_level/tools/make_maps_test.py`'s level (made in Blender, not in
        git)
      - [x] Part 3 (done: shapes without a roughness matte, `AMBIENT_SHARE`
        Bevy's own 0.452, each point light bounces `BOUNCED_LIGHT` 0.2 of its
        light back from all around per pixel; the sofa with cloth normal /
        roughness maps and brushed metal feet from Blender; the neon's spots
        were each light's highlight on a wall as glossy as plastic, matte it's
        as smooth as with 26 lights, so 0.25 m kept; README pictures), the
        Apartment checked both ways (lights tuned where per
        pixel is far off), and the README's **Per-vertex vs per-pixel**
        section: the living room, kitchen, bedroom and neon sign from the same
        camera spots, small pictures side by side, per-vertex left
        and per-pixel right. Also, from part 1's review: a shot with the
        flashlight on per pixel; the sofa much darker per pixel (no bounced or
        ambient fill; `AMBIENT_SHARE` 0.5 is a guess); Baked Lighting and Vertex
        Colors view modes labelled as per-vertex data when lit per pixel; the
        vertex stage skipping ambient + sun per pixel (`#ifdef PER_PIXEL`).
        From part 2's review: one of the Apartment's models gets normal /
        roughness / metal maps from Blender, so maps are used and compared in
        the Apartment (rules 4, 6); the bedroom neon's row of lights (11 separate
        bright spots on the wall 0.2 m behind it, about 0.24 m apart) judged and
        tuned before the README pictures: closer spacing (about 0.15 m, about
        18 lights), a spacing set per light, or our own segment light in
        `NosMaterial` (the closest point on the line, like Unreal's Source
        Length; it would miss Bevy's shadows in item 28)
- [x] **Shadows, sun and sky** (item 28): real-time shadows from the sun, lamps and
      flashlight with quality settings; a sun light and sky with time of day set
      from code; the per-vertex method keeps its baked shadows. The bounce
      stand-in (`BOUNCED_LIGHT`) isn't stopped by walls: once lights are, it
      lights the next room on its own (weigh it by the light's shadow, or
      leave it to item 29's ambient occlusion). Decide which
      parts of a tube light cast shadows per pixel (decided, part 2: the
      whole row from its middle, one cube map per tube), and whether tube
      lights get a cap across tubes (decided, part 2: none)
- [x] Roadmap item 28 in parts (each builds, passes the tests and leaves the
      Apartment and the editor working both ways):
      - [x] Part 1, real-time shadows per pixel from lamps, spots and the
        flashlight: a light's Shadows switch (saved in the level, on by default
        as Unreal's Cast Shadows) now also means real-time shadows per pixel,
        whatever its mobility; the flashlight's too (`NosSpotLight::shadows`),
        switched by game code with `light.set_cast_shadows` / `casts_shadows`
        (Rust and C++, C API 37). Project Settings > Rendering > Lighting >
        **Shadow Quality**: Off, Low (512 px cube maps, hard edges), Medium
        (Bevy's 1024, soft, the default), High (2048); spot maps twice the
        size (since part 3a at most 2048). See-through surfaces (glass, glows, particles, blob shadows,
        cut-outs for now) cast none, nor does the Player's stand-in capsule
        (the view and the flashlight are inside it). Each point light's
        bounce is weighed by its own shadow, so it stays in its room (and is
        gone in its shadow). Decided: a tube light casts
        none per pixel yet (a cube map for each part won't do; the middle's
        alone would shadow a sliver), no cap across tubes yet (the Apartment's
        four make 32 lights; Bevy's clusters light a pixel only with those in
        reach). The Apartment's cost at Medium: 3 point lights (TV, bedside
        lamp, standby light: 18 shadow pictures of 1024 px) and 2 spots
        (moonlight, flashlight: 2048 px), about 100 MB of shadow maps (frame
        time not measured); the fill lights cast none, nor does a light
        switched off. Per vertex no shadow maps are drawn at all
      - [x] Part 2, tube lights' shadows, cut-outs and a per-object switch:
        a tube's whole row shadowed from its middle by one light there that
        gives none of its own (one cube map per tube; Unreal shadows a Source
        Length light from its middle), found by the parts through a key
        (`tube_shadow_key`), in our own light loop in the per-pixel shader
        (Bevy's functions, as its `apply_pbr_lighting`), its bounce too: the
        neon sign's pink no longer goes through the bedroom wall. Cut-outs
        (masked) cast shadows with their holes (`nos_cutout_shadow.wgsl`,
        checked on `test_level/tools/make_cutout_test.py`'s level: the
        Apartment has none). Properties > Rendering > **Blocks light** on
        objects with surfaces (Unreal's Cast Shadow; saved only when not its
        kind's own: off for the Player's stand-in body, on for the rest), also
        out of the per-vertex bake's shadow rays; game code
        `rendering.set_cast_shadows` / `casts_shadows` (C API 38). No cap
        across tubes: each is at most 12 lights and one shadow map, and Bevy's
        clusters light a pixel only with those in reach (the Apartment's four
        tubes: 32 lights, 4 cube maps; frame time not measured). The
        Apartment's three glowing strips have Blocks light off (their tube
        light is in front of them: they'd shadow their own wall). A tube
        with a cone (none can be placed yet: a placed Spot Light has no
        length) leaves places beside its middle's cone unshadowed, as its
        shadow map doesn't reach them. The key rides on Bevy 0.16's insides
        (a light's radius only used for soft shadows): recheck on upgrade
      - [x] Part 3a, the sun's shadows: the level's sun casts real-time shadows
        per pixel with cascaded shadow maps (Unreal: a movable directional
        light's), each reaching 3 times further than the one before. Low: 2 of
        1024 px up to 40 m, hard edges; Medium: 3 of 2048 up to 80 m; High: 4
        up to 150 m. They fade out over the last tenth, and end where the fog
        hides everything. Level Settings > **Sun shadows**
        (`NosEnvironment::sun_shadows`, on by default, saved only when off),
        which the per-vertex bake and the light on moving objects follow too.
        Spot and sun maps are at most 2048 px (they share one size in Bevy), so
        High no longer makes spot lights' sharper than Medium's. Checked on
        `test_level/tools/make_sun_test.py`'s level: the Apartment has no sun
      - [x] Part 3b, time of day (WORLD.md 2): Properties > Sky > **Time of day**
        in hours (`Sky::time`, off and not saved unless set; without one nothing
        changes), and a group of its own in game code, `sky.set_time_of_day` /
        `time_of_day` / `set_sun_shadows` / `sun_shadows` (C API 39; Unreal:
        turning the directional light, which its sky follows), until play stops.
        No clock in the engine. Worked out beside the saved settings each frame
        (`render/time_of_day.rs`, `EnvironmentNow`), so saving and undo never
        see it. Decided:
        - Noon is the light set in Level Settings, from the Sky's Height and
          Direction; the sun is up from 6 to 18 (no seasons or places on Earth)
        - Its light fades to none at the horizon; from about 18:35 to 5:25 the
          disc is the moon, across from it, with 0.12 of the sun's light, blue
          (`MOONLIGHT_COLOR`; until 2026-12-17 the disc's near white). In
          between (18:00 to 18:35, 5:25 to 6:00) there's no sun light and no
          shadow map. Sun shadows switches the moon's too
        - The sky's colours are its Night / Dusk / Day buttons' (its own rows
          greyed out; a picture keeps its colours, darker at night); the fog
          follows the horizon's, clouds change too
        - Per vertex the bake uses the time there is when it runs and stays so;
          the sky, fog, moving objects and what isn't baked follow
        - The sky doesn't light surfaces through an environment map. If it's to,
          `lit_per_pixel` needs Bevy's
          `environment_map::environment_map_light` added: it leaves out
          environment maps, irradiance volumes, lightmaps, transmission,
          clearcoat, anisotropy and emissive, none of which `NosMaterial` uses
          today
      - [x] Part 4, the Apartment:
        - The night goes by: the Night Sky has a Time of day, 03:14 as on the
          storage camera's clock, and the class `NightPassing` (C++, on
          "Passing Night") moves it on, 6 minutes a minute, until 04:30, so it
          never dawns. The Moonlight goes round the window with the moon (15°
          an hour) and ends at 75% of its light: per pixel its patch and the
          window bar's shadow creep across the floor. Decided: that spot light,
          not the level's sun, as the sun's light at the moon's 14° would change
          the opening; it starts exactly as before in both methods (fog and
          clouds in the level are now their noon colours, which 03:14 turns
          into the old ones). Per vertex the light in the floor stays as baked
          (Unreal's Static lights too); the moon and moving objects follow
        - The plant is a potted palm with cut-out leaves (`leaf.png`, `frond` in
          `make_furniture.py`), so the flashlight throws a cut-out shadow
        - The flashlight's shadows, close up at Low and Medium: clean. The
          kitchen tube's light came through beside two cupboard doors in
          stripes (Bevy reads a point light's shadow map 8 cm nearer the
          light): now 4 cm and 1 pixel off the surface
          (`POINT_SHADOW_DEPTH_BIAS`). That showed the neon sign's own shadow
          around it, so the sign no longer blocks light, like the neon strips.
          The stove's front edge has a toothed shadow at Low, as before
        - Frame times, mean ms of two runs of 6 s each (hidden runs of a dev
          build at 1920x1080, no vsync or limit, RTX 4070 Laptop, Core Ultra 9
          185H; compare them only with each other):

          | | Living room | Kitchen |
          |---|---|---|
          | Per vertex | 5.2, 5.1 | 5.7, 5.2 |
          | Per pixel, shadows Off | 5.0, 4.8 | 4.8, 4.3 |
          | Low | 8.1, 7.4 | 7.6, 7.2 |
          | Medium | 9.7, 8.6 | 8.8, 8.0 |
          | High | 10.4, 10.1 | 9.5, 9.4 |
          | Medium, tube lights' shadows off | 6.1, 5.8 | 6.7, 5.7 |
          | Medium, no CCTV camera | | 7.7, 7.7 |
          | Medium, the night going by | 9.4, 9.2 | |

          - Fixed: Medium was 16 to 19 ms. Every pixel looked through all its
            lights for a tube's shadow light once for each of the tube's parts,
            also for lights too far to reach it. `tube_shadow_of` now keeps the
            last tube's answer and `out_of_reach` skips the far ones; the
            picture is the same
          - What's left of the cost is mostly the four tubes' shadow maps (2 to
            4 ms): six pictures each, drawn again every frame even when nothing
            moves. Later, if needed: keep a map until something in it moves
            (Unreal caches its shadow maps)
          - Lit per pixel, the CCTV camera costs about 0.7 ms a frame
          - A changing time costs nothing measurable in the Apartment; in the
            small sunlit test level (Medium) 3.7 ms against 2.6
        - Time passing with the sun's shadows on (at 6 minutes a minute): the
          edges creep with a faint crawl along them (under 0.1% of pixels, at
          most 19 of 255 at a step), none when time stands still
- [x] Roadmap item 29 in parts (each builds, passes the tests, leaves the
      Apartment and the editor working both ways, and per vertex exactly as it
      was):
      - [x] Part 1, tone mapping and bloom, per pixel only: cameras keep light
        brighter than the screen (16-bit), then Bevy's bloom, then our one pass
        (exposure, tone curve, the level's colour levels and dither), then the
        screen effects. Widgets on the screen aren't touched; those in the
        world, TVs and CCTV pictures are. Exposure, Toe, Shoulder, Bloom and
        Bloom threshold in Level Settings and an Effect Volume's Picture
        section, each saved only when set, blended as Unreal's volumes; a
        camera's own from game code (`screen.set_picture_value`). Project
        Settings > Rendering > Tone Mapping (on) and Bloom Quality (Off, Low,
        Medium, High), players' with `settings.set_tone_mapping_enabled` /
        `set_bloom_quality` (C API 40). Decided:
        - Both on by default per pixel, as Unreal's: existing per-pixel levels
          get softer highlights and a faint glow. Both off, the picture is the
          old one to the pixel. Per vertex has neither
        - Our own tone curve (the Khronos PBR Neutral idea): Bevy's all change
          dark colours. Ours leaves everything under 0.8 of the screen's
          brightest (linear) as lit. Defaults: exposure 0, toe 0, shoulder 0.2,
          bloom 1, threshold 0.8
        - No exposure that adapts by itself (Unreal's does): a horror level's
          dark should stay dark
        - View modes that show numbers as colours (Unlit, Light Count...) skip
          both
        - The editor's lines (boxes, grid) are in the picture, as they were
          for screen effects, so a strong exposure or bloom changes them too
      - [x] Part 2, ambient occlusion, per pixel only: Ambient occlusion (how
        strong) and Occlusion radius in Level Settings and an Effect Volume's
        Picture section, as part 1's; Project Settings > Rendering > Ambient
        Occlusion Quality, players' with
        `settings.set_ambient_occlusion_quality` (C API 41). Decided:
        - Our own (`ambient_occlusion.rs`, `.wgsl`; GTAO), not Bevy's: Bevy's
          has no radius or strength and leaves a grain meant for its temporal
          anti-aliasing. It's drawn in the place of Bevy's, the only way to give
          a surface's shader a picture of the view; recheck on upgrading Bevy.
          Bevy still makes three pictures we don't use (about 18 MB at 1080p)
        - Darkens ambient light and the lamps' bounced light, never a light's
          own. The bounce stays stopped by its lamp's shadows (item 28), or it
          would light the next room; this multiplies what's left, so no corner
          is darkened twice
        - On by default at Medium, strength 1, radius 1 m: at 0.5 m it hardly
          showed in the dark Apartment. Existing per-pixel levels get slightly
          darker corners. Off, the picture is the old one to the pixel
        - Glass, glows and particles neither darken nor are darkened
        - Cost at 1920x1080 (four hidden runs of a dev build, living room and
          kitchen, RTX 4070 Laptop, the quality swapped every 60 frames so the
          machine's drift falls on all alike), added to an 11 ms frame: Low 0.1
          to 0.7 ms, Medium 0 to 0.5, High 0.5 to 1.2. Off against Off came out
          up to 0.4 apart, so Low isn't measurably cheaper than Medium here.
          Whole runs compared with each other can't show this: one program
          alone varied by over 2 ms
        - Known: with something close in front of a wall the view is right up
          against, faint streaks, alike at Low and Medium, nearly none at High
          (seen only in Lighting Only with bright ambient light); at Low, thin
          seams look slightly dashed
        - The backs of faces are left out of what it looks at, as they are of
          the picture (`leave_out_backs`): Bevy keeps them, and each was a hole
          showing the clear colour. Shadow maps still have them
      - [x] Part 3, volumetric fog with light shafts, per pixel only: air that
        light shows up in, cut by what's in the light's way. Volumetric fog (how
        thick: the share of light lost in a metre), Fog brightness, Fog
        scattering and Fog distance, in Level Settings > Fog and an Effect
        Volume's Picture section, as part 1's; a light's **Fog glow** and Level
        Settings > **Sun fog glow** (Unreal's Volumetric Scattering Intensity;
        saved only when not 1), from code `light.set_fog_glow` / `fog_glow`,
        `sky.set_sun_fog_glow` / `sun_fog_glow`; Project Settings > Rendering >
        Volumetric Fog Quality, players' with
        `settings.set_volumetric_fog_quality` (C API 42). Decided:
        - None until a level's is set above 0, so existing levels are the same
          to the pixel; quality starts at Medium
        - Our own (`volumetric_fog.rs`, `.wgsl`, `_sum.wgsl`, `_grid.wgsl`), as
          Unreal's: the view cut into a block of cells, finer near the eye,
          each lit, added up from the eye outwards, and read by every surface in
          its own shader. Not Bevy's: that's drawn over the finished picture, so
          glass and particles in fog come out wrong; it finds lamps only where
          the fog starts; it doesn't know our tube lights' shadows; and its
          jitter needs temporal anti-aliasing. Ours has no grain, and no jitter
          that changes from frame to frame
        - Surfaces get it through Bevy's picture for blurring glass
          (`view_transmission_texture`), the only free place a surface's shader
          can be given one; a view that shows such glass has no fog (see Known:
          none of ours does with PS2 Materials on). Recheck on upgrading Bevy
        - With the level's distance fog (Fog > On): a thing is hidden by
          whichever hides more, never by both; the distance fog's colour fills in
          only what this one leaves. This one ends where that one hides
          everything, or at Fog distance (60 m). Either goes without the other
        - The sky gets all of the fog in front of it. It has no colour of its
          own, so it follows the time of day with the sun, moon and ambient light
        - Every light shows, shadowed as it shadows surfaces; one with Shadows
          off, or with Shadow Quality Off, shines through walls in fog as it does
          on surfaces. Ambient light counts a quarter, as nothing shadows it: all
          of it would grey every dark corner and drown the shafts
        - Moonlight is faint, so its shafts hardly show without a Sun fog glow of
          10 or 20; outdoors that much makes all the fog bright
        - Not in the Top, Front... views, thumbnails, Show > Fog off, or view
          modes without fog. A view with fog is drawn in 16-bit colour with tone
          mapping and bloom off too, so colour levels and dither come last
        - Cost at 1920x1080 (three hidden runs of a dev build, RTX 4070 Laptop, the
          quality swapped every 100 frames in a mixed order), added to a 12.4 ms
          frame in the Apartment's opening made foggy, with the flashlight on:
          Low 0 to 0.6 ms, Medium 1.2 to 1.7, High 3.7 to 4 (after it was given
          fewer cells; about 6 before); to the test hall's
          7.6 ms: 0.4, 0.5 and 1.3. Off against Off: up to 0.35 apart. It grows
          with the lights in reach (the Apartment's tubes are 32)
        - Memory for each view with fog, worked out, not measured: at 1920x1080
          its two pictures of the cells take 4 MB at Low, 15 at Medium and 35 at
          High (576x433, 960x991 and 1498x1441, 8 bytes a pixel). With tone
          mapping and bloom off, 16-bit colour adds to that
        - Known: a lamp's glow and a narrow cone's tip are as coarse as the cells
          (12 pixels at Medium), so the tip shifts a little as the view moves; shafts of
          thin bars run together; blob shadows in fog are drawn as without, as in
          the distance fog
        - Known, with Project Settings > PS2 Materials off: models keep Bevy's
          materials, and only our own surfaces' shader reads this fog, so no
          model is in it; and glass with Blender's Transmission stays glass that
          blurs, so the whole view's fog goes while any is in view. With PS2
          Materials on, a model with Transmission spawned during play can blink
          the fog off for a frame, until its material is changed to ours
        - Known: with tone mapping and bloom both off, going into an Effect Volume
          with fog switches the camera to 16-bit colour, which every surface needs
          new pipelines for: the first time it can hitch, or leave surfaces out
          for some frames
        - Wanted later: less fog higher up, a colour of its own, fog in a box that
          shows from outside (Unreal: Fog Height Falloff, Volumetric Fog Albedo,
          Local Fog Volume)
      - [x] Part 4a, the effects fixed and tuned. Per vertex, and per pixel with
        the effects off, the picture is the old one to the pixel. Decided:
        - The holes ambient occlusion left for some frames in surfaces drawn for
          the first time are gone: while any pipeline is still compiling, the
          depth it looked at is cleared again before the picture is drawn
          (`ClearDepthNode`), so such a surface is only missing, with what's
          behind it there. Chosen over leaving each surface out of that depth
          until it's ready: Bevy doesn't say which those are. Costs nothing once
          all is compiled
        - Default Shoulder 0.2, as in part 1. This part had made it 0.4, the most
          detail in walls right by a lamp of 0.2 to 0.5 compared; the user chose
          0.2 over 0.4 on 2026-12-17: brighter highlights, less detail in walls
          close to a lamp. Everything under 0.8 of the screen's brightest
          (linear) is as lit. Other kinds of curve gained little
        - Very bright colours keep their hue: the white is mixed in as it looks
          (square roots), not as light, which turned pink to salmon and cyan to
          mint. Changes only very bright colours, also in levels with a Shoulder
          of their own
        - The bedroom neon's tube reads fainter per pixel because nothing unlit
          could be brighter than its colour, while the wall by the light can.
          New: **Glow brightness** on a shape that glows and on any model
          (Properties > Material; saved only when not 1), above 1 with bloom
          around it, only per pixel. What the Apartment's tube gets is 4b's
        - The flashlight within 1 m of a wall was nearly white at either Shoulder.
          New: a light's **Fades evenly** (off; saved only when on):
          per pixel it fades to its Reach as per vertex, not with 1 / distance²
          (Unreal: Use Inverse Squared Falloff, off); from code
          `light.set_fades_evenly` / `fades_evenly` (C API 43). Not a source
          radius: it only helps nearer than the radius. Turning it on for the
          Apartment's flashlight is 4b's. It's told to the shaders by Bevy's
          unused switch for lightmapped things; recheck on upgrading Bevy. With
          PS2 Materials off, models don't follow it
        - A level's Exposure counts once on a TV showing a camera: in the room's
          view, not in the camera's picture too. An Effect Volume's where the
          camera stands, and the camera's own, still do
      - [x] Part 4b, the Apartment and the README's pictures. Per vertex (the
        default) the Apartment is the old one to the pixel. Decided:
        - The shaft was the Moonlight's (a spot light `NightPassing` moved, not
          the level's sun). **Changed 2026-12-17**, as the user saw that lamp in
          the sky like a flashlight: the sky's own moon shines in (Level Settings:
          Sun intensity 18, Sun fog glow 6), 22° high at 03:14 (was 14°, whose
          light would end in the kitchen), and goes round by itself; the spot is
          gone. It's in an Effect Volume over the living room and kitchen,
          one open space, not the whole level: the bedroom and storage have no
          window, so fog there would only grey the dark (and the storage
          camera's picture) and cost time
        - Thin air (Volumetric fog 0.01) with a strong Moonlight in it (Fog glow
          12), not thick fog: only the shaft shows, the rest stays as dark.
          Scattering -0.3, so the window itself, seen towards the light, isn't
          white; Fog distance 10 m, the room's length
        - The room's lamps have a Fog glow of 0.15 (at 1 the sign reddens the
          dark corner by the window) and the four fill lights 0: they're no real
          lamps, and without shadows they'd shine in the air through walls
        - Glow brightness 3 on the bedroom's tube, the VHS sign and the kitchen's
          neon strip. Since 2026-12-17 the VHS sign's light comes from its
          letters: a short tube light on each of V, H and S and a cyan one on the
          underline, 14 cm in front (nearer, each light shows as a spot on the
          board), instead of one 1.4 m tube 38 cm off the wall. A light on each
          stroke looked the same. With tone mapping and bloom off the sign's pink turns a bit
          lilac, as colours above 1 are cut off; left so
        - The `Flashlight` class: Fades evenly (a wall half a metre away keeps its
          wallpaper) and a Fog glow of 0.5, both fields. Its brightness and reach
          are unchanged: at 3 m and in the storage it lights as before
        - The README has a row more, the window, as none of its four spots shows
          the shaft
        - Known: from inside, the rain outside the window is in the shaft's mist,
          as the fog is the view's: the dark ground below the sky turns grey-blue
        - Frame times, in ms, the medians of two runs, one each (hidden, no vsync or limit,
          1920x1080, the same laptop as item 28's; shadows at Medium). Each run
          swapped the settings every 100 frames in a mixed order, 6 rounds (4 in
          release). Living room, kitchen and window are the README's spots:

          | Dev build | Living room | Kitchen | Window |
          |---|---|---|---|
          | Per vertex | 6.2, 7.8 | 6.7, 6.3 | 7.3, 6.2 |
          | Per vertex, flashlight on | 6.7, 8.0 | 6.6, 7.0 | 7.4, 6.8 |
          | Per pixel, effects Off | 9.6, 10.8 | 9.9, 10.4 | 10.1, 11.6 |
          | Off again (the noise) | 9.9, 10.9 | 9.6, 10.1 | 10.4, 10.1 |
          | Only Tone Mapping | 10.0, 10.9 | 10.0, 9.9 | 10.4, 11.1 |
          | Only Bloom, Medium | 10.6, 12.1 | 10.0, 10.5 | 10.7, 11.5 |
          | Only Ambient Occlusion, Medium | 10.4, 11.5 | 9.6, 10.7 | 10.8, 10.6 |
          | Only Volumetric Fog, Medium | 11.2, 12.2 | 10.5, 11.7 | 9.9, 10.3 |
          | All at Medium (the default) | 11.0, 12.1 | 10.9, 11.9 | 11.7, 11.2 |
          | All at High | 14.0, 14.9 | 14.4, 15.6 | 12.5, 13.5 |
          | Off, flashlight on | 10.1, 10.8 | 10.1, 10.1 | 10.5, 11.1 |
          | All at Medium, flashlight on | 11.1, 12.3 | 11.3, 12.0 | 11.9, 11.1 |
          | All at High, flashlight on | 14.9, 15.7 | 15.4, 16.8 | 13.2, 14.0 |

          | Release build | Living room | Kitchen | Window |
          |---|---|---|---|
          | Per vertex | 5.3, 5.4 | 5.7, 5.2 | 6.0, 6.0 |
          | Per vertex, flashlight on | 5.5, 4.9 | 5.4, 4.9 | 5.8, 5.8 |
          | Per pixel, effects Off | 8.8, 7.9 | 8.8, 7.7 | 8.6, 8.4 |
          | Off again (the noise) | 8.4, 7.7 | 8.4, 7.6 | 8.7, 8.5 |
          | Only Tone Mapping | 8.3, 8.1 | 8.8, 8.5 | 8.6, 8.4 |
          | Only Bloom, Medium | 9.1, 8.3 | 9.3, 8.8 | 9.2, 9.4 |
          | Only Ambient Occlusion, Medium | 8.9, 7.9 | 8.5, 8.3 | 8.9, 9.0 |
          | Only Volumetric Fog, Medium | 9.6, 9.3 | 10.4, 10.1 | 8.8, 9.2 |
          | All at Medium (the default) | 9.9, 9.4 | 10.6, 10.2 | 9.8, 10.4 |
          | All at High | 13.2, 12.4 | 14.2, 13.5 | 11.7, 12.0 |
          | Off, flashlight on | 8.4, 8.0 | 8.7, 7.7 | 8.8, 8.7 |
          | All at Medium, flashlight on | 10.3, 9.6 | 10.9, 10.3 | 9.7, 9.2 |
          | All at High, flashlight on | 14.3, 13.5 | 14.5, 14.5 | 12.2, 12.2 |

          - All effects at Medium add 1 to 2.5 ms, most of it the fog (at the
            window the bloom); at High 2 to 6. The dev build was measured at
            Shoulder 0.4, the release build at 0.2. Off against Off came out up to 0.4 apart in a release
            build and 0.4 in the dev build, but 1.5 in its second run at the window,
            so that column's second numbers say least
          - The flashlight adds nothing that can be told from the noise but at
            High, where it's up to 1.2
          - A release build saves about 1 to 3 ms
          - Item 28's times can't be compared with these: whole runs of one
            program differ by over 1 ms, and its spots aren't written down. Not
            measured: a visible window
- [x] **Effects** (item 29): volumetric fog and light shafts, bloom, ambient
      occlusion and tone mapping, set in Effect Volumes and Level Settings, each
      with an on / off or quality setting for players
- Later: glow brightness from game code (a neon that flares up), with "Material
      settings in the editor"
- Later, a bug: per vertex, what glows on a Static model is darkened by its baked
      light, so the Apartment's living room TV is dark purple instead of light
      blue (seen), and very likely the bedside lamp's shade is too dull. Cause:
      `bake.rs` writes baked light into the vertex colours of every Static
      surface, and `nos_vertex_lit.wgsl` starts an unlit surface from its vertex
      colour. Per pixel is right. A fix must keep vertex colours that are real
      tints (particles), and changes the default picture
- Later, a bug: some textures are drawn without their mipmaps. Seen:
      MapsTest's floor and wall have none per vertex, but do per pixel, every run;
      one more system in `Update` took them away there too. The cause: Bevy tells
      of a new image (`AssetEvent::Added`) in `PostUpdate` and sends it to the
      graphics card that same frame, but `prepare_textures` (`render/mod.rs`)
      adds the mipmaps only in the next frame's `Update`. A material waiting for
      that image has taken the first one by then, and Bevy doesn't give a
      material its image again when only the image changes. Likely fix: add the
      mipmaps in `PostUpdate`, after Bevy's `AssetEvents` set, before the image is
      sent. It changes the per-vertex picture, so as a task of its own
- [x] Two-sided surfaces (Unreal's Two Sided): Properties > Leaves > Show both
      sides, our own setting, off by default (glTF's `doubleSided` isn't read: Blender
      writes it on nearly everything). Item 30 part 3b, [World building](WORLD.md)
- Later, a bug seen in item 30 part 3b: per pixel, a TV showing a camera's picture
      has a fine pattern of stripes over plain colour (sky, fog) when the level's
      Dither is on, and none with it off; per vertex the sky is one flat colour and
      shows none. Older than the wind (same with it at 0). Cause as far as known: the
      camera's picture is dithered in its own 4x4 pattern at its own size, then
      drawn on the screen with sharp pixels and no smaller copies, so the two
      patterns beat against each other. Likely fix: no dither in pictures cameras
      draw for TVs, or dither them after they're scaled. Changes the look of TVs
- Later: objects with a negative scale (mirrored) are drawn inside out, in both
      lighting methods: Bevy's main pass always takes the same side of a face
      for its front, and mirroring turns it over
- Later: a `StandardMaterial` converted to `NosMaterial` without glTF data
      (one made in code, not from a model) still gets Bevy's roughness 0.5
      (`convert_gltf_materials`, `render/mod.rs`), not `NosMaterial`'s matte
      default of 1; and shapes placed in the level can't be given a roughness
      (always matte per pixel), wanted with "Material settings in the editor"

## 8. Light settings (roadmap item 33)
Asked by the user: Unreal's point and spot light properties looked through, the
useful ones taken in our own names (rule 15). Lights already have Brightness
(Unreal: Intensity), Colour, Reach (Attenuation Radius), Tube length (Source
Length), Cone, Shadows, Mobility (Cast Static / Dynamic Shadows), Fog glow
(Volumetric Scattering Intensity), Fades evenly (Use Inverse Squared Falloff off)
and Flickers.
- [x] Warmth in kelvin, with "Colour from warmth" (Use Temperature, Temperature):
      believable lamps at once (candle about 1900 K, old bulb 2700 K, tube 4000 K,
      moonlight about 8000 K). Only works out a colour: free, both methods (part 1)
- [x] Bulb size (Source Radius): softer shadow edges and wider shiny spots, per
      pixel. Soft edges cost GPU time: measured (part 3)
- [x] Bounce (Indirect Lighting Intensity): how much of its light bounces, in the
      bake and per pixel, so a strong neon doesn't colour the whole room (part 2;
      a spot light's per pixel waits for item 39's lightmaps)
- [x] Fade curve (Light Falloff Exponent): with Fades evenly, how fast it dies off
      toward its Reach (part 2)
- [x] Shine (Specular Scale): its shiny spots per pixel, for a flat matte look
      (part 2)
- [x] Shadow offset and Shadow offset on slopes, in an Advanced fold (Shadow Bias,
      Shadow Slope Bias): against speckled or floating shadows, per light. Bevy has
      both (`shadow_depth_bias`, `shadow_normal_bias`) (part 3)
- [x] Shadows in fog (Cast Volumetric Shadow): off saves time where nobody sees the
      light's shaft (part 3)
- [x] Light groups 1 to 3 (Lighting Channels): a light lights only objects in its
      groups, set on objects too. No cost seen in either method (part 4)
- [x] Each in game code, Rust and C++, as the other light settings are; and
      `set_tube_length` / `tube_length` (part 1)
- [x] The Apartment: warmths on its lamps (part 5)

### Roadmap item 33 in parts (planned 2026-12-18)
Each part: its settings in Properties > Light, saved in the level (written only
when not the default), in game code in Rust and C++ (`NOS_API_VERSION` up),
tested, a DOCS_TODO line each; a light at the defaults looks exactly as before in
both lighting methods (pictures and the bake's fingerprint compared).
- [x] **Part 1: Warmth, and the tube's length from game code.** Colour from
      warmth and Warmth (1000 to 15000 K, 6500 white, as bright as white),
      both methods, any light (added spot lights too); `light.set_warmth`,
      `set_colour_from_warmth`, `set_tube_length` and their getters. Done
      (`render/warmth.rs`; the C++ in `tests/cpp/LightProbe.cpp`)
- [x] **Part 2: how it fades and shines.** Fade curve (0.5 to 16, 2 as before),
      per vertex, and with Fades evenly per pixel and in volumetric fog; Shine
      (0 to 2) per pixel; Bounce (0 to 6) in the bake, and per pixel in a point
      light's light back from the room (Bevy gives no bounce, the engine's own
      20% is what's scaled). A spot light has none per pixel: with item 39.
      `set_` / getters of each, Rust and C++. Bevy's lights have no place for
      them: written into two numbers it sends and leaves 0
      (`render/light_settings.rs`; recheck when Bevy is upgraded). Also, from
      part 1's review: a light's shape drawn in the colour it shines, and
      `set_tube_length`'s comment
- [x] **Part 3: its shadows per pixel.** Bulb size (metres across, 0 to 2, 0 as
      before): soft edges and wider shiny spots, tubes too. Soft edges are our own
      (`render/soft_shadows.wgsl`): Bevy's are experimental, take a size in no unit
      (a 10 cm bulb does nothing) and are grainy without temporal anti-aliasing.
      Hard with Shadow Quality Low; volumetric fog's shadows stay as they were.
      Shadow offset (0 to 0.5 m) and on slopes (0 to 10 shadow map pixels) in an
      Advanced fold, each kind of light's values as before its defaults; Shadows in
      fog. `set_` / getters of each, Rust and C++. Cost: SESSION_LOG, session 133.
      Also, from part 2's review: Bounce's hint and `LightLooks::bounce`'s comment
      - Later: soft edges for shadows in volumetric fog, and for the sun's
      - Later: under a big bulb a thin thing's faint shadow is dotted (16 places
        looked at); more places would cost more
- [x] **Part 4: Light groups 1 to 3** (`render/light_groups.rs`, which says what
      they mean). A light lights only objects that share a group with it; both in
      group 1 until set; Properties > Light and > Rendering; `light.set_groups` /
      `in_group`, `rendering.set_light_groups` / `in_light_group`, Rust and C++.
      - As Unreal: an object in other groups still stops a light's light; the sun
        and the light from all around light everything; volumetric fog shows every
        light; what's attached to an object has its own. Unlike Unreal they count
        in the bake too (there not for Static lights), and on see-through things;
        what comes back from a lit surface goes to all. Per pixel a point light's
        Bounce goes to its groups only, as its own light
      - How: an object's groups in three free bits of the flags Bevy sends with
        each mesh, so no extra materials or draws; a light's beside its Shine, per
        vertex beside its colour; written only where not group 1. Recheck when
        Bevy is upgraded. Cost: SESSION_LOG, session 134
      - From part 3's review: the same bake every run (surfaces and lamps in an
        order from the level, not from loading); the hints on fog and on slopes;
        a search no longer leaves the Advanced fold open
      - Later: groups for the sun too (Unreal's directional light has channels)
- [x] **Part 5: the Apartment.** In the level and its lamps' prefabs, the mood kept:
      - Warmth: the Bedside Lamp 2500 K and white (an old bulb behind its shade; as
        bright as its orange was), the Ceiling Tube Light 4000 K and greenish (an old
        tube). Neons, the TV, the standby lamp and the blue fill lights are
        coloured on purpose: none
      - Bulb size 0.12 m on the Bedside Lamp, whose hard shadow on the wall showed; on
        the TV and the tube nothing showed, so none
      - Shadows in fog off on the 7 lights of the living room and kitchen, whose shafts
        nobody sees (the moon makes the one that shows): 4 to 5 ms a frame. Left on in
        the bedroom and storage: their light would glow through the wall into the fog
      - The flashlight stays in group 1: the player has no hands, and a held tape is
        at the edge of its beam, hardly lit (3 of 255)
      - From part 4's review: what light reaches something in no group, said in full;
        what game code sets on a part of an object goes back on Stop; the bake's
        sorting off the main thread

Left out on purpose:
- Intensity Units: lights are set by eye, and per-vertex light isn't physical, so
  candelas or lumens would mean nothing. Soft Source Radius: Bulb size covers it.
  Affects World: Visible does it, also while playing. Diffuse Scale: it's Brightness
- Shadow Resolution Scale, Shadow Filter Sharpen: Shadow Quality sets them for all
  lights, so the cost stays predictable
- Contact shadows (all four settings): not in Bevy; later, if a level needs them
- Cast Translucent Shadows, Affect Translucent Lighting: see-through surfaces cast
  no shadow on purpose, and are lit like the rest
- Transmission, Cast Deep Shadow, Deep Shadow Layer Distribution: no skin-like
  materials or hair strands. Ray tracing, MegaLights, Nanite settings: none of those
  here, and not the PS2 look
- View Lighting Channels, Cast Shadows From Cinematic Objects Only: Light groups and
  the cutscenes item cover them. Inverse Exposure Blend: no automatic exposure.
  Force Cached Shadows: caching is the engine's own job (item 32). Ray End Bias: for
  ray tracing; a lamp's own shade is left out with its object's Blocks light

## 9. Lightmaps: baked lights per pixel (roadmap item 39)
Asked by the user: lights that never move or change, baked the old-school way so
per-pixel lighting costs little while playing (Unreal: Static lights, Lightmass,
Build Lighting). Per vertex, Baked lights are already baked into vertex colours;
this gives the per-pixel method the same, with sharper baked shadows on big flat
walls and floors than their few vertices can hold.
- [x] A light's Mobility **Baked** (Light section) also means baked per pixel: its
      direct light, soft shadows and bounce go into lightmaps, a texture per object
      (Bevy: `Lightmap`), made by Build > Bake Lighting as the vertex colours are.
      Nothing of it is worked out while playing. **Dynamic** lights (the
      flashlight, anything game code moves or switches) stay real time and add on
      top; **Both** keeps its baked light and adds its live shine (part 1 but
      the bounce, which is part 2's)
- [x] A second UV set per model for its lightmap (Unreal: Light Map Coordinate
      Index): from Blender (the [Blender guide](../blender_guide.md) says how), or
      made by the engine when a model has none; shapes get their own (part 1)
- [x] Lightmap resolution per object (Unreal: Light Map Resolution), with a
      project default, and a view mode showing how dense it is (part 3a)
- [x] Moving things (the player, doors, props with physics) lit by the baked
      lights through light probes in a grid over the level, baked at the same time
      (Unreal: Volumetric Lightmap; Bevy: irradiance volumes), so they don't stand
      out unlit or wrongly lit (parts 2a and 2b)
- [x] The sun and moon: time of day moves them, so a level using it keeps them
      Dynamic; a fixed sky can bake them (part 3b)
- [x] Each light's Bounce and Fade curve (item 33) in the lightmaps as in the
      vertex bake, a spot light's Bounce too, which per pixel does nothing yet
      (part 2a)
- [x] Shiny spots: baked lights give none per pixel (as Unreal's Static lights
      without reflection captures); Both keeps them where wanted (part 2b)
- [x] Each Mobility from game code as it is now; baked lights refuse moving or
      changing while playing with a warning, as Unreal's Static lights (part 3a)
- [x] The Apartment: its lamps baked per pixel, the flashlight live; frame times
      measured against live per-pixel and per-vertex lighting; bake time and
      lightmap memory written down; the README's pictures (part 4)

### Roadmap item 39 in parts (planned 2026-12-21)
Per vertex nothing changes in any part: the vertex colours bake stays as it is.
- [x] **Part 1: lightmaps per pixel, their direct light and soft shadows.** Build >
      Bake Lighting lit per pixel bakes them, in the background with its toast as
      the vertex bake, from the same lights (Baked and Both, their Light groups),
      static objects and shadow casters. A texel gets what the light gives a matte
      surface per pixel in real time (Bevy's falloff, cones, tubes as rows, Fades
      evenly, the 20% back from the room), times how much of the lamp it sees: soft
      shadows from its Bulb size. Lightmap UVs: a model's second UV set if it fits
      (in 0 to 1, not overlapping), else made by the engine (pieces facing one of six ways, laid flat and packed, the same
      every time), at 16 texels a metre (fewer on an object over 1024 across);
      packed on 256 to 2048 textures (Rgb9e5). Kept in `<level>.lightmaps` beside
      the level (written as a bake ends, or at the first save), read as it opens,
      by a game too and by Play in Its Own Program; an object knows its lightmap by
      where it is (to a ten-thousandth, as a level gives it back) and its shape,
      so a moved one has none until baked again; read only once lit per pixel. Shown
      per pixel only (on a copy of the mesh with its place on the pages as second
      UVs, its page among its mesh's flags, the pages in every material; not
      Bevy's `Lightmap`, which panics in 0.16 once lightmapped objects go): the
      shader leaves out a Baked light's real-time light there, and a Both light's
      diffuse (its shiny spots stay); Baked Lighting shows the lightmap. What has
      none (moving things) is lit by them in real time as before
      (`lightmap/`)
- [x] **Part 2: bounce and light probes.** Light bounced off what it lands on,
      as the vertex bake's (each light's Bounce, a spot's too), and ambient
      occlusion, in the lightmaps instead of the 20% from the room; a grid of light
      probes over the level baked with them (Unreal: Volumetric Lightmap; Bevy:
      irradiance volumes) lighting moving things, so a Baked light needs no
      real-time light per pixel any more: its light and shadow maps go, which is
      the speed. In two:
  - [x] **2a: bounced light.** Each static object gives back what the Baked and
        Both lights give each texel of its lightmap (its corners if it has none),
        times its colour and each light's Bounce (a spot's too), and each texel
        gathers it from all around, darkened
        by the bake's ambient occlusion (as Lightmass's on its indirect light), in
        place of the 20% from the room. Light probes in a grid over the static
        objects (`BakeSettings::light_probe_spacing`, 1 m, further apart past
        32,768), each the bounced light a matte surface there gets facing the six
        ways along the axes (one inside something takes its neighbours'), kept in
        the lightmaps file (version 2) and shown per pixel as one of Bevy's
        irradiance volumes: its texture is one Bevy's view already has, so the
        surface shader still reads 16 textures (the shader finds the volume in the
        view's list itself: Bevy 0.16.1's clusters count volumes but don't list
        them; recheck on upgrading Bevy and go back to `query_light_probe`). What
        has no lightmap gets that
        light where the probes are, in place of the share Baked and Both lights
        give back in real time; their own light stays live on it. Baked Lighting
        shows the probes' light on it
  - [x] **2b: Baked lights off the graphics card.** Their own light in the probes
        too (Baked lights' in group 1 alone; not Both lights', which stay live on
        what moves), and each Baked light that was baked (the file, version 3,
        naming them by where they were and their cone and tube length, as an
        object knows its lightmap) with no real-time light or shadow map per
        pixel (`InLightmaps`), so what moves loses its real-time shadows from
        them (as Unreal's Static lights); one not baked (no bake, a version 2
        file, added or moved in the editor since, other Light groups) stays live;
        while playing one baked stays so whatever game code does but make it
        Dynamic. Volumetric fog, decided (the coordinator for the user, as Unreal:
        Static lights add no live light to volumetric fog): the fog takes the
        probes' light (the six ways' average, Baked lights' and the bounce), so
        their live glow in it goes, whatever their Fog glow; a lamp whose sharp
        beam in fog matters is set to Both. The Apartment's Fog glow 6.0 is the
        Moonlight's, a Directional Light, never baked: nothing to change; its 5
        Baked lamps of Fog glow 0.15 look the same in fog (pictures). Frame times
        (the game hidden at the start in the living room, 1600x900, no vsync,
        Per-pixel at High, frames 120 to 595, the dev build as before, Unreal
        Editor open, three rounds back to back): live per pixel 21.6 / 25.7 / 26.9
        ms, baked as in 2a 22.2 / 27.3 / 27.0, baked now 19.2 / 19.3 / 23.9:
        about 4 to 5 ms a frame (some 18%) less than 2a, which had cost a little
        more than live. Found: the neon sign's board, a movable model
        right behind the sign's four Baked tubes, loses their pink halo (from the
        probes, 1 m apart); made static it gets it back in its lightmap but its
        letters change per vertex, so it's left for the user (part 4)
- [x] **Part 3a: per object and per level** (done: Properties > Rendering >
      Lightmap Resolution in texels a metre, 0 the project's, Project Settings >
      Rendering > Lightmap Resolution, View Mode > Lightmap Texels; Baked lights'
      setters and moves refused in play with a warning, `light.mobility` (C API 61);
      "Lighting needs baking" over the viewport for objects and Baked or Both lights
      moved, added, gone or changed since the bake (file version 4), matched by shape;
      the lightmaps file deleted, duplicated and listed with its level (levels can't
      be renamed or moved in Assets); a one-texel border round each square; Bake
      Bounds (Unreal: Lightmass Importance Volume), round the Apartment's flat;
      surfaces just past the probe grid's edge take its edge's light, fading out
      over one probe spacing)
- [x] **Part 3b: the rest of per level** (done: a Directional Light's Mobility,
      Dynamic unless set, baked when Baked or Both and no time of day moves it, a
      Baked one with no real-time light once baked, `light.mobility` and refusals
      for it (C API 62); pages sized in 64-texel steps and empty texels written as
      runs (file version 5); a material, Lightmap Resolution, Light groups, Blocks
      light, the project's texels a metre, Bake Bounds and the sun counted as
      needing baking; Effect Volume > Fog baked light; volumetric fog past the
      probe grid fading out as surfaces do. Denser probes and lightmaps for copies:
      Later, below)
- [x] **Part 4: the Apartment** (done: its lamps' Baked / Both / Dynamic choices
      checked and kept (the Ceiling Tube Light and TV Light flicker and an event
      turns the first off, the Moonlight's time of day moves it, the flashlight is
      game code's: Dynamic; the rest Baked), per vertex unchanged. Measured (the
      game hidden at its start in the living room, 1600x900, no vsync, the
      user's Per-pixel at High, frames 120 to 595, dev build, no Unreal Editor
      running, three rounds back to back): per vertex 11.0 / 12.2 / 12.6 ms,
      live per pixel 28.8 / 28.1 / 28.2, baked per pixel 19.3 / 21.2 / 20.9;
      the bake 7.3 to 8.3 s (83 objects, 999,843 texels, 720 probes); lightmaps
      one 1408-texel page, 7.9 MB on the graphics card and as much kept in
      memory, 17 KB of probes, 1.08 MB on disk; the copied meshes 222,660
      corners, 10.1 MB (the meshes they're copied from 46,740, 2.4 MB, kept
      too), on the card and in memory; no batching lost (no two lightmapped
      objects shared a mesh). The hitch as they're first shown: 77 ms then 29
      ms in the editor as a bake lands (writing the file 31 ms and its bytes 7,
      the copies 11, the textures 6), about 0.1 s more while a game loads; the
      0.2 s was a picture run compiling shaders in the frame; left for Later.
      Fixed: each frame in the game every lightmapped object was looked up
      again (about 1 ms a frame), as Bevy marks every static mesh changed then;
      one where it was found last isn't. The README's three pictures (per
      vertex, live, baked). The VHS sign's board: still the user's choice,
      (c) as now; (a) made static, nothing in the C++ or the level's events
      moves or switches it; (b) its tubes Both, about 5 ms a frame more
      (25.3 / 25.8 / 26.5))

Later, for item 39 (left out of part 3b, with why):
- Light probes denser near surfaces (less light leaking through walls and
  floors, Unreal's Volumetric Lightmap bricks): Bevy 0.16's irradiance volume is
  one regular grid a texture, so it needs bricks of our own in the shader or
  several nested volumes; measure the leaking in the Apartment first (part 4)
- Lightmaps for copies (foliage, scattered meshes, Unreal's instanced static
  meshes' per-instance lightmaps): each copy would need its own lightmap place
  passed per instance, which breaks the one draw for all copies; until then they
  take their light from the probes
- A texture's pixels edited on disk isn't counted as needing baking (only which
  file a material uses): a hash of every texture would cost each frame something
  changes; Unreal counts a texture reimport
- A Both light may be moved and changed by game code while playing, though its
  light is baked, as Unreal's Stationary lights can't be moved (they may change
  colour and brightness, which their baked light then doesn't follow). This may
  change to Unreal's rule; for now it behaves as before
- A Directional Light is Dynamic unless set, so older levels look as they did;
  Unreal's default is Stationary
- The hitch as lightmaps are first shown (part 4): in the editor 77 ms in the
  frame a bake lands, then 29 ms; the lightmaps file's bytes and writing (38 ms)
  could go to a thread of their own, and the meshes' copies (11 ms) be made
  with the bake; in a game it's part of loading (about 0.1 s more)
- The editor's frames while a bake runs: 100 to 300 ms each now and then (the
  bake takes every core; Unreal's Lightmass runs as a program of its own); a
  bake that leaves a core or two to the editor
- [x] In the Apartment's game Bevy marked every static mesh changed every frame
  (Passing Night moves the moon, lights flicker): `sync_material_uniforms` put the
  level's sun, ambient, fog and per-vertex lights in every `NosMaterial`'s own
  uniform. Done in item 47 part 1: they're in one buffer all materials share
  (`render::level_light`, `LevelLight`, binding 115, written to the graphics card
  each frame as the wind's is); a material's own uniform keeps only a light of its
  own (`OwnLight`). Numbers in the session log (Session 205)
- A model reimported in place (the same handle, the asset changed) keeps
  showing its old lightmapped copy until the object moves or the lightmaps
  change (it holds the copy, not the original)
- The VHS sign's board (part 4): the user to choose (a) static, (b) its tubes
  Both, or (c) as now (pictures in session 168)
