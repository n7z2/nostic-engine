# Blender guide

Settings for making models in Blender that look and work right in this engine.
Kept up to date with the engine (rule 10 in [RULES.md](RULES.md)): when the engine
changes how it loads, lights, collides or animates models, this guide changes in the
same commit.

Lines marked **(engine)** are how the engine works now; the rest are recommendations
for the PS2 look.

## Scene setup
- **Units:** Metric, Unit Scale 1.0. 1 Blender unit = 1 metre in the engine.
  A door is about 2.0 m tall, a ceiling 2.4 to 2.7 m.
- **Up axis:** leave Blender's Z-up; the glTF exporter turns it into the engine's
  Y-up (+Y Up, on by default).
- **Apply transforms** before export (Ctrl+A → All Transforms), so scale is 1 and
  rotation is 0 in the engine.
- **Origin:** at the bottom centre for things that stand on the floor (furniture,
  props), so they sit on the floor when placed; at the hinge for doors.

## Export
- **Format:** glTF Binary (`.glb`) **(engine)**. It holds the textures inside. A
  `.gltf` also works, but its texture files must stay in the same folder.
- **Where:** anywhere, then **Import** in the editor's Assets (or drop the file onto
  its window), which copies it into the folder that's open there **(engine)**; or
  straight into the game's `assets/` folder, e.g. `test_level/assets/Meshes/Kitchen/`.
  A `.blend` or `.fbx` can't be imported: export a `.glb`.
- **Changed it?** Export over the same file. If that's the one in `assets/`, the
  editor sees it within a second and every object with it has the new one, its own
  settings kept; while playing, a model in the level changes after Stop **(engine)**.
  If it was imported from elsewhere: right-click it in Assets → **Reimport**. An export
  that went wrong changes nothing in the level, and the editor says why it can't be read.
- **Keep the names** of parts and clips: objects remember what's attached to which
  point, and which clip they play, by name **(engine)**. Keep the number and order of
  parts too where one can.
- **Include:** Selected objects or the whole scene; Mesh → UVs, Normals, Vertex
  Colors on; Apply Modifiers on.
- **One object or one room per file** is easiest to place and reuse.

## Import settings (engine)
Right-click a model, texture or sound in Assets → **Import Settings**. They're kept in
a file beside it (`sofa.glb.import.ron`), only where they differ from the usual; they
count for everything that uses the file, at once. Best not needed: a model made as this
guide says is right without them.

