# Events and story

Goal: build a scare or a puzzle in the editor without code.

## 1. More events
- [x] Classes with events, `EventZone`, delays
- [x] Several targets per zone (item 37 part 1)
- [x] Ready-made: lights off and on, show, hide, move an object, text on screen
      (starting a sound works: event `play`) (item 37 part 1)
- [x] Choose target and event from a list instead of typing (item 37 part 1)
## 2. Conditions
- [x] Only with an item, only after another event, only when not looking (item 37 part 2)
- [x] Counters and story flags, saved with the game (item 37 part 2)
## 3. Scares
- [ ] Jumpscare class in the Apartment (rule 13), from engine animation, sound,
      camera shake and light functions
- [ ] Anomalies (*Alternate Watch*): objects that change unseen, and reporting them
## 4. Story
- [ ] Dialogue with choices, subtitles
- [ ] Cutscenes from the sequencer
- [ ] Switching levels, keeping flags and inventory (and saves holding the inventory and
      where things are: until then a save of flags alone can't be loaded sensibly in the
      Apartment, so its Save Slot only writes it, `load_on_start` off; item 37 part 2)
## 5. Scripts
- [ ] Lua that reloads while playing, for tuning without a rebuild

## Roadmap item 37 in parts
Sections 1 and 2 above, in two parts, each with one review. What a designer puts
together without code is the Apartment's own `EventZone` (game code, rule 13) and the
engine's general pieces it's built from (rule 14). There's no Level Blueprint: the
closest to what's asked ("pick an object, pick one of its events, in a list") is
Unity's `UnityEvent` in the Inspector (a list of calls, each a target object and one of
its functions from a dropdown) and Godot's signal connections; Unreal does it in a
Level Blueprint graph, which this engine leaves out.

- [x] 1. More events (section 1), C API 56: done, event calls in Rust and C++, the events
  a class answers, the engine's own (show, hide, turn_on, turn_off, toggle), their
  dropdown in Properties, the zone's Tell, text and move, the kitchen scare:
  - engine, a field of a new kind, an **event call**: an object of the level and the
    name of one of its events, saved by the object's name as object fields are (found as
    the actor is made, renamed with the object, kept within a prefab), alone or as an
    array. Rust `EventCall { object: ObjectRef, event: String }` (and `Vec<EventCall>`),
    C++ `nos::EventCall { Entity object; std::string event; }` (`NOS_EVENT_CALL`). Unity:
    a `UnityEvent`'s persistent calls; Godot: a signal's connections. A data file can't
    hold one (it names an object), as it can't hold an object
  - engine, the events a class answers, declared with it as its fields are: Rust
    `Actor::answers(e: &mut EventList)`, C++ `static void answers(nos::EventList& e)`
    with `e.add("open", "Opens it")`, a name and a tooltip each. Unreal: a class's
    `UFUNCTION(BlueprintCallable)` functions, listed where Blueprints call them; Godot: a
    script's methods in the connect dialog
  - engine, events every object answers by itself, as sounds answer `play` / `stop`
    already: any object `show` / `hide` (with what's attached; Unreal
    `AActor::SetActorHiddenInGame`, Godot `Node3D.show` / `hide`), a light `turn_on`,
    `turn_off`, `toggle` (Unreal `ULightComponent::SetVisibility` / `ToggleVisibility`,
    Unity `Light.enabled`). Put back on Stop as any change while playing
  - engine, `events.answered_by(object)`: the names of the events it answers, its class's
    then the built-in ones, Rust and C++ (Unreal: a class's functions, `UClass::FindFunctionByName`;
    Godot `Object.get_method_list`). What the editor lists comes from it (rule 2)
  - editor, Properties: an event call's row is an object picker over the level, and under
    it **Event**, a dropdown with a radio button for each event that object answers, its
    tooltip on each; an event it doesn't answer (typed in the level file, the class
    changed) is shown in the warning colour and can't be chosen again once another is.
    An array of them as other arrays (+, bin, Insert / Delete / Duplicate, drag)
  - game, the Apartment's `EventZone`: **Tell**, a list of event calls instead of one
    target and event (several objects, each its own event), the tag kept with its own
    event (`tag`, `tag_event`); ready-made: `text` shown on screen for `text_seconds`,
    an object moved to an Empty's place and turn over `move_seconds` (`move`,
    `move_to`); lights, sounds, showing and hiding through Tell. Door and Stalker declare
    their events (open, close, lock, unlock, use; wake, sleep)
  - the Apartment: a scare in the level without new code: a zone that turns a lamp off,
    plays a sound, shows a line on screen and moves a thing, once
- [x] 2. Conditions (section 2), C API 57: done in one part, the `game` flags and counts,
  `saves` in slots (only the flags and counts: the player's place, inventory and level are
  section 4's and later items'), EventZone's conditions and what it sets, a Pickup's
  flag, the Apartment's SaveSlot, its kitchen scare after the tape and unseen, three cold
  spots counted that unlock the bedroom, kept by a save. Decided: no Save / Load in the
  options menu (Unreal's templates have none; a game's menus are its own, later); the
  editor's Play saves in its own folder; flags shown while playing is a Later line:
  - engine, values for the story that last the whole game, across levels, until Stop:
    flags and counts by name (Unreal: variables of a `UGameInstance`, Gameplay Tags for
    flags; Godot: an autoload's variables), Rust and C++: `game.set_flag`, `flag`,
    `set_count`, `count`, `add_to_count`, `clear`; none as Play starts and after Stop
  - engine, saving them with the game in a slot, as Unreal's `USaveGame` with
    `SaveGameToSlot` / `LoadGameFromSlot` / `DoesSaveGameExist` / `DeleteGameInSlot`
    (Unity `PlayerPrefs` for the simplest), in the player's save folder, not in the project:
    `saves.save`, `load`, `exists`, `remove` (`delete` is C++'s own word), `<slot>.sav` in
    `%LOCALAPPDATA%\<game>\SaveGames`, the editor's Play's in `EditorSaveGames`, written
    beside and put in place, a slot's name checked (no paths), none in a run nobody is at
    unless `--save-folder` gives one
  - game, `EventZone` conditions built from them (rule 13): only with an item (asks the
    Apartment's `Inventory`: its own data), only after another event (a flag set by
    another zone or thing, and `enable` / `disable` events of its own: Unreal's Gate), only
    when the player isn't looking (from `rendering.was_drawn_of` and a ray from
    `camera.view_point`, as `sight.has_line_to` is a pawn's; Unreal's `WasRecentlyRendered`);
    sets a flag or adds to a count when it fires. Also a count high enough, not once a flag
    is set, asked while the player stays inside; a Pickup's `taken_flag`; `SaveSlot`
    (save, load, remove, `load_on_start`)
  - the Apartment: part 1's scare only after the tape was picked up and only while the
    lamp isn't looked at; a count for a small puzzle; flags kept by a save. Its Save Slot
    writes the save but doesn't load it as play starts: a save holds every flag, so it
    would have the tape taken while the tape lies on the table (and every Play start with
    the bedroom unlocked). A flags-only save can't be loaded sensibly there until section
    4 saves the inventory and where things are; tested with `load_on_start` turned on
