# Object settings (Details)

Goal: click anything in the level and change everything about it without code, as in
Unreal's Details (rule 15). Each setting also works on several objects at once, can
be undone and is saved with the level. How the panel itself works is in
[EDITOR.md](EDITOR.md) 4.

How it's built: `crates/editor/src/details.rs` edits a copy of the object's
`LevelObjectData`. A new setting is a field there, a widget in Details and a name in
`copy_changes_to`.

What there is: every object has one kind (a shape, a model, a light, a sound, a
camera…), a transform, physics, material, rendering switches, footsteps, tags and
one class from game code.

## 1. Physics
- [x] Simulate physics: falls and can be pushed while playing
- [x] Mass, gravity, friction, bounciness, drag; ready-made: wood, metal, rubber, ice…
- [x] Can't move or turn along chosen directions
- [x] A push at the start; hang still until touched
- [x] Sound when it hits something
- [ ] Physical materials as files (friction, bounciness, footsteps, hit sounds),
      chosen per object or per part, as Unreal's Physical Materials
- [ ] Choose where its centre of mass is
- [ ] Constraints: hinges, ropes, springs, sliders, joined between two objects or an
      object and the world (Unreal's Physics Constraint): swinging lamps, chains, doors
      that swing when pushed
- [ ] Breaks into pieces made in Blender when hit hard enough
- [ ] Wind and push zones; water things float in
- [ ] Sleep and wake settings; continuous collision for fast things

## 2. Collision
- [x] Solid or not
- [x] Invisible walls (Hidden in game)
- [x] Simple shapes instead of the exact mesh: box, ball, capsule, convex hulls
      (made on import, or from Blender's `UCX_` parts as in Unreal) (item 40 part 2:
      Solid As Sphere and Capsule beside Hull and Box; `UCX_`, `UBX_`, `USP_`, `UCP_`
      parts, never drawn)
- [x] Collision presets as Unreal's: BlockAll, OverlapAll, NoCollision, Pawn,
      PhysicsActor, Trigger, Custom; channels (player, enemies, things, sight,
      camera) each Block, Overlap or Ignore; channels and presets named in Project
      Settings (begun for volumes: Project Settings > Collision's trigger
      filters, Overlap or Ignore per characters, physics objects, movable
      objects, chosen in Triggered By; roadmap item 22 part 3b: grow
      `TriggerFilter` into the full preset with Block, not a second system beside
      it, so `triggered_by` and the C API change only once) (item 40 part 1:
      collision filters with object and ray kinds)
- [x] Generate overlap events on and off ([Game code](GAME_CODE.md) 3, collision volumes);
      until then Static objects never generate them and everything else does
- [x] Generate hit events on and off (Unreal's Simulation Generates Hit Events;
      [Game code](GAME_CODE.md) 3, hit callbacks). Unreal's is off by default;
      ours is on for everything until the switch exists: every object with a
      class hears its `on_hit` (item 40 part 1: Hit Events, on by default)
- [x] Hits, finer (found in item 26 part 4's review): a ball landing in a
      floor / wall corner of one model is told only the floor (a pair told in the
      last 3 physics steps is skipped; keep the hardest in that window instead);
      `impulse` comes from the speed when the contact started, so a part met many
      steps later (a tilted box settling) is told a little too hard (item 40 part 2:
      a harder one in the window told too, `impulse` from the speeds the step before they meet)
- [x] Show collision in the viewport (Collision view mode, [EDITOR.md](EDITOR.md) 2)
      (item 40 part 2: simple shapes drawn as they are, the rest as its triangles)
- [x] Camera collision: what the third-person camera doesn't go through (item 40
      part 1: what Blocks the Camera ray kind)
- [ ] Later (left out of item 40 part 2): rays against the exact triangles of what's
      solid as a simple shape (Unreal's Trace Complex, `bTraceComplex`, and Collision
      Complexity per mesh); for now rays and characters both meet the simple shapes
- [ ] Later (left out of item 40 part 1): overlap events between any two things,
      as Unreal's Generate Overlap Events on every primitive; for now only volumes
      tell what overlaps them, and two plain meshes whose filters Overlap each other
      raise no event. Item 40 part 3a gives an object overlap events of its own through a
      component's collision volume with its own filter (its class hears them); part 3b
      says which component (`on_component_overlap_begin`)

## 3. Material
The open lines below are planned in [Materials](MATERIALS.md) (roadmap item 46).
- [x] Colour, see-through, texture, tiling, glow, moving textures
- [x] Drag a texture from the Content Browser onto an object
- [x] One material for each part of a model (Unreal's material slots)
- [x] Materials saved as files, used by many objects, with instances that change a
      few values (Unreal's Material Instances)
- [ ] Animated textures (frames), reflections the PS2 way
- [ ] Cut-out edges for leaves and fences
- [x] Changed from code while playing: a value or a texture (`rendering.set_material_number`, `_colour`, `_texture`; roadmap item 46 part 3)

## 4. Rendering
- [x] Static, blob shadow, hidden in game
- [ ] Visible on and off; hidden in the game, shown in the editor (exists), only
      in reflections
- [ ] Only show within a distance; simpler models far away (levels of detail made in
      Blender, switched by distance)
- [ ] Two-sided
- [ ] Draw outlines or highlight when looked at (custom depth, the PS2 way)
- [ ] Casts a shadow or not, receives the bake or not, its own bake quality

## 5. Shape
- [x] Change size, kind and steps of a shape after placing it
- [ ] Round edges, more or fewer sides
- [ ] Join and cut shapes (blocking out only; finished models come from Blender)

## 6. Components and behaviour
Unreal builds an actor from components (a mesh, a light, a sound, a collision box)
and runs its logic in the actor's class. Here an object has one kind and one class;
this step brings components.
- [x] Actor class and its settings
- [x] Tags, to find objects by and to choose what E does (the Details side of
      [GAME_CODE.md](GAME_CODE.md) 1)
- [x] Components: one object holds several things (a model, a light, a sound,
      collision volumes, particles), each with its own place relative to the object,
      added with **+ Add** at the top of Details, as in Unreal (item 40 part 3a)
- [x] Components made by game code from C++, shown in Details (item 40 part 3b:
      component classes with their settings, added and removed from code)
- [x] Several classes on one object (Unreal's Actor Components with logic) (item 40
      part 3b: a class on each component)
- [x] Ready-made classes in the game's Custom Scripts: spin, float up and down,
      move between points, open and close (game code, rule 13, offered as examples)
      (item 40 part 4: the Apartment's `Spin`, `FloatUpDown`, `MoveBetweenPoints`,
      `OpenClose`, component classes in its C++)
- [x] Attach to another object, or to a bone or socket, in Details and by dragging in
      the Outliner (item 40 part 3c: Properties > Attach, dragging in Scene; part 3d: a
      component on a component, dragged in Properties' Components list)
- [x] Mobility: Static (baked, can't move), Movable, in Details > Transform as Unreal's
      (roadmap item 19 part 1; was a Static check box under Rendering). Lights keep
      their own Baked / Dynamic / Both in the Light section for now ([Editor](EDITOR.md) 4)

## Roadmap item 40 in parts (planned 2026-12-22)
Sections 2 and 6 above, core first (rule 15), four parts, each built, tested, in the
Apartment and checked by eye. Left to other items: physical materials, constraints and
the rest of section 1 (not item 40's); Outliner columns stay with "after that" in the
roadmap (EDITOR.md 3). "Several classes on one object" isn't on any other item, so it
comes with part 3's components made by C++.
- [x] **Part 1: collision filters, object kinds and ray kinds** (Unreal: collision
      presets, object and trace channels, Block / Overlap / Ignore). The trigger filters
      grown into **collision filters**, not a second system: each gives what uses it an
      **object kind** (Static, Movable, Character, Physics Object and a game's own;
      Unreal's object channels) and a Block, Overlap or Ignore for every object kind and
      **ray kind** (Sight, Camera and a game's own; Unreal's trace channels). Two things
      block each other only if both Block the other's kind, overlap unless one Ignores
      (Unreal's rule). Built in: No Collision, Solid, Solid Movable, Character, Physics
      Object, Overlap All, Overlap All Movable and Overlap Characters (the old Anything and
      Only Characters); a game's own in Project Settings > Collision with its own kinds.
      Properties > Collision on every solid object: Collision Filter (Default by its
      Mobility and physics, a filter, or Custom with its own kind and responses), Overlap
      Events (off for Static, as now) and Hit Events (on, as now). Followed by physics
      (props), characters' movement, rays (`physics.cast_ray` as Sight, a ray of another
      kind from code; the third-person view's arm as Camera: camera collision), volumes
      (their Triggered By becomes their Collision Filter), sound through walls (Sight).
      Game code: the filter, a response, overlap and hit events, rays of a kind, in Rust
      and C++ (C API 63). Older levels and projects read as they were (Solid off is No
      Collision, the trigger filters filters). The Apartment: its zones, woods and window
      bars (done 2026-12-22, Session 169; the Apartment's `project.ron` keeps its older
      `trigger_filters` until it's saved again)
- [x] **Part 2: simple collision shapes.** Box, sphere, capsule and convex hulls instead
      of the exact mesh, chosen per model on import (beside its Box / Hull today) and from
      Blender's `UCX_` (and box, sphere, capsule) parts as Unreal's; shown in the Collision
      view mode as the shapes; hits, finer (section 2) (done 2026-12-23, Session 170: Solid
      As Sphere and Capsule; `UCX_` / `UBX_` / `USP_` / `UCP_` parts taken out of what's
      drawn, the model solid as them only; the Collision view mode drawing simple shapes;
      hits as hard as they meet, the harder of two close together told; the Apartment's
      fridge a box and stools hulls; nothing new for game code, C API stays 63)
- Part 3: components, in four, then five (planned 2026-12-23, Sessions 171 to 174: too big for one session)
  - [x] **Part 3a: components on an object.** An object holds several (a model, a light, a
        sound, a collision volume with its own filter, particles), each with its own place,
        listed at the top of Properties with **+ Add** as Unreal's, saved in the level and
        prefabs, undone (done 2026-12-23, Session 171: `LevelObjectData::components`, the
        object's own kind its root; built as its children; a component's volume tells its
        object's class with its own filter; `components.find` / `list` / `owner_of` /
        `name_of` in Rust and C++, C API 64; Properties > Components with + Add; the
        Apartment's fridge hum a component of the fridge)
  - [x] **Part 3b: components made by C++, added from code, moved with the gizmo.**
        Component classes (C++ `nos::Component`, Rust `Actor::COMPONENT`) with their own
        events and settings in Properties (several classes on one object); which volume
        something came into (`on_component_overlap_begin` / `_end`); components added and
        removed from code (`AddComponentByClass`, `DestroyComponent`), one removed while
        playing telling what was inside it and in none of the object's other volumes; a
        component moved with the viewport's gizmo (done 2026-12-23, Session 172: C API 65;
        + Add's Game Classes and a component's Game Class section; `components.add` /
        `remove`; the gizmo on the component chosen in Properties; the Apartment's `Spin`
        component class, placed in part 4)
  - [x] **Part 3c: attaching objects.** Attach to another object, a bone or a socket in
        Properties and by dragging in Scene (Unreal: attaching in the Outliner,
        `KeepWorldTransform`, Parent Socket); from 3b's review: an object's components
        begin before its own class, as Unreal's, and a component whose class failed to load
        still tells its object's `on_component_overlap_*` (done 2026-12-23, Session 173:
        `LevelObjectData::attach`, its transform from what it's on; Properties > Attach
        with Attached To and Attach Point; Scene lists it under what it's on, a row dropped
        on another attached, on a folder let go of; loops refused; physics let go of as play
        starts; game code's `attach_parent` / `detach` see it, Stop attaches it again;
        nothing new in the C API, 65; the Apartment's neon sign lights on the sign, undone in
        3d)
  - [x] **Part 3d: a component on a component.** A component attached to another
        component (its own parent in the list, dragged onto another there, as Unreal's
        scene component tree), and to a point of a model component; game code attaching
        a component (Unreal `AttachToComponent` / `DetachFromComponent` /
        `GetAttachParent`, a C API raise); a physics object's model components with their
        own Solid As in its body (now its object's Solid As counts for them); from 3c's
        review: attaching a Baked light or a Static object to something not Static warns
        in the log and under Properties > Attach, as Unreal refuses it (now its baked
        light goes stale silently if game code moves the parent; the Apartment's Neon
        Sign is Movable with Baked lights, so make the sign Static or its lights Dynamic),
        and an attachment to a point saved by its own offset, exact over any number of
        saves (now it goes through the point's pose each time) (done 2026-12-23, Session
        174: `ObjectComponentData::attach`, Properties' Components list a tree with rows
        dragged onto others and a component's Attach Point; `components.attach_to` /
        `detach` / `attach_parent`, C API 66; physics bodies from each model component's
        own Solid As; the Static / Baked on Movable warning in the log and Properties;
        exact saves at a point; `components.remove` putting what's on the removed one on
        what it was on, as the editor does; the Apartment's neon sign and its lights as before
        3c, unattached, as how they're lit is a question parked for the user)
- [x] **Part 4: the Apartment built with them,** and ready-made example classes in its
      C++ (spin, float up and down, move between points, open and close; rule 13; `Spin`,
      a component's class, came with part 3b, not yet placed; put it on Movable objects)
      (done 2026-12-23, Session 175: `FloatUpDown`, `MoveBetweenPoints` and `OpenClose`
      beside `Spin`, each with Moves Object (Unreal's movement components move the root);
      the TV's static a component of the TV Stand, and of the Haunted TV prefab's TV; the
      sofa solid as four `UCX_` boxes made in `make_furniture.py`; the moving examples not
      placed, as nothing in the Apartment moves that way and placing one would change how
      it plays; nothing new in the engine, C API stays 66)
- [ ] Later (from item 40 part 4): an Event Call in Properties naming a component of an
      object, so a zone or keypad tells a component's class (an `OpenClose`) without code
      (Unreal: a Level Blueprint calling a component's function); now only code can, with
      `events.send` to the component
- [ ] Later (from item 40 part 4): class fields of a vector (Unreal's `FVector`
      UPROPERTY, with its X / Y / Z boxes), so `OpenClose`'s slide is one setting, not
      three
- [ ] Later (from item 40 part 3b's review): game code moving an object or a component
      on a Static object warns, as Unreal's "Mobility of X is Static" (now nothing stops
      it, and its baked light stays where it was baked)

## Roadmap item 52 in parts (planned 2027-01-01)
Section 1's "Physical materials as files", as Unreal's Physical Materials (`UPhysicalMaterial`:
Friction, Restitution and their combine modes, Surface Type from Project Settings' `EPhysicalSurface`
list; `FHitResult::PhysMaterial`, `UGameplayStatics::GetSurfaceType`), Unity's and Godot's
`PhysicsMaterial`. Named **physics materials** here (Unity's and Godot's word), files
`Name.physmat.ron`. The engine gives what a surface is and reports it; what sounds or effects
follow a surface is game code (rule 13), so a physics material has no sounds of its own (as in
Unreal). Five parts, each built, tested and checked:
- [x] **Part 1a: physics materials in the engine, reported by rays.** A file's Friction and
      Bounciness, each with its combine mode (Average, Min, Multiply, Max: which of two touching
      things' wins as Unreal's and Unity's), and its Surface Type, a name ("Default" for none).
      Chosen on a material file (`physics_material`: every part showing it; an instance has its
      parent's, as Unreal's Phys Material on a material) and per object in its collision settings
      (`collision.physics_material`, over its parts', as Unreal's Phys Material Override). Level
      meshes and physics objects' bodies collide with its friction and bounciness (a physics
      object's own Friction and Bounciness where it has none, as now). Read as play starts, as
      curves are. Rays report it: `Hit::physics_material` and `Hit::surface` in Rust and C++
      (C API 91: `NosHit::physics_material`, `physics_material_path`, `physics_material_surface`).
      The Apartment: planned for part 3 (nothing of it is a ray on a floor yet) (done
      2027-01-01, Session 243: `physics/material.rs`; a model's `UCX_` parts go by their own
      Blender material's slot, as drawn parts).
- [x] **Part 1b: hits and floors report it.** `on_hit` given the other's physics material and
      surface (Unreal's `NotifyHit` gets an `FHitResult`), and a character's floor with its hit
      (`movement.floor_of`, Unreal's `UCharacterMovementComponent::CurrentFloor`), Rust and C++
      (C API 92) (done 2027-01-02, Session 244: `on_hit(other, hit, impulse)` with a `Hit` on the
      other; `movement.floor()` / `floor_of`; a level opened while playing has its colliders made
      of their physics materials before its classes begin).
- [x] **Part 2a: Surface Types and the physics material's tab.** Surface Types, the project's
      list of names, in Project Settings > Physics (Unreal's Physical Surface list), kept in a
      file of its own beside `project.ron` (`surface_types.ron` at the project's root, read with
      the project and exported with it; decided 2027-01-02), not inside `project.ron`; a surface
      type not in the list reported as written, with a warning as play reads it; a physics
      material's own tab opened from Assets (New > Physics Material, its kind and icon there),
      with a Surface Type dropdown of the list; a file changed while playing read again, its
      colliders given the new friction and bounciness. The Apartment: its `surface_types.ron`
      (Wood, Tile, Carpet, Concrete) and a physics material of each in `assets/Physics/`
      (done 2027-01-02, Session 245: `SurfaceTypes`, `read_physics_material_again`; Project
      Settings > Physics; the Physics Material tab on `Document<T>`).
- [x] **Part 2b: the pickers.** Pickers in Properties > Collision (Physics Material) and the
      material tab; Made Of in Properties > Physics offering the project's physics materials
      beside its ready-made ones; the Apartment's floors set to its physics materials (part
      2a's files), navigation rebuilt if its level changes. Decided for it (2027-01-02, Unreal's
      way): an instance's own `physics_material` counts over its parent's (Unreal's Material
      Instance can override the Phys Material), where now it's left out on reading; and a
      `UCX_` part whose slot has no material file falls back to the model's first material's,
      as Unreal's simple collision uses the mesh's first material's physical material (done
      2027-01-02, Session 246: the floors are plain shapes, so their own Collision > Physics
      Material; also from 2a's review, a renamed surface type followed into its physics
      materials (`rename_surface_in_files`), names told apart without capitals, tabs with no
      room shown by their icon).
- [ ] **Part 3: the Apartment's footsteps by surface.** Its floors made of their physics
      materials (set in part 2b); its footsteps in C++ (a component class on the player
      and the Stalker: a step every so many metres walked, the floor's surface from
      `movement.floor_of`, a sound folder for each surface from a data table), in place of the
      floors' `footsteps` sound the engine plays by itself today, which goes on the roadmap's
      "Mechanics out of the engine" list and is taken out of the engine in this part once the
      Apartment's C++ footsteps replace it (rule 13; decided 2027-01-02); new sounds credited;
      navigation rebuilt.
- [ ] Later (from item 52 part 1a): a physics material's values read by game code (Unreal
      `UPhysicalMaterial::Friction` read from a hit's), Density filling in Mass (Unreal's
      `UPhysicalMaterial::Density`), a physics object's own Friction and Bounciness as a physics
      material (Unreal: every body has one, the project's default where none is chosen; now one
      with none combines by geometric mean and the larger, as before physics materials), and a
      material set by game code while playing (`rendering.set_material`) changing its parts'
      physics material (now they keep the one play started with)

## 7. The panel
The panel's own features (copy and paste, favourites, pickers) are in
[EDITOR.md](EDITOR.md) 4.
- [x] Search, back to the default per setting
- [x] Several objects at once