| Setting | For |
|---|---|
| Scale | a model made in other units: 0.01 for centimetres. Better: apply the scale in Blender |
| Up Axis | a model that lies on its back: it was exported with +Y Up off |
| Solid As | what it's solid as while playing: what's drawn, a hull, a box or nothing |
| Textures Inside, or a texture's own: Up Close | Blocky or Smooth, for this one only |
| Mipmaps | off for a text or sign only seen from near |
| Largest Side | a texture that's too big or too sharp for the look: 256 halves a 1024 one twice |
| Holds (a texture's own) | Data for a normal map or heights in a file of their own (Blender: Non-Color) |
| Unpacked (a sound's) | While It Plays for music and long ambience: much less memory. An .mp3 that doesn't say how long it is is unpacked as it loads: .ogg always works |

An object's own setting counts before the file's: Solid off in its Physics, and its
Scale is times the file's. A file's counts before Project Settings > Rendering.

Double-click a model in Assets to see it on its own (the **Model** tab): its size in
metres, what's solid, triangles, materials, bones, and the same settings beside it.

### Points to attach things to (engine)
Something held, worn or hung (a torch, a hat, a lamp) is attached to a point of a model
by its name. These are points:
- **Every bone**, with its Blender name (`Hand.R`). It moves with the clip.
- **Every empty** and every object in the file. An empty (Shift+A → Empty → Arrows) is
  best: put it where the thing goes, parent it to the bone or object it moves with
  (Ctrl+P → Bone for a bone), and name it for what goes there (`Torch`, `Hat`). Export it
  with the rest.
- **Points added in the engine**, in the Model tab → Points → Add Point: for a model you
  can't or don't want to change. They're kept beside the file, so exporting it again keeps
  them. Each is on a bone or object by name: rename that in Blender and the point stays,
  shown as missing, until it's put on another.

A point's arrows are how the thing is turned: in the engine Y is up and minus Z is ahead,
so in Blender Z is up and plus Y is ahead. Where the file and the engine have a point of one name, the
engine's counts.

## Shape and detail (PS2 look)
| What | Triangles |
|---|---|
| Small prop (cup, phone, book) | 50 to 500 |
| Furniture (chair, bed, fridge) | 300 to 2,000 |
| Character | 2,000 to 6,000 |
| Room shell (walls, floor, ceiling) | as low as possible, plus the cuts below |

- **Vertex lighting needs vertices (engine).** Placed lights are baked into the
  corners of the triangles, not into pixels. A wall that is one big quad gets
  one flat shade. Cut floors, walls and ceilings into roughly 0.5 m squares
  (Subdivide, or a loop cut every half metre) where you want light pools and
  soft shadows.
- **Shade Flat or Smooth** as wanted; Auto Smooth / sharp edges are exported as
  normals.
- **Close holes and avoid zero-thickness walls** the player can see from behind.

## Materials
The engine turns Blender's Principled BSDF into its PS2 material **(engine)**. It
keeps only:

| Blender | Engine |
|---|---|
| Base Color texture (Image Texture into Base Color) | the texture |
| Base Color colour (no texture) | the colour |
| Emission colour, not black | glows: drawn at that colour, not lit (neon, screens, lamp shades) |
| Alpha: Blend Mode / Alpha Clip | see-through or cut-out (leaves, fences, glass) |

- **Ignored for now:** normal maps, roughness, metallic, specular. They are thrown
  away, so don't spend time on them for the PS2 look. (Planned as an option, see
  [roadmap/RENDERING.md](roadmap/RENDERING.md).)
- **One material per surface type** (wood, wallpaper, tiles). Fewer is faster.
- **Tiling:** UVs can go past 0–1 to repeat a texture. The engine can also tile a
  texture per object in Details.

## Textures
- **Size:** 128 to 256 px for most things, 512 for close-up hero items (a note, a
  photo), 64 to 128 for background clutter. About 128 px per metre on walls.
- **Square, power of two** (64, 128, 256, 512): needed for mipmaps to look right.
- **PNG or JPG.** (TGA, BMP and KTX2 files can be read too.)
- **Blocky up close (engine):** textures are shown with nearest filtering, so
  pixels show as squares. Paint with that in mind. Smooth for all in Project Settings >
  Rendering, or for one file in its import settings.
- **Paint big, export small:** painting or baking at high resolution and scaling
  the result down usually looks better than painting small.
- **Bake detail into the colour texture:** dirt, edge wear and ambient occlusion
  belong in the Base Color, since the engine has no normal maps.

## Lighting
- **Don't export Blender lights or cameras.** Lights are placed in the editor and
  baked by the engine (rule 1).
- **Vertex colours** on static level meshes are overwritten by the baker **(engine)**.
  Don't rely on painted vertex colours there.

## Collision
- **Level meshes (engine):** collide using their own triangles. Keep hidden
  detail (cables, tiny knobs) in a separate object if it shouldn't trip the player.
- **Physics props (engine):** collide as a convex hull of each mesh part. A
  hollow thing (a box, a bin) needs several parts if things should fall inside it.
- **Solid As (engine)**, in a model's import settings, makes each part a hull, a box, a
  sphere or a capsule instead, or the model not solid at all: for things with many
  triangles that nobody looks into (a hedge, a pile of books, a fridge). A sphere is
  round each part's box from its middle; a capsule lies along the box's longest side.
  These fill dents and doorways, so not for a room.
- **Collision made in Blender (engine), as for Unreal:** model the shapes the thing should
  be solid as as objects of their own in the same file, named with Unreal's prefixes
  and the mesh's name: `UCX_Chair` (or `UCX_Chair_01`, `_02`...) is solid as its convex
  hull, `UBX_` as its box, `USP_` as the sphere round it, `UCP_` as the capsule round it.
  - Keep each one convex (no dents): a stool is one `UCX_` round its seat and legs, an
    armchair a `UBX_` for its seat and one for each arm.
  - Leave their modifiers applied and their scale as the rest of the model's; any
    material does, as they're never drawn or baked.
  - The engine finds them by name as the model is placed, upper or lower case. Then the
    model is solid as those parts only, whatever Solid As says (but for Not solid), and
    its drawn parts aren't solid. Unlike Unreal, they don't have to be named after one
    mesh: every one counts for the whole model.
  - A physics prop is moved by them too.
- **The Collision view mode** (the viewport's View Mode dropdown) shows each model as
  it's solid: its simple shapes, or its triangles.
- Whether one object is solid, and its physics, are set in the editor's Properties.

## Characters and animation
- **Rig:** an Armature. Mixamo models work **(engine)**: the script
  `tools/blender/mixamo_to_glb.py` merges a character FBX and any number of
  animation FBXs into one `.glb` with named clips (command in the README,
  "Mixamo").
- **In the editor:** right-click the `.glb` → **Place animated**. Its clips show
  in Details with **Play** and **Bake → Sequencer**.
- **Every animation (Action) in the file becomes a named clip** in the engine
  **(engine)**. Push each Action to an NLA track or use the exporter's
  "Animation → Actions" mode so all of them are exported. Name them plainly:
  `Idle`, `Walk`, `Run`.
- **Frame rate:** 30 fps is enough. The file keeps seconds, not frames: the editor works
  out the frames from how close the keys are **(engine)**, so leave the exporter's
  "Sampling Animations" on, which writes a key for each. With it off, or with only a few
  keys, the Model tab counts 30 frames a second. Frames there start at 0, whatever
  frame the Action starts at in Blender.
- **Loops:** the last frame the same as the first, or it jumps as it starts again.
- **Seeing clips:** double-click the model in Assets and choose one under **Clips**: play
  it, also backwards, step a frame, drag the marker along the timeline **(engine)**.
- **Events on frames:** a foot put down, a hand that grabs, a bell that's struck: put one on
  the clip there (**Add Event**, named, dragged to its frame) and the object's class is
  told as the clip plays past it **(engine)**. Better than waiting a number of seconds in
  code: after a change in Blender it's still on the clip.
- **A clip renamed or exported again:** events are kept beside the model by the clip's
  *name* and their *seconds*, not in the `.glb` **(engine)**.
  - Renamed or left out in Blender: its events are kept and shown as missing, and tell
    nothing. Choose the missing clip and **Move Its Events To** the new name.
  - Made shorter: those past its end are kept and shown after it, and tell nothing. Drag
    them back in.
  - Made faster or slower in Blender: they stay at their seconds, so look at them again.
  - Blender adds `.001` to an Action whose name is taken: look at the names before exporting.
- **Face animation and lip sync:** make them as shape keys in Blender. Playing
  them is planned ([roadmap/ENEMIES.md](roadmap/ENEMIES.md) step 1).

## Checklist before export
1. Scale applied, origin in the right place, 1 unit = 1 m.
2. Walls and floors cut into about 0.5 m squares.
3. Textures 256 px or less (512 for hero items), power of two.
4. Only Base Color, Emission and Alpha used in materials.
5. No lights or cameras exported.
6. Saved as `.glb` and imported in Assets, or in the game's `assets/` folder; credited in its `CREDITS.md`
   if not made by you (rule 7).
