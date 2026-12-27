# Materials and the Material tab (roadmap item 46)

Asked by the user on 2026-12-21 as a big item of its own, to grow over many parts
before the other long-term milestones in [FUTURE_MILESTONES.md](../FUTURE_MILESTONES.md).
Modelled on Unreal 5's materials, Material Instances and Material Editor, with our own
panel names, layout and look (rule 15), and the PS2 look built in (rule 6).

Today a material is a set of settings on each object (Properties > Material: colour,
see-through, texture, tiling, glow, moving textures; [Objects](OBJECTS.md) 3), and a
screen effect's shader is a WGSL file written in a text editor ([Widgets](UI.md) 5).

## Parts (each its own review; split further where one is too big)
- [x] **1. Materials as files.** *(Done: `material.rs`, slots by Blender material name, Properties > Materials, Make a Material from This for shapes and each slot of a model, `rendering.set_material` in Rust and C++, Check Level; Later lines in EDITOR.md.)* A material is an asset (`<name>.material.ron`) made
      in the Content Browser (right click > New Material) and used by many objects. A
      model has one material slot for each of its parts, filled from Blender's
      materials as it is imported and changed per object in Properties (Unreal:
      material slots, Override Materials). An object's own settings stay working: older
      levels load unchanged, and "Make a material from this" turns them into a file.
      Rename, move and delete keep their users (the Content Browser's "used by" checks).
- [x] **2. The Material tab.** *(Done: `material_tab.rs`, preview through `ModelLook`, live into the level, its own undo.)* A double click or Open on a material opens its own tab,
      like the Model, Texture and Sound tabs: a live preview (sphere, cube, plane or the
      model it's on, turned with the mouse, in either lighting method), every setting
      in groups (colour and texture, tiling and movement, glow, see-through and cut-out,
      blocky or smooth filtering, the PS2 options), changes seen at once in the level,
      undo, what uses it, its texture memory.
- [x] **3. Material instances.** *(Done: a file with a parent and its values, parameters named by the parent, the Material tab's tick boxes, New Instance, Check Level's parents; `rendering.set_material_number` / `_colour` / `_texture` and getters (C API 80); the kitchen tube's GlowSwitch.)* A material based on a parent that changes only some of
      its values, each with a tick box (unticked shows the parent's, greyed). The parent
      names the values that can change (Unreal: parameters). From game code while
      playing, in Rust and C++: set a number, a colour or a texture on one object's
      material without touching the others (Unreal: `UMaterialInstanceDynamic`,
      `SetScalarParameterValue`, `SetVectorParameterValue`, `SetTextureParameterValue`;
      the `set_material_value` line in [Objects](OBJECTS.md) 3). Put back at Stop. The
      Apartment's kitchen tube turns its glow off this way instead of swapping to a dark
      copy (the stopgap from item 37).
- [x] **4. Materials from connected blocks.** *(Done: `material/graph.rs` turned into the shader's `NOS_GRAPH` function, values given as it's drawn, mistakes by block, Check Level; `material_blocks.rs` in the tab with Use Blocks; the Apartment's Neon Buzz; Later lines in EDITOR.md.)* In the Material tab, a material can be
      built from blocks joined by lines: textures, UVs and moving UVs, time, vertex
      colour, the camera's distance and angle, numbers and colours, add / multiply / mix,
      noise, and outputs for colour, glow, see-through and cut-out. It's turned into a
      shader for both lighting methods, with mistakes shown on the block. Values marked as
      parameters feed part 3's instances. Our own look for the graph, not Unreal's.
- [x] **5. Shared blocks and other kinds.** *(Done: block groups (`.blocks.ron`, Group / Group Input / Group Output), a material's Kind (Surface, Screen Effect, Widget), the Code block checked with naga; the Apartment's Flicker group in Neon Buzz and Storage Vignette; Later lines in EDITOR.md.)* Groups of blocks saved and reused in many
      materials (Unreal: Material Functions). The same tab makes screen-effect materials
      (today's WGSL files, [Widgets](UI.md) 5) and widget materials. A block for your own
      WGSL code.
- [x] **6. Extras, each when a game needs it.** *(Done: the Frames, Reflection UV and By Quality blocks, `settings.set_material_quality` and Project Settings' Material Quality (C API 81), the tab's Cost, materials' pictures in Assets, Use Blocks' glow and cut-out cases; shaders already reloaded while open (UI part 4, parts 1 to 5's files followed); decals' materials wait for decals, below; the Apartment's TV Static, Steel Shine and MATERIALS option.)* Animated textures (frames) and the PS2's
      fake reflections (an environment picture), decals' materials, thumbnails in the
      Content Browser, a material's cost (texture samples, blocks), quality switches per
      material for players' settings, and shaders reloaded while the editor is open.

## Then the Apartment
Its materials as files shared by its objects, the kitchen tube's glow turned off from
code, and at least one material made from blocks (for example the TV's flicker or the
neon's buzz in light). Pictures in both lighting methods; tests for each part.

Later (Apartment touch-ups): the Window Sill moved out 1 mm from the wall below it, whose
faces it shares (z-fighting: a line under the window whose winner flips with draw order).

Done (item 47 part 1): game code giving a static (baked) object its own material values and taking
them back no longer bakes the level's light again (in a game each was a wait for the bake), as
Unreal's dynamic instances never change what was baked; another file in the slot still does.

Later (part 5, engine): a widget material's parameters set from game code on one Image
widget (Unreal's UImage::GetDynamicMaterial and a dynamic instance's Set Scalar / Vector
Parameter Value), an Image's fade (`play_blink`) reaching one showing a widget material, and
textures read by a screen effect material (the picture's depth, as Unreal's Scene Depth, and a
texture block's own texture).

Later (decals, part 6): decals' materials (Unreal: a material of the Deferred Decal domain
on a Decal Actor) wait for decals themselves, which the engine doesn't have yet ([World
building](WORLD.md) 1, "Decals: blood, dirt, posters on any surface"; [Rendering](RENDERING.md)):
a Decal kind of material, drawn where a decal object's box meets the level, comes with them.

Later (part 6): a material's Cost per Material Quality (what a By Quality block leaves out at
Low counted apart); the Assets picture of a material changed on disk while it isn't open in
the Material tab taken again (as Unreal's thumbnails, it stays until it's opened or the
editor starts again); By Quality in screen effect and widget materials (their shaders get no
quality switch yet: Surface and groups only); the engine's own shaders reloaded while the
editor is open (Bevy's `embedded_watcher`, for engine work, not games).
