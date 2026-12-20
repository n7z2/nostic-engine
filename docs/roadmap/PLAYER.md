# Player and interaction

Goal: walking around, using and carrying things feels as good as in the games in
[FEATURE_COMPLETE.md](../FEATURE_COMPLETE.md).

Rule 13: every mechanic here (using, picking up, inventory, keys, stamina, hiding)
is game code, written in the Apartment's C++ as an example. The engine only gets the
general functions under **Engine**, each in Rust and C++ and usable for many other
things. **Game** lists what the Apartment builds from them.

## 1. Seeing what you can use
- [x] "E: open" prompt with a text per class (`Actor::prompt`), crosshair. *Built into
      the engine before rule 13; moved to game code in ROADMAP item 8*
- [x] Engine: `look_ray` (now `physics.cast_ray` from `camera.view_point()`), tags, screen widgets with `set_text` (see
      [GAME_CODE.md](GAME_CODE.md) 1 and 3, [UI.md](UI.md))
- [x] Game: the Apartment's E, prompt and crosshair (`Hands`), chosen by the tag of
      what the player looks at: `Door`, `Usable`, and `Pickup` carried in front of
      the view and put down again where there's room (engine: `view`, `attach`,
      `bounds_of`, `overlap_box`, `set_solid`)
- [ ] Engine: an outline or glint on any object, `set_outline(e, colour)`. Game:
      shown on what can be used
## 2. Picking up
- [x] Engine: `attach(child, parent, offset)` and `view()` for objects held in front
      of the view, `set_solid`, `bounds_of`, `overlap_box`
- [x] Engine: `set_visible`, physics on and off from code, forces (item 35 part 1)
- [x] Engine: data files a game defines for itself (an item's name, picture and
      model), read from code; a 3D object shown inside a widget (item 35 parts 2 and 3)
- [x] Game: pick up, turn around and look at, put back (`Pickup`, `Inventory`)
- [ ] Game: carry and throw physics props
- [x] Game: inventory, keys for locked doors (`Inventory`, `Door`'s `key`)
- [ ] Game: batteries for the flashlight
- [ ] Game: what's carried kept over a level change and in a save
- [ ] Game: notes and diary, from widgets
## 3. Body
- [x] Engine: walk, run, jump, steps, slopes, first and third person (since item 18
      part 2 general functions: `motion.add_input`, `control_rotation`,
      `movement.jump`, `set_max_walk_speed`, `set_orient_to_movement`,
      `camera.set_arm_length`; the keys are the Apartment's `PlayerCharacter`)
- [ ] Engine: change a character's height from code (crouch), move the view from
      code (lean, head bob, landing dip), movement modes (climbing for ladders,
      hanging from a ledge)
- [ ] Game: crouch and lean, head bob (adjustable, can be turned off), stamina,
      hiding places (under the bed, in the wardrobe), ladders, ledge grab
## 4. Other devices
- [ ] Engine: controller and key bindings, as input actions ([GAME_CODE.md](GAME_CODE.md) 4)
