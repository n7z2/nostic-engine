# Editor

Goal: an editor that works like Unreal Engine 5.8 (rule 15), so building a level is
as quick as in Unreal and pleasant for hours, and anyone who knows Unreal finds
their way. How to use it today: [README, Editor](../../README.md#editor).

What there is today: a menu bar as Unreal's (File, Edit, Window, Tools, Build,
Select, Actor, Help), the main toolbar as Unreal's (Save, Selection Mode, Quick
Add, Play / Stop and its options), the status bar as Unreal's (Content Drawer,
the unsaved count) with toasts in the bottom right corner, and the panels as tabs that dock, float and
close, in Unreal's default layout: the viewport (drawn sharp at its own size, as
Unreal's; Play shows the game's render scale; Unreal's right-mouse fly camera and
its own toolbar), the Outliner top right, Details below it with World Settings as a
tab beside it, the Content Browser as the Content Drawer from the status bar
(Ctrl+Space, Dock in Layout makes it a tab), the Sequencer under the viewport when
a sequence is opened.

| Unreal 5.8 | Here | Plan |
|---|---|---|
| Level viewport and its toolbar | viewport; snapping on the main toolbar | 2 |
| View modes (Lit, Unlit, Wireframe…), Show flags | none yet | 2 |
| Outliner | Outliner, top right | 3 |
| Details | Details, below the Outliner | 4 and [Object settings](OBJECTS.md) |
| World Settings tab | World Settings tab, beside Details | 5 |
| Content Browser / Content Drawer | Content Drawer (Ctrl+Space), Content Browser 1 tab when docked | 6 |
| Asset editors (Static Mesh, Texture, Sound Wave) | pictures and sounds in the Content Browser | 7 |
| Blueprint with components | Prefab (`.prefab.ron`); components to come ([Object settings](OBJECTS.md) 6) | 8 |
| Play In Editor | Play / Stop in the toolbar | 9 |
| Project Settings, Editor Preferences | none yet | 10 |
| Output Log, console, stats, Insights | toasts in the corner; Show FPS in the viewport | 11 |
| Sequencer | Sequencer tab | 12 and [Cutscenes](CINEMATICS.md) |
| Landscape, Foliage modes | none yet | [World building](WORLD.md) 6 |
| Editor Utility widgets, plugins | add a panel in `crates/editor` | 13 |

## Left to Blender

Like many small studios using Unreal, we make assets outside the engine and import
them finished. The editor does **not** get: modelling (Unreal's Modeling Mode),
sculpting, UV and texture painting, rigging, animation authoring (Control Rig
keyframing), or an effects graph like Niagara. Models, animations, shape keys and
effects such as flipbook pictures or animated meshes come from Blender (guide:
[blender_guide.md](../blender_guide.md)). The editor arranges them, sets them up,
and game code (C++) gives them their logic. Blocking-out shapes, the Sequencer and
particle emitters, kept together in particle systems (emitters with settings, not a
graph: [World building](WORLD.md) 5, roadmap item 50), stay, because levels and scenes
are put together here.

## 1. Layout and look

### Roadmap item 17 in parts (planned 2026-12-14)
Each part builds, passes the tests and leaves the editor working. How Unreal 5.8
does it, as far as we know it (where unsure, it says so):
- **Tabs:** every panel is a tab in a tab stack; a tab is dragged into another stack,
  beside one (the blue drop targets), or out into a floating window; its X closes
  it. **Window** lists the panels (Level Editor: Viewports, Content Browser,
  Details, Outliner, World Settings...) and opens a closed one where it was (its
  old stack, or beside what it was next to); if that place is gone, it opens in a
  window of its own. **Window > Load Layout > Default Editor Layout** puts all back.
  The layout is kept per user in `Saved/Config/.../EditorLayout.ini`, not in the
  project or the level.
- **Default layout (UE5):** the viewport filling the left; Outliner top right;
  Details below it with World Settings as a tab in the same stack; the Content
  Browser as a drawer from the status bar (Ctrl+Space), not docked.

- [x] **Part 1: tabs and the Window menu.** With [egui_dock](https://crates.io/crates/egui_dock)
      0.16 (MIT, the release for egui 0.31, which bevy_egui 0.34 uses; chosen over
      writing our own docking). The panels become the tabs Viewport 1, Outliner,
      Details, World Settings (its own tab now; Details with nothing selected says
      so, as Unreal's), Content Browser 1 and Sequencer; drag, dock, float, close;
      **Window** opens each where it was, else in its own window; **Window > Load
      Layout > Default Editor Layout**; Unreal's default layout, except that the
      Content Browser and Sequencer are docked under the viewport until part 2;
      the layout saved per user in `.editor/EditorLayout.ron` (as `EditorLayout.ini`)
      and restored. Ctrl+Space and the status bar's button show and hide the
      Content Browser tab for now. Differences: right-clicking a tab gives Close
      Tab and Undock (Unreal floats only by dragging; its tab menu we don't know
      exactly; egui_dock's word "Eject" isn't used, as Unreal's Eject is F8 while
      playing); the viewport shows its tab bar (Unreal hides the viewport's tab
      well); each panel has one instance (no Details 2...).
      Screenshot flags `--window-menu`, `--float-tab`, `--close-tab`.
- [x] **Part 2: the Content Drawer.** Ctrl+Space and the status bar's Content
      Drawer button slide the Content Browser up from the bottom over the layout
      and close it when clicked elsewhere; its **Dock in Layout** button docks it
      as Content Browser 1; the default layout then has no docked Content Browser,
      as UE5's. Done: the drawer slides up in a tenth of a second from the left
      of the editor, its bottom on the status bar (by default the full width and
      about 40% of the height), and goes down on a click anywhere else (the
      panels, a floating tab's window, the rest of the status bar; not on its own
      menus and the Rename / Delete Assets windows, which are above it) and when
      an asset is dragged out of it, so it can be dropped in the viewport (as
      UE5's). An asset let go over the drawer goes to the drawer (a folder), never
      into the level under it. Dock in Layout and **Window > Content Browser 1**
      dock it under the viewport (or where it was last), with the Sequencer. The
      Sequencer is no longer in the default layout either: it opens under the
      viewport with a sequence, as Unreal's.
      **The user's decisions (2026-12-14):** Ctrl+Space (and the Content Drawer
      button) simply shows and hides the Content Browser, every time: docked, its
      tab is hidden and comes back in its place (kept between sessions); else the
      drawer goes up or down (a Content Browser floated in a window comes back in
      its window). The drawer has an **Auto-hide** box: on, it goes down once the
      mouse has been away from it (16 points past its edges) for a third of a
      second, but never while it's in use: the keys in its search box, its Rename
      / New folder / Delete Assets window open, its menus, resizing it, dragging an
      asset out; off (the default), it stays until Ctrl+Space or a click elsewhere.
      A file just made (Save as asset, Duplicate) shows the Content Browser (the
      drawer, or its tab), as Unreal syncs it to a new asset. Its
      top edge drags its height and its right edge its width (at least 420 x 160
      points, never bigger than the space, so it stays on screen when the window
      shrinks). Auto-hide and the size are saved per user with the layout and
      survive Load Layout > Default Editor Layout. Differences: the drawer has its
      own title row with Auto-hide and Dock in Layout (Unreal puts Dock in Layout
      at the right of the Content Browser's toolbar); it doesn't take the keyboard
      focus to its search box on opening. Screenshot flags `--asset-tray`,
      `--tray-size WxH`, `--tray-auto-hide` (`--folder`, `--asset-menu`,
      `--delete-asset` open it too).
- [x] **Part 3: the menu bar as Unreal's.** File, Edit, Window, Tools, Build,
      Select, Actor, Help, in Unreal's order (`crates/editor/src/menu.rs`). Only
      what this editor can do is listed; each line shows its shortcut at the right,
      and that shortcut runs the very same command (one table: the keys of these
      lines moved there from the camera's, history's and Save's own key checks).
      Lines that can't run now are greyed out and say why on hover ("Nothing is
      selected", "Not while playing"). The keys work wherever the keyboard is, as
      Unreal's (Undo, Save, New Level, Build with the Content Browser in use too),
      except that the lines on the level's selection (Delete, Duplicate, Rename,
      Hide, Show All, Snap to Floor, Select All / Unselect All / Invert) leave
      their keys to the Content Browser while it has them; none runs while a menu
      or popup is on screen (this frame or the last), so Esc only closes it, as in
      Unreal. Only what's drawn counts: a combo box left open in a tab that was
      then hidden stays "open" in egui's memory but blocks nothing. AltGr+S
      types a letter, not Save As: on Windows winit gives AltGr as the right Alt
      alone, so it never matches Ctrl+Alt (Ctrl with either Alt + S is Save As).
      Submenus have Unreal's chevron at the right in place of
      egui's triangle (the missing arrows of part 1's pictures came from the
      stand-in menu drawn for screenshots; `--menu` now opens the real one).
      Section names in small grey capitals, as Unreal's. What's in it:
      - **File:** LOAD AND SAVE: New Level > Empty Level (Ctrl+N), Demo Level;
        Open Level > the levels in `assets/levels/`; Save Current Level (Ctrl+S);
        Save Current Level As... (Ctrl+Alt+S); then Exit.
      - **Edit:** HISTORY: Undo (Ctrl+Z), Redo (Ctrl+Y, also Ctrl+Shift+Z), with
        what they'd undo ("Undo Move TV"); EDIT: Duplicate (Ctrl+D), Delete.
      - **Window:** as part 1 (LEVEL EDITOR panels; LAYOUT > Load Layout).
      - **Tools:** AUDIO: Sound Volumes > (the old Sound menu's sliders).
      - **Build:** LIGHTING: Build Lighting Only (Ctrl+Shift+;), our vertex bake.
      - **Select:** SELECTION: Select All (Ctrl+A), Unselect All (Esc, new),
        Invert Selection (Ctrl+I, new).
      - **Actor** (the selection, as Unreal's actor menu): ACTOR: Edit >
        Duplicate, Delete, Rename (F2, from anywhere: opens the Outliner's text
        field); Visibility > Hide Selected (H), Show All (Ctrl+H); Transform >
        Snap to Floor (End).
      - **Help:** HELP: Editor Controls > the viewport's mouse and keys.
      The old **Add** menu is gone from the bar (the toolbar's + Add stays, Quick
      Add in part 4); the old **Sound** menu is Tools > Sound Volumes.
      **Not sure of Unreal 5.8 (from memory, not checked against the editor):** the
      section names (LOAD AND SAVE, HISTORY, EDIT, AUDIO, LIGHTING, SELECTION,
      ACTOR, HELP) and that Exit has none; that the Actor menu's submenus are
      named Edit / Visibility / Transform and "Show All" (maybe "Show All
      Actors"); that Build Lighting Only is Ctrl+Shift+; and Save Current Level As
      is Ctrl+Alt+S; Invert Selection Ctrl+I. **Differences:** Unreal's New Level
      (Ctrl+N) and Open Level (Ctrl+O) open dialogs (templates; a level picker);
      ours stay submenus (the coordinator's decision, 2026-12-14; the dialogs
      have their own line below), Ctrl+N makes an empty level and Ctrl+O isn't
      there yet;
      Unreal has no Sound Volumes (ours is a preview of the sound groups); Help
      has no Documentation / Forums / About, but our controls list. **Left out
      until the editor can do them:** Recent Levels, Open Asset (Ctrl+P), Save All
      (Ctrl+Shift+S), Choose Files to Save, Import Into Level, Export, projects
      and C++ class lines, Undo History, Cut / Copy / Paste, Editor Preferences,
      Project Settings, Plugins, Unreal's other Build lines (Build All Levels,
      geometry, navigation, reflection captures, lighting quality and info), the
      Select menu's by-class / by-material / BSP lines, the actor menu's
      attaching, grouping, pivot and other snapping lines, Lock Actor Movement
      (stays out, the coordinator's decision: our Outliner's Lock also stops
      clicks and deleting, more than Unreal's, so it stays there),
      Focus (F works, Unreal has it in the viewport). Screenshot flag `--menu
      <name>` opens a menu as by a click (`--window-menu` still opens Window).
- [x] **Part 4: the main toolbar as Unreal's** (`crates/editor/src/toolbar.rs`).
      From left to right, in Unreal's order: **Save** (the disk: Save Current
      Level, Ctrl+S); the **mode selector** ("Selection Mode", a dropdown with
      one radio button, Selection, the only mode so far); **Quick Add** (the green
      +, a dropdown with everything the old Add menu put in the level, the game's
      classes too); then in the middle of the bar the **Play group**: while
      editing Play (Unreal's green triangle, Alt+P, new) and its options (⋮,
      "Change Play Mode and Play Settings": MODES, radio buttons, Selected
      Viewport); while playing Stop (the red square, Esc) where Play was, and
      the options. Save, the mode selector and Quick Add are greyed out while
      playing. The dropdowns are as wide as what's in them. The buttons
      run the menu bar's commands (`menu::MenuCommand`: Save Current Level, and
      the new Play and Stop), so a button, its menu line and its key are one;
      the tooltips are the command's name and shortcut, as Unreal's ("Save
      Current Level (Ctrl+S)", "Play (Alt+P)", "Stop (Esc)"; greyed out, why).
      Esc while playing is Stop's key from the same table (Unselect All's while
      editing: two commands share a key only if they never run at once), by the
      menus' rules: with a menu or popup open, or an editor text field (the
      Outliner's search) typing, Esc closes or ends that only and Play goes on,
      as in Unreal; a game's own text box keeps its Esc too. The old
      toolbar's **Bake lighting** is gone: UE5's toolbar has no Build button, it's
      **Build > Build Lighting Only** (Ctrl+Shift+;). Screenshot flag
      `--top-bar-menu select` (`create`, `play-options`) opens a dropdown as a click
      does. **Left out until the editor can do them:** Unreal's other modes
      (Landscape, Foliage, Mesh Paint, Modeling...: [World building](WORLD.md) 6)
      and their Shift+1.. keys (Selection's Shift+1 would do nothing yet); the
      Blueprint menu (no Blueprint classes; our prefab is made with the
      Outliner's Save as asset); the Cinematics menu (Add Level Sequence: a
      sequence is opened from the Content Browser today); Pause and Eject while
      playing, and the play modes New Editor Window, Standalone Game, Simulate,
      Spawn Player At, the number of players and Advanced Settings (all
      [Play In Editor](#9-play-in-editor), item 34: the engine had no pause then,
      which the editor's Pause must use, rule 2); Platforms (packaging, item
      35); Unreal's Settings button at the right (Editor Preferences and
      Project Settings, item 21). **Not sure of Unreal 5.8 (from memory):** the
      exact icons and whether its buttons show text (ours: text only on the mode
      selector); the heading MODES and the tooltip "Change Play Mode and Play
      Settings"; whether UE 5.8's Play group is centred on the bar or follows the
      left group (ours is centred, after the left group when the window is
      narrow); the Quick Add menu's own groups (Unreal's: Basic, Lights, Shapes,
      Cinematic, Visual Effects, Geometry, Volumes, All Classes); ours keep the
      old Add menu's groups until the Place Actors panel ([World building](WORLD.md)
      8).
- [x] **Part 5: the status bar as Unreal's, and toasts** (`crates/editor/src/status_bar.rs`,
      `toast.rs`). **Status bar:** on the left the **Content Drawer** button
      (part 2); at the right end Unreal's unsaved count, **"1 Unsaved"** (the
      disk icon, orange while something is unsaved, "0 Unsaved" greyed
      otherwise): its tooltip names what's unsaved ("Apartment (level)") and a
      click runs Save Current Level from the command table (Unreal's opens the
      Save Content window, which we don't have: only the level is tracked).
      What it showed and Unreal's doesn't is gone from it: the level's name is in
      the window's title ("Apartment* - Nostic Engine Editor", `*` while unsaved;
      Unreal shows it on its level tab at the top left, which we don't have);
      the frame rate is the viewport's Options > Show FPS, as Unreal's; Playing /
      Editing is the toolbar's Play or Stop; the time the light took is in the
      Build Lighting toast; "Press Esc to stop" is Stop's tooltip. **Toasts**
      (Unreal's `SNotificationItem` from an `FNotificationInfo`): a dark box in
      the bottom right corner above the status bar, a bold text and an optional
      grey sub-text, and its state as Unreal's `ECompletionState`: none
      (information, an (i)), pending (a turning spinner, Unreal's throbber),
      success (a green tick), fail (a red cross). It fades in in 0.5 s
      (`FadeInDuration`), stays 3 s (6 s for a failure; `ExpireDuration`) and
      fades out in 2 s (`FadeOutDuration`); a pending one stays until its work
      ends, then turns into success or fail with a new text and fades out
      (`SetCompletionState`, `SetText`, `ExpireAndFadeout`). Newer ones come in
      at the bottom and push older ones up; at most 5 (the oldest that isn't
      pending goes); the same message again shows the toast again rather than
      another. Everything the status bar used to say in passing is a toast now:
      Save Current Level → "Saved Apartment" with the file under it (success),
      a save or load that failed (fail; also a level that fails to open at
      startup); Build Lighting → "Building lighting"
      (pending) → "Lighting build completed", "12 meshes, 3400 vertices in 15 ms";
      a clip's Bake → Sequencer → "Baking Walk" → "Baked Walk" (or "Couldn't
      bake Walk" when its model went away during the bake: deleted, undone,
      another level opened); Undo / Redo
      ("Undo: Move Sofa"), the Content Browser's results (Deleted, Moved,
      Duplicated, Copied path, why it refused), locked objects, Snap to Floor
      with nothing below, prefab and sequence saved, autosave failed,
      recovered. Gone without a toast, as in Unreal: "Placed X" and "Put X on Y"
      (both shown by the level itself), "Loaded N objects". Toasts are painted on
      egui's **Tooltip** layer with no widgets, so they take no clicks and no
      keys (the viewport and panels under them work as usual) and never count as
      an open menu (`menu::menus_open` looks at the Foreground layer). Screenshot
      flags `--toasts` (one of each kind) and `--bake-lighting` (runs Build
      Lighting Only at frame 60). **Left out until the editor can do them:** the
      Output Log and Cmd (the console line) on the left ([Logs](#11-logs-console-and-performance),
      none yet); Unreal's progress area for long work (our bake takes a frame;
      the toast's spinner stands for it); Trace / Insights, Derived Data and
      Revision Control at the right; toasts' buttons and links ("Undo", "Show in
      Content Browser"), their close button and keeping one while pointed at
      (ours take no mouse at all). **Not sure of Unreal 5.8 (from memory):** the
      unsaved count's exact words and icon ("1 Unsaved"; Epic's docs only say the
      status bar has a widget for unsaved assets, and a book that it's at the
      bottom right and opens Save Content); the fade times
      (Unreal's `FNotificationInfo` defaults as we remember them: in 0.5 s, out
      2 s; its default stay is shorter, 1 s, and the editor's own notifications
      set longer ones, so ours stay 3 s); whether newer toasts come in at the
      bottom or the top; the info toast's icon (Unreal's may have none);
      Unreal's texts ("Lighting build completed"...).
      **From part 4's review, the Play group's place:** Epic's page "Level Editor
      Toolbar" (dev.epicgames.com) lists the toolbar's parts in a table (Save,
      Toolbar Modes, Quickly Add, View, Blueprints, Cinematics, Play In,
      Launch) but doesn't say
      whether the Play group is centred or follows the left group, so that is
      still unconfirmed; the toolbar is unchanged (centred).

### Roadmap item 21 in parts (planned 2026-12-15)
Rule 15 as rewritten on 2026-12-15: Unreal's way of working and shortcuts, our
own names (the rule's table), layout and look. Each part builds, passes the
tests and leaves the editor working. Code keeps its `Actor` classes and its
module names (`outliner.rs`, `details.rs`...); only what the editor shows and
saves changes.
- [x] **Part 1: the names.** Tabs Viewport, Assets, Properties, Scene, Level
      Settings, Timeline (Window menu: PANELS; Load Layout > Default Layout);
      the Content Drawer is the **Asset Tray** (status bar button, its title,
      Dock as Tab); the **Object** menu; the toolbar's **Select** mode and
      **+ Create**; Play's options In Viewport. Unreal's feature names given
      plain ones: Post Process (a Camera's section) is **Screen Effects** with
      its **Effects** list, the Post Process Volume an **Effect Volume** (its
      sections **Effect Volume**, with **Everywhere** for Infinite Extent, and
      **Box**), Favorites **Pinned** (Pin / Unpin, a pin left of a row), Show
      Only Modified Properties **Only Changed Settings**, Actor class **Game
      Class**, Copy Display Name **Copy Name**; tooltips, hints and toasts that
      named panels follow (Use the asset selected in Assets, Show in Assets,
      Use the selected object, Pick in the viewport). Layouts saved with the old
      tab names still open (the old names read as the new; a file with a tab
      it doesn't know falls back to the default layout), and rows pinned under
      the old section names stay pinned. A test reads every text in the
      editor's code for Unreal's names (`crates/editor/tests/own_names.rs`).
      The Apartment's volume is "Effect Volume: Storage".
- [x] **Part 2: the rest of Unreal's wording**, menu lines and windows copied
      word for word: Save Current Level, Build Lighting Only, the asset menu's
      headings and Reference Viewer... / Size Map..., the Delete Assets window
      (Pending Deleted Assets, Asset Referencers, Force Delete), N Array
      elements / Index [ 0 ], the colour picker's Hex Linear / Hex sRGB, the
      object and asset pickers' headings; Help > Editor Controls' text.
      Done in our words (Save Level, Bake Lighting, Delete from Assets with
      Delete Anyway, N items / [0], Linear Hex / Hex, CHOSEN...), also the
      viewport's Options (Hide Editor Shapes, Render Scale), Show, camera speed,
      Light Count, Keep Proportions, a collision volume's rows and the status
      bar's "1 to save"; `own_names.rs` now reads lowercase texts too (ids and
      search words left out by use) and knows these phrases.
- [x] **Part 3: the layout.** One top bar (the menus left, Play / Simulate /
      Stop in the middle, Save, Create, Select and Export right); Scene left,
      full height beside the viewport; Properties right with Level Settings as
      a tab beside it; the Asset Tray along the bottom (Ctrl+Space); an old
      layout file opens in the new default once. Done: one bar for menus and
      buttons (Play / Stop and Play's options in the middle; Save, + Create,
      Select on the right); three full-height columns, Scene, Viewport,
      Properties + Level Settings; Assets and the Timeline dock under the
      viewport; the layout file carries a version (as Unreal's layout names),
      an older one opens in the new default once (its Asset Tray settings
      kept). Simulate and Export are left out until they exist (items 26 and
      37; noted in 9 and SHIPPING.md): only what the editor can do is on the bar.
      Screenshot flag `--open-tab`.
- [x] **Part 4: the look.** Dark charcoal with a muted amber accent, our own
      spacing and rounded panels, the open icon font's icons. Done: every colour
      in `theme.rs` (neutral charcoal greys, amber accent / selection / pin, the
      axis, warning and Timeline colours moved in), rounded panels with dark
      gaps, the panel in use outlined in amber, Phosphor icons in place of the
      last text symbols; the viewport's helper shapes and the thumbnails'
      background in the theme too; vector boxes and colour swatches give way
      in a narrow Properties, which is wider in the default layout; tests for
      contrast and amber, and `tests/own_look.rs` keeps colours out of the
      other files.
- [x] **Part 5: flags and pictures.** The editor's command-line flags and
      screenshot names follow the names (`--content-drawer`, `--details-*`,
      `--details-favourite`...); the README's editor picture retaken. Done:
      `--content-drawer` → `--asset-tray`, `--drawer-size` → `--tray-size`,
      `--drawer-auto-hide` → `--tray-auto-hide`, `--details-menu` /
      `-section-menu` / `-search` / `-settings` / `-picker` / `-eyedropper` /
      `-colour` → `--properties-...`, `--details-only-modified` →
      `--properties-only-changed`, `--details-favourite` → `--properties-pin`,
      `--details-element-menu` → `--properties-item-menu`, `--toolbar-menu
      mode` → `--top-bar-menu select`, `--screen-percentage` (and
      `--viewport-menu screen-percentage`) → `--render-scale`,
      `--build-lighting` → `--bake-lighting`. The old names still work for a
      while, with a warning (`screenshot::OLD_FLAGS`); every flag is read
      through `screenshot::args()`. The files the editor writes by itself
      (`game-<time>.png`) had no Unreal name. `tests/own_names.rs` checks
      every flag's words too. The `--ui-screenshot` picture follows the
      window's real size and display scale (no more editor in the corner of a
      bigger black picture). README's picture and its caption retaken.

- [x] One theme: font, icons, a colour per kind of thing
- [x] Pictures of the whole window from a terminal (`--ui-screenshot`)
- [x] Panels fold away (Ctrl+Space)
- [x] Unreal's default layout: Outliner top right, Details below it, World Settings
      as a tab beside Details, Content Drawer from the bottom, viewport filling the rest
      (item 17 parts 1 and 2)
- [x] Panels are tabs that can be dragged, docked, floated and closed; the **Window**
      menu opens them again; **Window > Load Layout** with "Default Editor Layout";
      the layout is remembered between sessions
- [x] Menu bar as Unreal's: File, Edit, Window, Tools, Build, Select, Actor, Help
      (Add moves to the toolbar's Quick Add button, Sound into Tools) (item 17 part 3)
- [ ] New Level and Open Level dialogs as Unreal's: File > New Level... (Ctrl+N)
      with its templates (Empty Level, Demo Level...), Open Level... (Ctrl+O) with
      a level picker, in place of the submenus
- [ ] Main toolbar as Unreal's: Save, mode selector (Selection, Landscape, Foliage),
      Quick Add (+), C++ classes menu, Cinematics menu, the Play group (Play, its
      options dropdown, Stop, Pause, Eject), Platforms (build the game). Save, the
      mode selector with Selection, Quick Add, Play / Stop and the options with
      Selected Viewport done (item 17 part 4); the rest when the editor can do it
- [ ] Status bar as Unreal's: Content Drawer button, Output Log, a console line
      (`Cmd`), what's being saved or built, version control state. The Content
      Drawer button and the unsaved count done (item 17 parts 2 and 5); what's
      being built is a toast; the rest with Logs (11) and version control
- [ ] Remember panel sizes, open folders and the camera per level
- [ ] Notifications as Unreal's toasts in the corner: fade away, with a progress bar
      for long work (baking light) and buttons ("Undo", "Show in Content Browser").
      Toasts that fade, pending with a spinner turning into success or fail,
      done (item 17 part 5); the progress bar and buttons still to come
- [ ] Interface size (DPI scale) and the theme's colours in Editor Preferences
- [ ] Tooltips on every button with its shortcut, as Unreal's

## 2. Viewport
What there is: move, rotate and scale with a gizmo (W / E / R), world or local
(Ctrl+`), snapping for each with its own step, the fly camera, focus (F),
selecting by clicking or a box, dropping to the floor (End), dragging models,
prefabs and textures in.

**The viewport toolbar** (along the viewport's top, as in Unreal 5.8):
- [x] **View mode** dropdown with radio buttons: Lit, Unlit, Wireframe, Lit
      Wireframe, Lighting Only, Light Complexity (how many lights reach a surface),
      Collision (what's solid, as it's solid: a simple shape as that shape, the rest
      as its triangles; blue stays put, orange is a physics prop; item 40 part 2), Vertex
      Colours, Baked Lighting (the bake alone); Alt+2 to Alt+7 as Unreal's (Alt+5,
      Unreal's Detail Lighting, is Lit Wireframe). The engine's `DrawMode`, also set
      from game code
- [ ] Collision coloured by who it stops, once there are collision channels
      ([Objects](OBJECTS.md))
- [x] **Snapping**, each a toggle with a dropdown of steps beside it, chosen with
      radio buttons and shown on the button: move (0.01, 0.05, 0.1, 0.25, 0.5, 1, 5,
      10 m), rotate (1, 5, 10, 15, 30, 45, 90°), scale (0.0625, 0.125, 0.25, 0.5, 1),
      and a custom step; remembered in `.editor/viewport.ron`
- [ ] Snapping to surfaces (rotate to the surface, offset from it) as its own toggle
- [x] **Perspective** dropdown with radio buttons: Perspective, Top, Bottom, Left,
      Right, Front, Back (orthographic, with a grid in metres that spreads out when
      zoomed out; right mouse pans, the wheel zooms), and the field of view;
      Alt+G, Alt+J, Alt+H, Alt+K (Shift for the opposite side) as Unreal's
- [x] **Show** dropdown with check boxes (Unreal's show flags) and "Use Defaults":
      grid, selection, bounds, lights, sounds, volumes and zones, cameras, helpers;
      fog, sky and particles (the engine's `ShowFlags`, also set from game code)
- [ ] Show flags still to come: collision, navigation, weather, the game's own HUD
- [x] **Camera speed** dropdown: a slider from 1 to 8 and a speed scalar, also
      changed with the mouse wheel while flying, as Unreal's. The wheel without
      flying moves forward and back
- [x] **Options** (Unreal's hamburger menu): Game View (G: hides the grid and the
      shapes of lights and sounds), Show FPS, Screen Percentage (a submenu as
      Unreal's: the current percentage and what sets it, and the viewport's own
      Custom Override, 10 to 100%), Preview Game Resolution (below), Screenshot
      (F12); remembered in `.editor/viewport.ron`
- [ ] Options still to come: Realtime on and off, stats, Immersive (F11),
      high-resolution screenshot, viewport layouts (one, two, three or four
      viewports), maximise
- [x] World / Local and the gizmo buttons move from the main toolbar into the
      viewport toolbar, as in Unreal 5.8

- [x] The viewport draws at its own size in real pixels, filling the panel, as
      Unreal's; while playing, at the game's render scale ([Rendering](RENDERING.md) 6,
      part 1). The old "960 × 672" label in its corner is gone
- [x] A switch to preview the game's resolution and render scale while editing
      ([Rendering](RENDERING.md) 6, part 3): Options > **Preview Game Resolution**
      draws the view in the game window's shape (the project's resolution, or the
      monitor's own when borderless), black bars around it as Unreal's camera
      aspect ratio bars, and at the game's render scale; also while playing.
      Unreal has no one switch for this: it's the Play window's size (Editor
      Preferences > Play, New Window Size) and the game's screen percentage seen
      in Play; ours shows both while editing, in the same viewport

**Working in the viewport:**
- [x] Move, rotate, scale, snapping, fly camera, focus (F)
- [x] Duplicate (Ctrl+D)
- [x] See the object while dragging it in
- [x] Drop to the floor (End)
- [x] Drag a texture onto a wall
- [ ] Alt+drag duplicates; copy and paste (Ctrl+C / Ctrl+V) also between levels
- [ ] Turn a dragged object to face out of a wall
- [ ] Vertex snapping (hold V), pivot moved for a while (Alt+middle-drag)
- [ ] Right-click menu on objects as Unreal's: Edit, Select (all of this kind, all
      with this material), Transform (snap to floor, mirror), Pivot, Group (Ctrl+G),
      Attach To, Convert to prefab, Play From Here, Browse to Asset (Ctrl+B)
- [ ] Camera bookmarks: Ctrl+1..9 saves, 1..9 jumps back, kept with the level
- [ ] Pilot an object (a camera or light): the view becomes its, moving the view moves it
- [ ] Measure distances (middle-drag in an orthographic view)
- [ ] Grid on the floor, with its size following the move snap
- [ ] Lock an object's movement (it can't be moved by accident)
- [ ] Highlight what's under the mouse; outline the selection as Unreal's

## 3. Outliner
- [x] Folders in folders: create, rename, drag into, remove
- [x] Undo puts things back where they were in the list
- [x] Icons, counts, rename with F2 or double-click, right-click menu
- [x] Selecting in the viewport opens the folder and scrolls to it
- [x] Sort loose objects into folders by kind
- [x] Select several (Ctrl, Shift, a box in the viewport) and move or edit them together
- [x] Hide and lock objects while editing, for example the ceiling
- [ ] Columns as Unreal's: visibility (eye), lock, label, type; sortable; pin
      objects to keep them on top
- [ ] Attach by dragging one object onto another (parent and child), shown as a tree
- [ ] Filters: only lights, only sounds, only what has a class, only selected
- [ ] Drag to change the order
- [ ] Several levels at once (sub-levels), each with its own list (with
      [Rendering](RENDERING.md) 5)

## 4. Details
What can be set on an object has its own plan: [Object settings](OBJECTS.md). This
part is about the panel itself, as Unreal's Details.

### Roadmap item 19 in parts (planned 2026-12-14)
Each part builds, passes the tests and leaves the editor working; each is one
system (the Details panel) and as far as possible editor-only. How Unreal 5.8 does
it, as far as we know it (where unsure, it says so):
1. [x] **Transform section.** Unreal: rows Location, Rotation, Scale, then Mobility;
   each vector as three boxes whose left edge is coloured red, green, blue for X, Y,
   Z (UE5 dropped the X / Y / Z letters); a reset arrow at the row's end when
   it differs from the default; next to the name Scale a padlock, **Preserve Scale
   Ratio**, that makes one axis change the others in proportion; Mobility as three
   buttons side by side, **Static / Stationary / Movable**, the chosen one lit.
   Here: the same rows, Location in metres (`1.00 m`) and Rotation in degrees
   (`90.0°`) as rule 15 asks (whether 5.8 shows `cm` in Location by default
   depends on its Display Units preference; not checked), Scale with the padlock,
   (with it on, a typed value counts on Enter, so "0.5" doesn't pass through "0";
   an axis that is or becomes 0 is taken as typed and leaves the others; with
   several selected each other object's own scale changes by the same ratio),
   Mobility **Static / Movable** for things with a surface (shapes, models, TVs,
   characters): Static is the old Rendering > Static check box (baked light and
   shadows, never moves, turns Simulate physics off), Movable is lit live and can
   simulate physics (ticking Simulate physics sets it, as before; whether 5.8
   switches Mobility itself there or only warns wasn't checked). Every vector in
   Details now has the coloured edges and boxes of one width, so rows line up. Where we differ: no
   Stationary for objects (in Unreal it's for lights; a Stationary mesh means
   nothing to our baker); lights keep their own **Baked / Dynamic / Both** in the
   Light section, because our Both lights Static things twice (baked and live)
   where Unreal's Stationary bakes them only, so calling it Stationary would be
   wrong until the engine's Both changes (a later part, or a question for the
   user); Location / Rotation / Scale have no Relative / World dropdown yet
   (Unreal's arrow next to the name), nothing is attached to anything yet; the
   padlock is kept while the editor runs, not saved per user as Unreal does; the
   Outliner's lock greys out the values but not Mobility.
2. [x] **Right-click on a value:** Copy, Paste, Reset to Default (Unreal also has
   Copy Display Name / Copy Property Path); on a section's title: copy and paste all
   of it. Values as text on the system clipboard, as Unreal's.
   Here (`property_menu.rs`): a right-click anywhere on a row of Details (its name,
   its boxes, out to the panel's edge) opens **Copy**, **Paste**, **Copy Display
   Name**, **Reset to Default** (greyed out at the default); a greyed-out row (the
   Outliner's lock) can be copied but not pasted into or reset. On a section's
   title, **Copy All** and **Paste All**: every row of the section as a
   `Name=value` line, pasted back by name (rows not in the text, or greyed out,
   are left alone; duplicates in order). Values are written as the level file
   writes them (RON: `1.5`, `(1.0,2.0,0.0)`, `"Door"`, `Static`); pasted text that
   isn't RON is taken as words where the value is words; what doesn't fit is a
   toast ("Can't paste "Door" into Mass") and changes nothing. Pasting is an edit
   like any other: undone with Ctrl+Z, and with several selected it goes to all of
   them. Every row of every section has it: rows built with Details' `field`;
   Mobility; the Shape, Sound and Physics sections' rows (Shape's kind and sizes,
   each size with the default of a new shape of its kind; the Sound section's
   rows and its attenuation; Simulate physics, Solid, Made of, Footsteps), the
   check boxes now as rows (Blob shadow, Hidden in game, a camera's VHS look),
   Collision Volume's Shape and the Actor class's Class; class fields with the
   field's own kind (a whole number stays whole). A choice from a list (a shape's
   kind, Made of, Class) is copied and pasted by its name. Percentages are copied
   as shown (See-through `40.0`, Volume `90.0`). A plain path pastes into a
   texture or picture. Scale's padlock is only for an edit of one axis in its
   boxes: Paste, Reset to Default and the reset arrow set the value as it is, as
   Unreal's. Paste All is greyed out on a folded section, like Copy All. World
   Settings (its own tab) has no menu; Tags (a list) has its own since part 7a. Screenshot flags
   `--properties-menu "Mass"` (a row's menu), `--properties-section-menu "Transform"`
   (a section title's) and `--properties-search`. Where we differ or weren't sure: no **Copy Property Path**
   (our settings have no property paths yet; with part 8's per-field metadata);
   Unreal's exact names of a category's entries ("Copy All" / "Paste All" here)
   and whether its row menu has Reset to Default weren't checked in 5.8; Unreal's
   clipboard text is its own (`(X=1.0,Y=2.0,Z=3.0)`), ours is RON, so values don't
   paste between the two; no Ctrl+C / Ctrl+V on a hovered row (Ctrl+C copies
   objects in the editor).
3. [x] **Number fields:** drag on a field's name to change it, sums typed into
   number fields (`2*1.5`), units on every field (m, °, kg, s). Unreal: a number
   is a spin box (`SSpinBox` / `SNumericEntryBox`): dragged left and right on the
   box, clicked to type; what's typed counts on Enter or when the box is left (Esc
   goes back), and may be a sum (`+ - * / ^`, brackets: Unreal's math expression
   evaluator) or a value in another unit of the property's kind (`10cm`, `1ft`,
   with its `Units` metadata); the unit after the number, the number without
   trailing zeros but with one decimal (`1.0`, `0.25`). Here (`number_field.rs`):
   every number box of Details, World Settings and the Sound section is one such
   box (`number_field::number`, sliders `number_field::slider`): dragged on it, or
   on its row's name (the left-right cursor shows there; Shift ten times faster,
   Ctrl ten times slower, as Unreal's spin boxes, for the box too since part 4;
   a row greyed out doesn't change), typed sums with `+ - * / ^` and brackets, units of
   the same kind converted (`50 cm` or `50cm` into metres, `1 rad` into degrees,
   `500 g` into kilograms, `250 ms` and `1 min` into seconds; a box in m/s takes
   `2 m/s`), counted on Enter or when the box is left, Esc keeping the old value;
   anything else (`3 kg` in metres, `1/0`, words) changes nothing. Numbers shown
   as Unreal's (`10.7 m`, `1.0`). Units on every value that has one: lengths in
   m (now also Shape's Size and Opening, Sound zone and Collision Volume sizes,
   Area, Location of a volume, Fog start / end), angles in °, kg, s, px, %,
   speeds in m/s (Particles' Speed and Spread, Clouds' Wind, Physics' Starts
   with), rates in /s and /min (New ones, Moves, Lightning); values that are a
   multiplier or a part (Scale, Gravity, Friction, Brightness, Pitch, Tiling,
   Echo...) have none, as in Unreal. Where we differ: dragging on a row's *name*
   is a deliberate difference from Unreal, whose spin box is dragged only on the
   box (dragging a label is Unity's and Blender's way); it's kept because the
   roadmap asks for it, and the box drags as Unreal's too. A name that drags
   keeps its tooltip (fixed in part 4). A row of several numbers (a vector: Location,
   Size; Live for's two) is dragged on each box, not on its name, as there's no
   one number to change. Class fields of C++ classes take sums and name drags,
   and show the unit the class gives them since part 8a (`Units`). Unreal's units also include feet and inches; ours are
   metric only. The Sound menu's volume sliders (not Details) are unchanged.
   Also fixed: Paste All of a Physics section copied from something made of
   none of the materials (`Made of=""`) leaves Made of as it is instead of a
   false "Can't paste" toast.
4. [x] **Asset pickers:** a thumbnail, a dropdown with search, "Use selected asset
   from Content Browser" and "Browse to" buttons (textures, sounds, videos, models).
   Unreal (`SObjectPropertyEntryBox`): the asset's thumbnail on the left with its
   kind's colour along the bottom (hovering shows its name and path; a sound's
   shows a play button), beside it a dropdown with the asset's name, and under
   that two small buttons, **Use Selected Asset from Content Browser** (an arrow)
   and **Browse to Asset in Content Browser** (a magnifying glass); the dropdown
   opens a menu, **Current Asset** (Edit, Copy, Paste, Clear) then **Browse**: a
   search box over the assets of the property's class, each with a small
   thumbnail, and the number of items. Here (`asset_picker.rs`): every file of
   Details is such a picker: Material > Texture, Sky > Picture, Particles >
   Picture (textures), TV > Video, the Sound section's Sound, Physics > Hit
   sound, Footsteps and a C++ class's sound fields (a sound may be a folder: a
   random one from it, shown with a folder icon), and a new **Model** section
   with **Model**, a placed model's file (Unreal's Static Mesh section): another
   file builds the object again, keeping its undo steps, its place in the
   Outliner and the selection; with several selected each takes the new file. The
   thumbnails are the Content Browser's (models and prefabs photographed,
   textures as themselves, sounds as their wave); a missing file shows a warning
   and its name in orange. The dropdown opens below, or above where there's no
   room, with the search box focused and the current asset in view; the search
   finds every word typed anywhere in the path. Copy and Paste in it are the
   row's own (the right-click menu's, part 2); Clear goes back to the value's
   "none" ("None", "Its own", "Test pattern", "Soft dot"; a model always has a
   file, so its Clear is greyed out). A paste into a picker's row (its own Paste,
   the right-click menu's or a section's Paste All) only takes an asset of its
   kind, or nothing where it may be none, as Unreal checks a pasted asset's
   class: a `.png` into Model is the usual "Can't paste" toast. The pasted text
   is read as whichever row it came from (`Some("…")` from a texture's row,
   `"…"` from a sound's, `""` for none, or a plain path); the engine's checker
   texture pastes into any texture row. Use Selected takes the Content Browser's selection
   when it's of the right kind (otherwise the arrow is greyed out and says why);
   Browse to selects the asset there and shows the Content Browser (or its
   drawer). A picker fits its row: a long name ends in `…` (the Sound row ran
   past the panel, part 2's review). Screenshot flags `--properties-picker texture`
   (or `model`, `video`, `sky_picture`, `particle_picture`, `sound placed`...)
   opens a dropdown and `--hover X,Y` puts the mouse somewhere (tooltips). Where
   we differ or weren't sure: no **Edit** in the menu, and a double-click on the
   thumbnail opens nothing (we have no asset editors); our thumbnails are 48 px,
   not Unreal's 64, so the dropdown and the buttons beside it fill their height;
   Unreal's list can also be tiles and filtered by more than a search, ours is a
   list; Unreal's Copy puts the asset's path on the clipboard, ours the value as
   Details copies it (`Some("Textures/wall.png")`), though a plain path pastes
   in. TV > Camera names another object: an object picker, part 5.
5. [x] **Object pickers:** a dropdown of the level's objects and an eyedropper to
   click one in the viewport, for fields that name another object (TV > Camera, class
   fields), no typed names. Popups as real egui popups, open only while shown (item
   17 part 3's lesson: anything on the Foreground layer blocks the editor's keys).
   Unreal (an actor property's `SPropertyEditorAsset`): no thumbnail; a dropdown
   with the actor's name opening a menu, **Current Actor** (Copy, Paste, Clear)
   and **Browse** (a search box over the level's actors of the property's class),
   and beside it a **Use Selected** arrow, a **Browse** magnifying glass that
   selects the actor in the level, and the eyedropper, **Pick Actor from scene**
   (`FEdModeActorPicker`): the mouse says what's under it and whether it fits, a
   left click picks a fitting actor and ends the mode, Esc ends it.
   - [x] **5a, the picker, for TV > Camera** (`object_picker.rs`): a dropdown cut
     short to fit, its menu **CURRENT ACTOR** Copy / Paste / Clear (the row's own,
     as the asset pickers') and **BROWSE**, a search box (focused, every word
     anywhere in the name) over the level's objects of the kind with their Outliner
     icons and kind, "N items"; a missing name in orange. Beside it **Use Selected
     Actor from the Level** (another object of the kind selected too: select the
     camera, Ctrl+click the TV), **Select Actor in the Level** (selects the chosen
     object, so Details then shows it, as in Unreal without a locked Details) and
     the eyedropper, lit while on: the gizmo and box selection stop, the cursor is
     a crosshair and a hint by it says "Pick a Camera (Esc to cancel)", the name in
     green over a camera or "Sofa isn't a Camera" in orange; a left click in the
     viewport picks a camera (anything else ends it unchanged), a click on an
     Outliner row picks it the same way without selecting it, Esc ends it (and isn't
     Unselect All; every other shortcut, Ctrl+Z, Ctrl+S, W / E / R, Delete, works
     as ever), the eyedropper clicked again turns it off. It also ends by itself,
     in one place after the panels (`object_picker::end_eyedropper`), when its
     picker isn't drawn (Details closed or behind World Settings, the TV section
     folded or hidden by a search), when another object is selected, and on Play,
     so it's never left on unseen and a pick is never applied later. The pick is an edit like any other (undone with
     Ctrl+Z, copied to other selected TVs). A paste into the row takes only the
     name of such an object (or none): `Storage Camera`, `"Storage Camera"` or
     `Some("Storage Camera")`. Screenshot flags `--properties-picker tv_camera` (the
     dropdown) and `--properties-eyedropper tv_camera` (the eyedropper on; with
     `--hover X,Y` over the viewport, its hint). Also: an asset picker's paste is
     stored as the check read it, as its row keeps it (a typed `"Textures/x.png"`
     into a texture is stored without its quotes; `Some("Sounds/x.ogg")` into
     a sound is the path, not that text; `property_menu::only_paste_for_this_row`
     now gives what to store). Where we differ or weren't sure: the eyedropper's
     cursor is a crosshair (egui has no eyedropper cursor); the exact 5.8 tooltips
     of the arrow and the magnifying glass for an actor ("Use Selected Actor from
     the Level", "Select Actor in the Level" here) weren't checked; Unreal's
     Browse list is a small Scene Outliner with columns, ours a list with the kind
     on the right; an object is kept by its name, as the level file always has
     (since 5b a rename in the editor renames the TV's camera too; a name with no
     such object shows in orange). The eyedropper picks any object
     of the kind, as Unreal's, also a locked one (the Outliner's lock is about
     moving it) and in game view (G), where cameras' shapes aren't drawn.
   - [x] **5b, class fields that name another object** (session 72). Unreal: a
     `UPROPERTY(EditAnywhere) TObjectPtr<AActor>` (or `TObjectPtr<ADoor>`, which
     only takes doors; `TArray<TObjectPtr<AActor>>` for several) is shown with
     the actor picker above, its Browse list only the actors of that class, and
     game code gets the actor itself. Here: engine `FieldKind::Object` and
     `ActorClass::objects` (each such field with the class it takes, "" for
     any: `FObjectProperty::PropertyClass`); in Rust a field `ObjectRef` /
     `ObjectRef<Door>` (`get()` the object, `name()`), or `Vec<ObjectRef>`; in
     C++ a `nos::Entity` added with `f.add("door", &Keypad::door, "Door")`, or a
     `std::vector<nos::Entity>` (`NOS_OBJECT`, `NosField::object_class`,
     `NosValue::entity`, `NOS_API_VERSION` 24). As the user chose (option A),
     the level keeps the object's **name**, as before; when the actor is
     created (Play, or spawned) the engine finds the object of that name (and
     class), so game code has an object handle for every other function, or
     none, with a warning in the log, for a name the level hasn't got or an
     object of another class. Details shows such a field with 5a's picker
     (Browse lists only objects of its class, each with its class on the
     right, as Unreal's Type column; Use Selected and the eyedropper take only
     those); an array of them has a picker per element, each with its own
     eyedropper. Copied and pasted as TV > Camera (`Some("…")`, `None`); a
     paste takes only a fitting object's name. **Renames follow:** renaming an
     object in the Outliner or in Details' name box renames every name of it
     in the level (TV > Camera, class fields naming an object, also in
     arrays) in the same undo step (`references::rename_object` /
     `follow_rename`, from the engine's `LevelObjectData::object_names_mut`);
     left alone where another object still has the old name (which one was
     meant can't be told) or already has the new one (so they don't silently
     move onto it; they show orange). Two objects of one name at Play: the
     first is used, with a warning. A Rust array is an array of objects only
     if what it takes is written back as an `ObjectRef` (a `Vec` of structs
     with defaults or of maps stays "set in code"). Details' name box now counts on Enter or when it's
     left, as Unreal's (Esc, or an empty name, keeps the old one), so a rename
     follows once, not on every key. A name with no such object shows in
     orange. The Apartment's EventZone `target` and Keypad `door` (only a
     Door) are object fields now; the level file didn't change. Where we
     differ or weren't sure: a renamed object's name in a sequence (its own
     file, `assets/sequences/`) doesn't follow, nor a name in another level or
     a prefab (Unreal's references are to the actor itself, in its level);
     the class must be the object's own class (not one it's built on); a
     Rust field's class is `T`'s name, so two classes of one name in
     different modules can't be told apart. Not done here: fields naming an
     asset don't have a kind of their own yet (Unreal's
     `TSoftObjectPtr<USoundBase>`), so a text field with `sound` in its name is
     still a sound picker; left for part 8 (done in 8a: `.asset(AssetKind::Sound)`).
6. [x] **Colour picker** as Unreal's: wheel, HSV and RGB, hex, eyedropper, recent
   colours; a real popup as in part 5. Unreal (`SColorPicker`, opened by a colour
   property's swatch, `FColorStructCustomization`): a **Color Picker** window with
   the Themes bar on top (saved colours: drag the Old or New swatch onto it,
   double-click one to use it, drag one onto the bin to delete it; a menu of themes),
   a colour wheel (or spectrum) with two vertical bars beside it (saturation and
   value), the **Old** and **New** colours, the eyedropper (a pixel from anywhere on
   the screen), the channels as gradient spin boxes, **R G B A** and **H S V**,
   **Hex Linear** and **Hex sRGB** (`RRGGBBAA`), an **sRGB Preview** check box, and
   **OK** / **Cancel**; what's chosen shows at once, Cancel puts back the old colour,
   the whole pick is one transaction. Here (`colour_picker.rs`): every colour row of
   Details and World Settings is a swatch (the colour; an alpha on its right half
   over a checkerboard) that opens the **Colour Picker**: Material > Colour, Light >
   Colour, Sky > Above / Horizon / Below and its moon or sun's Colour, Clouds > Lit
   side / Dark side, Particles > First / Last colour (with A), World Settings >
   Ambient / Sun / Fog colour. Class fields have no colour kind yet and widgets have
   no colour setting, so there's no other colour row. The window: the bar of saved
   colours as Unreal's (kept per project in `.editor/ColourThemes.ron`, up to 32;
   not in screenshot runs), the wheel (hue round it, red on the right, saturation
   from the middle), Saturation and Value bars, Old and New (alpha over a
   checkerboard), the eyedropper button, R G B (A) left and H S V right as a
   gradient (clicked or dragged) and a number box (dragged, or typed with sums as
   in part 3; hue 0 to 360), Hex Linear and Hex sRGB (`RRGGBBAA`, a `#` and six
   digits also taken, on Enter or when left; Esc or anything else goes back), OK and
   Cancel. The row shows the colour being picked live, on every selected object.
   It isn't modal (session 73, the user's choice, as Unreal's opened from
   Details): a floating window over the docked panels (an egui `Area` on the
   windows' layer, so not counted by `menu::menus_open`), its title bar drags it.
   While it's open the editor goes on: the viewport's camera, clicks in the
   viewport, Outliner and Details, and the shortcuts (W / E / R, F, the Alt views,
   Delete, Ctrl+S...); `colour_picker::holds_keys` holds them only while a box is
   being typed in (its hex or number boxes, or any other). Esc is the picker's
   (Cancel) only while it has the focus (it has it when it opens and when clicked;
   a click elsewhere takes it away, as Unreal's window of its own) or the mouse,
   and no box is typed in; otherwise it's the editor's (Unselect All, which then
   ends the picker, or Stop). It ends in one
   place after the panels (`colour_picker::end_colour_picker`): OK and the
   window's X keep the colour; Cancel and Esc (Esc in a hex or number box only
   leaves the box; with the eyedropper on, it only turns it off) put back the
   colour of every selected object (or of World Settings) as it was when the
   picker opened, and only the colour: a move with the gizmo or another field
   changed meanwhile stays (`Restore` notes what the picker alone changed); and
   as Cancel when its row wasn't drawn (Details closed or behind World Settings,
   the section folded or searched away), when Details shows another object
   (another selected in the viewport or Outliner, or none: Unreal's picker
   closes when its Details view changes), and when Play starts or stops (or is
   about to), so it's never left open unseen nor applied later; another level
   opened ends it with nothing put back. Another colour row's swatch clicked
   keeps this one's colour (as OK) and opens its own the next frame, so each pick
   is an undo step of its own. Opened while playing, it edits what's playing (as
   Details does) and stays until Stop.
   Commands that end it first (`colour_picker::ends_before`, run once it has
   ended): **Ctrl+Z** (and Edit > Undo; Redo too, which is greyed out once the
   pick has changed the colour, as in Unreal that change would already have
   emptied the redo list) cancels the pick first,
   putting the old colour back, then undoes as usual (Undo is there for the pick
   even with nothing else to undo); **Ctrl+S** (and Save As) keeps the colour
   first, as OK, so the saved level has it and the pick is saved as an undo step
   of its own: in Unreal the colour shown while picking is already the object's
   (each change a transaction), and saving writes it; we close the picker where
   Unreal's would stay open, since ours makes the whole pick one step. Leaving
   the level by any way (New Level, File > Open Level, a level opened from the
   Content Browser, Exit, the window's X: whenever `EditorState::leaving` is
   set) keeps the colour too, as OK, before "Save the changes?" is asked, so a
   colour picked is never lost unasked.
   The history doesn't wait while it's open: it sees the picked colour as it was
   (`colour_picker::PickedNow`, `history::take_snapshot`), so an edit made
   meanwhile (a gizmo move, another field, a rename) is an undo step of its own,
   the colour one step on OK and none on Cancel. While it's open the picker owns
   its row's colour: a Paste or Reset to Default on that row is overwritten by
   the colour being picked, and Cancel puts back the colour from before the
   picker opened. The eyedropper: a click in the viewport takes that pixel of its
   picture (the game's screen, read with a screenshot of it); a click elsewhere, or
   Esc, turns it off; while it's on, a click anywhere is its own (an area over
   the panels and under the window takes it), so nothing is selected or clicked
   by it. Rows are told apart by their own ids (`light_colour`,
   `world_fog`...), not by where they're drawn. Screenshot flag `--properties-colour
   light_colour` opens a row's picker. Where we differ or weren't sure: values are
   kept as sRGB (as the level always has), so R G B and H S V are sRGB numbers where
   Unreal's `FLinearColor` shows linear ones (Hex Linear gives the linear colour),
   and no value goes past 1 (Unreal's HDR colours do); no **sRGB Preview** check box
   (our swatches already show sRGB) and no wheel / spectrum switch; one bar of saved
   colours, without Unreal's theme menu (New, Duplicate, Rename) or colour labels;
   our eyedropper reads only the viewport's picture (not the panels, nor other
   windows as Unreal's), and the colour comes on the click, not live as the mouse
   moves; the cursor is a crosshair (egui has no eyedropper cursor); the window is
   drawn inside the editor's window, not as a window of its own; the X keeping the
   colour (as OK), the picker not being modal and what Ctrl+S does while it's
   open are from memory of Unreal's `SColorPicker`, not checked in 5.8; Ctrl+Z
   cancelling the pick before undoing was decided in session 73 by the
   coordinator, not checked against Unreal or asked of the user (in Unreal each
   change while picking is undone on its own); the title says "Colour" as every name in
   this editor does.
7. [x] **Arrays** in classes: add, remove, reorder entries (engine: class fields as
   lists, as a `UPROPERTY` `TArray`). Unreal (`SPropertyEditorArray` and the rows
   of its elements): an array's row has an arrow to fold it, its name, **N Array
   elements** (always "elements", also for 1), **+** (add an element at the end)
   and a bin (remove all; no question asked, it's undoable); folded open, a row
   per element named **Index [ 0 ]**, **Index [ 1 ]**..., indented, with a drag
   handle on its left to move it (a line shows where it goes), its value, and a
   dropdown (an arrow) with **Insert**, **Delete**, **Duplicate**. Right-click
   menus as on any row; Copy on the array copies all of it. Split in two, as the
   second needs the engine and the C++ API:
   - [x] **7a, the array in Details, for Tags** (`array_field.rs`, editor; one
     engine change): Details > Tags is such an array (the chips and the "Add:"
     box are gone): **N Array elements**, **+** (an empty tag, shown as "None",
     at the end, unfolding it), the bin (greyed out when empty), the reset arrow
     when it isn't empty; each element **Index [ i ]** with its text box (counts
     on Enter or when left, Esc keeps the old tag; spaces and dots around it
     taken off, as `clean_tag`), its dropdown (**Insert** before it, **Delete**,
     **Duplicate** after it) and its handle (dragged over the rows, a blue line
     says where it goes; let go to move it, Esc to give up: egui's drag and drop,
     ended by egui wherever the mouse is; while it lasts the editor's keys wait,
     so that Esc isn't also Unselect All or Stop). Right-click on the array's row: Copy,
     Paste (`["Door","Pickup"]`, as the level file writes it), Copy Display Name,
     Reset to Default (no tags); on an element's: the same for one tag (Paste
     takes words; its default is empty). The array is one line of its section's
     Copy All / Paste All (`Tags=["Door"]`); elements aren't
     (`property_menu::row_with_id`, a row with its own id and out of its
     section's lines). An edit is undone with Ctrl+Z as any. With several
     selected: those with the same tags as the main one get its array as it is
     now (moved, duplicated, an empty one); others keep their own, losing the
     tags taken off and getting those added, as before. The dropdown is an egui
     popup (a click elsewhere or Esc closes it) and ends by itself in one place
     after the panels (`array_field::end_array_menus`) when its row isn't drawn,
     so it never comes back open. Engine: an object's tags are kept as the level
     has them (`level::set_tags`: each trimmed with the new `clean_tag`, empty
     and repeated ones kept, as Unreal's `Tags` array; an empty tag matches
     nothing); game code's `tags.add` (Unreal's `AddUnique`) and `tags.remove`
     (`Remove`) change only the tag they're given and leave the others as they
     are, empty and repeated ones too. The array's rows' ids include the object
     shown, so what's typed into one object's tag never lands on another's
     (Details' number boxes of part 3 don't yet: their ids come from where they're
     drawn; giving them the object's would also make each section's folding and
     each grid's measuring per object, so it's left).
     Screenshot flag `--properties-item-menu "tags,1"`. Where we differ or weren't
     sure: the tooltips of **+** and the bin are "Adds Element" / "Removes All
     Elements" as remembered of Unreal's `PropertyCustomizationHelpers`, and those
     of the Insert / Delete / Duplicate entries, weren't checked in 5.8; whether an array
     starts folded in 5.8 wasn't checked (open here); elements have no reset arrow
     of their own (Reset to Default is in their right-click menu); with several
     selected Unreal shows "Multiple Values" where the arrays differ, ours shows
     the main one's (as every row of Details). Class fields that are arrays use
     the same rows since 7b.
   - [x] **7b, class fields that are arrays** (engine, C++ API, editor): a class
     field may be a list of numbers, whole numbers, true / false or texts, as a
     `UPROPERTY` `TArray<float>` / `TArray<int32>` / `TArray<bool>` /
     `TArray<FString>`: `std::vector<float>`, `<int>`, `<bool>`,
     `<std::string>` in C++ (`f.add("lines", &Notice::lines)`; the field's kind
     is `NOS_ARRAY | NOS_TEXT`..., and `NosValue` carries an array as `count`
     values at `items`, `NOS_API_VERSION` 23), `Vec<f32>`, `Vec<i32>`,
     `Vec<bool>`, `Vec<String>` in Rust. The engine knows each array's element
     kind even where the default is empty (`ActorClass::arrays`, a new
     `FieldKind`, as Unreal's `FArrayProperty::Inner`: from the C++ field's kind,
     or for a Rust class by trying which element it takes, `[true]`, `["x"]`,
     `[0.5]`, `[1]` in turn). Finding a Rust array's kind by trial has known
     edge cases: a `Vec<ron::Value>` takes anything, so it's seen as true /
     false; a `Vec<char>` takes `"x"`, so it's seen as texts (a longer text in
     it then fails to load); a `HashSet<T>` or `BTreeSet<T>` is saved as a list,
     so it's shown as an array (its order and duplicates aren't kept).
     Replaced in 8b by the field's kind said by `#[derive(ClassFields)]` (only
     `Vec` of f32, i32, bool, String, ObjectRef are arrays now; the others
     are "set in code"). It saves it in the
     level as a list (`"lines": ["Tenants must not", ""]`), empty and repeated
     elements kept, and gives a C++ class each element in order (a value of the
     wrong kind is refused, as for any field). A list's texts are among the
     paths an asset rename corrects (`ActorData::texts_mut`). Details shows it
     with 7a's rows (`details::class_array`): **N Array elements**, **+**, bin,
     reset arrow, **Index [ i ]** with its handle and Insert / Delete / Duplicate,
     right-click Copy / Paste (`[0.5, 2.0]`, read as the field's kind: `[1.5]`
     into whole numbers is the "Can't paste" toast) / Reset to Default (the
     class's default) on the array and each element; each element a box of its
     kind: a number box (sums and drags as part 3, three decimals as a class's
     number), a whole number's, a check box, a text box (Enter or leaving it
     counts, Esc keeps) or, in a field with `sound` in its name, a sound picker
     (since 8a: a field whose class says it names an asset).
     Each element's widgets have the element's id (the object shown, the field,
     the index). The array's rows share the class's grid, so the names line
     up; its text boxes are as wide as a class's text field (130), not out to
     the panel's edge, so the other fields' reset arrows (the grid's third
     column) stay on the panel. Stored only where it differs from the class's
     default; an edit is undone with Ctrl+Z (`history`
     `a_class_array_edit_undoes_and_redoes`) and goes to every selected object
     of the class (the
     whole array, the others' other fields untouched). The array's id is
     `class.<field>`, apart from Details > Tags. The Apartment's `Notice` has
     its `lines` as an array (was `text` with `\n` in it): a row per line, an
     empty one for a gap. Screenshot flag `--properties-item-menu
     "class.lines,3"`. Where we differ: names are shown as the field's
     (`lines`, `signed by`), not Unreal's "Lines"; no arrays of vectors,
     colours or structs (those field kinds don't exist yet; arrays of object
     references came with 5b), and no fixed-size C arrays (Unreal's `int32
     X[4]`); with several selected Unreal shows "Multiple Values" where the
     arrays differ, ours the main one's.
8. [x] **Greyed-out fields and tooltips:** edit conditions and tooltips from the C++
   comments (engine: per-field metadata, as `UPROPERTY` `meta=(ToolTip, ClampMin,
   Units, EditCondition)`). The metadata should also say a field's kind where the
   engine now guesses it: a sound (or other asset) instead of `sound` in the
   name (see 5b), and a Rust array's element kind instead of finding it by
   trial (see 7b). In two parts:
   - [x] **8a, field metadata given in code** (engine, C API, C++, editor, the
     Apartment): what a class says about a field besides its value, as Unreal's
     `UPROPERTY(meta = (...))`: a tooltip (`ToolTip`), a unit (`Units`: metres,
     degrees, radians, seconds, kilograms, m/s, °/s, %, px), limits
     (`ClampMin`, `ClampMax`), an edit condition on another bool field
     (`EditCondition`, `"!name"` for off, and `EditConditionHides`) and an
     asset kind for a text or an array of texts naming a file (Unreal's
     `TSoftObjectPtr<USoundBase>`: Sound, Texture, Video, Model). Engine
     (`actor/field_info.rs`): `FieldInfo` with chained setters, `Unit`,
     `AssetKind`; Rust classes give it in `Actor::fields(f: &mut Fields)`
     (`f.field("range").units(Unit::Metres).clamp_min(0.0)`), C++ ones from
     `f.add(...)`, which now gives a `nos::FieldInfo&` (`f.add("range",
     &Lamp::range).tooltip("...").units(nos::Unit::Metres)`; the members are
     kept in a `std::deque`, so the reference stays valid); `NosField` gains
     `tooltip`, `units`, `asset`, `flags`, `clamp_min`, `clamp_max`,
     `edit_condition` (`NOS_UNIT_*`, `NOS_ASSET_*`, `NOS_FIELD_*`,
     `NOS_API_VERSION` 25; its layout checked against C++'s `offsetof` in a
     test). `ActorClass::info` / `info(name)` and `can_edit(name, data)`
     (Unreal's `CanEditChange` from the `EditCondition`, read from the
     object's fields or the class's defaults). What can't mean anything (a
     unit on a text, an edit condition that isn't a bool field, a name that
     isn't a field) is warned about when the class is registered. Details:
     the tooltip over the field's name (greyed out too, as Unreal's), the
     unit after each number (an array's too), the limits on what's dragged,
     typed or pasted (a value outside them already in the level stays until
     it's edited: `clamp_existing_to_range(false)`, as Unreal's `ClampMin`
     only stops an edit; Reset to Default puts back the class's default),
     an asset picker of the field's kind for a text or each text of an array,
     and a field whose edit condition isn't met greyed out (name, value,
     array rows; can be copied, not edited, pasted into or reset; an array
     can still be unfolded) or, with `edit_condition_hides`, not shown. The
     rule "a text field with `sound` in its name is a sound picker" is gone:
     a text field is a text box unless its class says it names an asset. The
     Apartment: every field of its classes has a tooltip; its sound fields
     are `AssetKind::Sound`; numbers have units and limits (Door angle
     0-180°, speeds in m/s, sizes in px, the flashlight's colour 0-1...);
     `ScreenOptions`' `start_rebinding` (only used when the menu starts open)
     hidden unless `start_open`. No Apartment field is greyed out: none of them
     truly depends on a bool (`PlayerCharacter`'s `arm_length` is used whenever
     V switches view, whatever `third_person` says about the start; it had a
     condition in the first draft, dropped after review). Paste keeps numbers
     within the limits on an array and each element too, and **+** / Insert
     add a value within them; a whole number's limits are rounded inwards (a
     least of 0.5 lets 1 through, not 0). With several objects selected, the
     edit condition is checked on the main object only (Unreal's behaviour
     with mixed values wasn't checked). The Apartment has no greyed-out field
     now; the greyed path is covered by the editor's tests and shares its
     code with the hidden one (`ScreenOptions`). Limits that can't be (a most
     below the least, or not a number) are warned about and left out when the
     class is registered, and `FieldInfo::range` is always one `f64::clamp`
     takes, so they can't crash Details (second review). Where we
     differ or weren't sure: the tooltips were written in `.tooltip(...)`
     (read from the `///` comments since 8b); no `UIMin` /
     `UIMax` (a drag's range apart from the limits), (`DisplayName` came in 8b),
     `Category` or an `EditCondition` that's an expression (`a && b`, `x >
     2`), only one bool field or its opposite; a greyed-out field's reset arrow
     isn't drawn (what Unreal 5.8 does there wasn't checked); the unit list is metric and
     short (no cm, ft, lumens...); Unreal 5.8's exact look of a property
     tooltip (it may add the property's name) wasn't checked. A class's text
     box is only as wide as the column's other widgets (seen in
     ScreenOptions, which has no wide widget; was so before 8a, not fixed).
   - [x] **8b, metadata from the code itself** (two new engine crates, C API,
     C++, editor, the Apartment): tooltips read from the `///` comment above a
     field, as Unreal's header tool reads the comment above a `UPROPERTY`, a
     Rust field's kind said by a derive instead of found by trial, and names
     shown as Unreal shows them. **C++:** `crates/nos_header_tool` (no
     dependencies; Unreal's UnrealHeaderTool, named in our style), which a
     game's `build.rs` runs with its headers' paths (`headers_in("src")`,
     `write_field_comments(&headers, OUT_DIR)`): it reads `///` lines above a
     field (lines in a row joined with spaces, an empty `///` line a line
     break), `/** */` blocks and `///<` after a field, in classes, nested
     classes and namespaces, fields declared together sharing the comment, and
     `f.add("name", &Class::member)` in the header so a field named otherwise
     than its member still gets its comment; it skips comments above
     functions, types, `static` / `using` lines, preprocessor lines, strings
     (raw too) and character literals; it writes `nos_field_comments.h`
     (texts as octal escapes outside printable ASCII, so MSVC reads them
     alike), whose `static nos::game_field_comments(int)` `NOS_CLASS` takes
     instead of `actor.hpp`'s `game_field_comments(long)` (none) where the
     game's `Game.cpp` includes it; `Class<T>::c_fields` gives each field
     without a `.tooltip(...)` its comment (matched by class, with its
     namespaces, and field name), so an explicit tooltip still wins. No C API
     change for that. **Rust:** `crates/nos_derive`, `#[derive(ClassFields)]`
     (syn / quote), which every `Actor` now needs (a supertrait; without it
     the compiler says "`X` doesn't say what its fields are", via
     `#[diagnostic::on_unimplemented]`): each saved field's name (serde's
     `rename` followed, `skip` / `skip_serializing` left out; `flatten`,
     `rename_all`, tuple structs and enums are compile errors saying so), its
     `///` comment (the tooltip unless `fields` gives one) and its type through
     the engine's `FieldValue` trait (`f32`, `i32`, `bool`, `String`,
     `ObjectRef<T>` with `T`'s name, a `Vec` of them; any other type is "set
     in code" as before, by autoref specialisation, no error). The trial of
     7b (`array_kinds`) and 5b's object-ref probe are gone; `ObjectRef` now
     saves as its name (`$class` gone). **Display names:** Details shows a
     class field's name as Unreal's `FName::NameToDisplayString` does
     (`signed_by` and `SignedBy` are "Signed By", a bool `bLocked` is
     "Locked", `max_hp` "Max Hp"; split at `_`, a small letter before a
     capital and a letter before a digit), or as the class says
     (`FieldInfo::display_name`, Unreal's `DisplayName`: `.display_name("...")`
     in Rust and C++, `NosField::display_name`, `NOS_API_VERSION` 25 -> 26,
     the layout test extended); its rows, array rows and Copy Display Name use
     it; levels, edit conditions and game code keep the saved name.
     `ActorClass::display_name(field)`, `actor::display_name(name, is_bool)`.
     The Apartment: its headers' `///` comments are its tooltips (no
     `.tooltip(...)` left; a comment per field where one covered several),
     the Door's `hinge` is shown "Hinge Offset". Where we differ or
     weren't sure: Unreal 5.8's exact split rules (an acronym before a word,
     `HTTPServer`, stays one word here; digits after a letter start a word)
     weren't checked; Unreal keeps the comment's line breaks, ours joins lines
     with spaces; the header tool reads text without a preprocessor (a field
     from a macro or inside `#if` isn't seen; a base class's field gets no
     comment; `fields` written in a `.cpp` only finds fields named as their
     members). No `DisplayName` from the derive (it's in `fields`).
9. [x] **"Show only modified"** filter and **favourites**. First skipped by rule
   15 as extras (session 76); built now because the user asked for them
   (2026-12-15), which overrides rule 15's "extras later" for these two. In two
   parts:
   - 9a. [x] **Show Only Modified Properties.** Unreal: a settings button (a gear,
     `Icons.Settings`) at the right of the Details search box opens a dropdown of
     check boxes (View Options); with Show Only Modified Properties on ("Displays
     only properties which have been changed from their default") only rows that
     differ from their default show, and a category only where one of its rows
     does. Here: the same gear and check box (the dropdown's other entries are a
     line under "Later"), a row shown where its reset arrow is (rows without a
     default, a shape's kind or a model's file, count as set), a section run
     unseen first to know whether a row of it shows, rows of class fields and
     arrays (Tags, class arrays) too; a section without rows (Animation's Play
     and Bake buttons) always shows; a row being dragged, typed or colour-picked
     through its default stays until that ends (or the Colour Picker is closed);
     a panel with nothing shown says "No setting differs from its default". Where we differ or weren't sure: kept per
     user with the favourites (9b); hints and buttons that aren't rows (a
     section's notes, presets) stay under a shown title; Copy All / Paste All
     only take the rows shown (what Unreal does there wasn't checked); the
     button's tooltip "View Options" is the name Unreal's code gives it, not
     checked in 5.8 itself. `details_view.rs`; `--properties-only-changed`,
     `--properties-settings` for screenshots.
   - 9b. [x] **Favourites.** Unreal (its Details page: "click the star icon
     next to a property", "listed under the Favorites section of the panel";
     its row menu's Add to Favorites / Remove from Favorites): here a star left
     of each row's name (gold on a favourite, dim while the row is hovered)
     and the two menu entries; a Favorites section at the top with those rows
     (still in their own sections too), shown only when one of them is there,
     the search and Show Only Modified Properties applying to it, its title's
     Copy All / Paste All over its rows; no section notes, presets or buttons
     in it. Kept per user with Show Only Modified Properties in
     `.editor/DetailsView.ron`, never in the level, by section and row name
     (a class's fields by their class: `Actor class > Door`), so a favourite
     shows on every object with that row. Built by running every section again
     with only its favourite rows (`details_view` favourites pass); a colour
     swatch or array there takes its own id. Where we differ or weren't sure:
     Unreal 5.8 has favourites behind Editor Preferences > Experimental > Enable
     Details Panel Favorites, here always on; Unreal keeps them per class (a
     StaticMeshActor's Location isn't a PointLight's), here a built-in
     section's are shared by every object with that section; kept by the name
     shown, so a renamed row (or a class field's new `display_name`) loses its
     favourite; two rows of one name in one section (none now) would be one
     favourite; two favourites of one name from different sections (a
     light's Colour and a material's Colour) are two lines of that name in
     the Favorites title's Copy All, filled in that order by Paste All; whether 5.8 still shows the star when not hovered, and where
     its menu puts the entries, wasn't checked in 5.8 itself.
     `details_view.rs`, `property_menu.rs`; `--properties-pin
     "Transform/Location,Actor class > Door/Locked"` for screenshots.
- [x] Sections, name, sound picker, fields of game classes
- [x] Material: texture, tint, tiling, glow
- [x] Reset any value to its default
- [x] Search
- [x] Several objects at once
- [x] Unreal's Transform section: Location, Rotation, Scale with a lock for keeping
      the scale's proportions, each with a reset arrow; Mobility (Static, Movable)
      (roadmap item 19 part 1)
- [x] Right-click on any value: Copy, Paste, Reset; on a section: copy all of it
      (roadmap item 19 part 2)
- [x] Drag on a field's name to change it (as Unreal's sliders); sums typed into
      number fields (`2*1.5`); units shown (m, °, kg, s) (roadmap item 19 part 3)
- [x] Asset pickers as Unreal's: a thumbnail, a dropdown with search, "Use selected
      asset from Content Browser" and "Browse to" buttons (roadmap item 19 part 4)
- [x] Object pickers for fields that name another object: a dropdown of the level's
      objects and an eyedropper to click one in the viewport (no typed names)
      (roadmap item 19 part 5: 5a TV > Camera; 5b class fields, renames followed)
- [x] Colour picker as Unreal's: wheel, HSV and RGB, hex, eyedropper, recent colours
      (roadmap item 19 part 6)
- [x] Lists in classes (arrays): add, remove, reorder entries (roadmap item 19
      part 7: 7a Tags, 7b class fields)
- [x] Fields greyed out when they don't apply (Unreal's edit conditions), tooltips
      from the C++ comments (roadmap item 19 part 8: 8a, metadata given in
      code: tooltips, units, limits, edit conditions, asset kinds; 8b, tooltips
      read from the `///` comments by the header tool and `#[derive(ClassFields)]`,
      Rust field kinds by that derive, names shown as Unreal's)
- [x] Show Only Modified Properties and favourites (roadmap item 19 part 9, at
      the user's request: 9a, Show Only Modified Properties; 9b, favourites,
      both kept per user)
- [ ] Remember which sections are folded
- [ ] A component list at the top, as Unreal's, once objects have components
      ([Object settings](OBJECTS.md) 6)
- [x] Collision Volume section (Next up 15): Shape (None, Box, Sphere, Capsule, a
      dropdown with radio buttons), Box Extent / Sphere Radius / Capsule Half Height
      and Radius, Location, Collision Presets (`OverlapAll`, `OverlapOnlyPawn`) and
      Only Tag (ours). Unreal adds a Box Collision with **+ Add** and shows its
      settings when the component is selected; until objects have components
      ([Object settings](OBJECTS.md) 6) we differ: one volume per object, in its
      own section. Volumes are drawn pink (Unreal's shape colour) while editing
      (Show > Volumes and zones) and in the Collision view mode, also while playing
- [ ] Property Matrix: several objects' settings side by side in a table
- [x] A Camera's **Post Process** section with **Post Process Materials**
      (Unreal: Post Process > Rendering Features > Post Process Materials, an
      array of weighted blendables): per element its weight and a shader
      picker (the Shader asset kind, `.wgsl`), saved in the level and shown in
      the editor (on the TVs showing it) and while playing ([Widgets](UI.md) 5,
      item 20 part 2). Where we differ: Unreal edits a material's parameters in
      a Material Instance asset; ours has no such asset, so each element's
      shader settings are rows under it, named and with tooltips from the
      shader's `Settings` struct (`///`), only those changed from the shader's
      default saved. Vector settings wait for item 20 part 5.
- [x] A **Post Process Volume**'s Details (item 20 part 3): its Post Process
      Materials as a Camera's, **Post Process Volume Settings** (Priority, Blend
      Radius in m, Blend Weight, Enabled, Infinite Extent (Unbound)) and
      **Brush Settings** (where Unreal has the brush's shape and X, Y, Z: one
      Size row, as our box has no other shape). Added from Add > Effects (Unreal's
      Place Actors: Visual Effects), its box drawn always (Show > Volumes and zones).
      Where we differ: the viewport's lines (boxes, the move arrows) are drawn
      in the picture, so a volume's effects run over them too; Unreal draws
      its editor lines after post-processing

## 5. World Settings
What there is: ambient light, sun colour and direction, fog, colour levels and
dither, in the World Settings tab beside Details. (Its screen widgets went
with widget files, roadmap item 16 part 5: game code makes them.)
- [x] Its own tab beside Details (**Window > World Settings**), as Unreal's
- [x] Game Mode section: which class is the player, which runs the HUD and the rules
      of this level (game code, rule 13), a default per project in Project Settings
      (item 38 part 2b: Level Settings > Game, Rules / Player / HUD class; Project
      Settings > Levels > Default Classes)
- [x] World section: gravity, Kill Z (below which things are destroyed or the player
      dies), time dilation (item 38 part 2a: Gravity, Kill height, Time scale)
- [ ] Lighting section: settings of the bake (bounces, quality, shadow softness)
- [x] The sun, sky light, fog and look move into objects placed in the level, as
      Unreal 5's Directional Light, Sky Light, Exponential Height Fog and Post Process
      Volume ([World building](WORLD.md) 2 and 7); World Settings keeps the level-wide rules
      (item 38 part 1: the sun, ambient light and fog are objects; part 3: the picture,
      volumetric fog, colour levels and dither in Effect Volumes set to Everywhere; Level
      Settings keeps Game, World, the Lighting method and wind)
- [ ] An Environment Light Mixer window: the sun, sky and fog of the level together

## 6. Content Browser
What there is: pictures of models, prefabs and textures, waveforms of sounds, a
folder tree, path, search, kinds to show, picture size, dragging into the level, new
files showing up when the window comes back, New folder.
- [x] Pictures of models, prefabs and textures; waveform and length of sounds
- [x] Folder tree, path on top, search, only one kind, size of the pictures
- [x] Drag into the level, onto the surface under the mouse
- [x] New files show up when you come back to the window
- [x] **Delete** (Delete key and right-click) with Unreal's check: if a level,
      prefab or class field uses it, a window lists where, with "Force delete" and
      "Replace references" (choose another asset in its place)
- [x] Rename (F2), duplicate (Ctrl+D), move by dragging onto a folder; the levels
      and prefabs using it are updated
- [x] Right-click menu as Unreal's: Edit, Rename, Duplicate, Delete, Show in
      Explorer, Copy path, Reference Viewer, Size Map; on folders: New folder,
      Import here, Delete, Show in Explorer (Reference Viewer and Size Map are greyed
      out until their own items below)
- [x] Import: the Import button, dropping files on the window, Reimport (item 36 part 1)
- [ ] Undo for all of the above, where files allow it
- [ ] Filters as Unreal's (by kind, recently opened, unused), favourites, collections
- [ ] View options: tiles, list, columns (size, triangles, picture size, length)
- [ ] Tooltip with the asset's facts: file size, triangles, picture size, sound length
- [ ] Reference Viewer: what uses this asset and what it uses, as a graph
- [ ] Size Map (Alt+Shift+M): how much memory and disk an asset takes with all it
      uses, as boxes sized by bytes that you can click into; memory or disk size
- [ ] Several Content Browsers open at once; the Content Drawer docks as a tab
- [ ] Pictures kept on disk, so big folders show at once

## 7. Assets from Blender and asset editors
Assets come finished from Blender and other tools (see "Left to Blender").
- [x] Import settings per file, saved next to it (`.import.ron`): models (scale,
      up axis, collision made how), textures (blocky or smooth, mip levels, largest
      size, colours or data), sounds (unpacked as they load or as they play) (item 36
      part 1; merging parts is under "Later", whether a sound repeats is each object's)
- [x] Reimport by itself when a file changes on disk; models, textures and sounds
      update in the open level (item 36 part 1)
- [x] Model window (Unreal's Static Mesh Editor): turn around the model, see its
      collision, triangles, materials of each part, sockets to attach things to (the
      Model tab: item 36 part 2a)
- [x] Texture window: the picture at full size, its settings, how much memory it takes (the
      Texture tab: item 36 part 3a)
- [ ] Sound window: play, loop points, volume, its group
- [x] Animation window: the clips in a model, play them, events on frames (the Model tab:
      item 36 part 2b)
- [ ] Materials as their own files ([Object settings](OBJECTS.md) 3), opened in a
      Material window with a preview ball

### Roadmap item 36 in parts (planned 2026-12-20)
Unreal: import settings, Reimport and Auto Reimport, the Static Mesh, Texture, Sound and
Animation editors. Here the file itself is the asset (no `.uasset` made of it), so its
settings are in a small file beside it. "Materials as their own files" isn't part of this
item: it's [Object settings](OBJECTS.md) 3, and no part below needs it.
- [x] **Part 1: import settings, Import and Reimport.** The engine reads
      `<file>.import.ron` (only what differs; no file: as before) wherever it reads the
      file, so levels, game code, widgets, TVs, pictures and the bake agree
      (`crates/nos_engine/src/import`). Models: scale, up axis, what they're solid as,
      how the textures inside look; textures: blocky or smooth, mipmaps, largest side,
      colours or data; sounds: unpacked as they load or as they play. What wins: the
      object's own setting, then the file's, then the project's. The **Import Settings**
      tab beside Properties, changes counting at once, with its own undo. **Import** in
      Assets and files dropped on the window, with a question where a name is taken;
      **Reimport**, from where a file was imported if it's still there (kept per person
      in `.editor/`). Changed files are read again by themselves, however another
      program writes them: textures and sounds also while playing, a model in the level
      after Stop; a broken or deleted file leaves the one from before
- [x] **Part 2a: the model window and points.** The **Model** tab beside the Viewport,
      several models open at once: turned, moved and zoomed with the mouse, lit as a level
      lights it, with the floor, what's solid, bounds, triangles, bones and points shown or
      hidden; the import settings with the same undo as their own tab; parts, materials,
      textures, sizes and clips listed, a part chosen in the list or the picture. Points to
      attach things to, added there on a part or a bone, named, placed by the gizmo or
      numbers, with a model tried on them, kept in `<file>.import.ron` and used by
      `attach_to`, `attach_points` and `attach_point` as the file's own (an added one wins
      where names meet). Changed points count at once, also while playing; one whose bone is
      gone is kept and said
- [x] **Part 2b: the animation window.** In the Model tab: clips chosen, played forwards and
      backwards, stepped, scrubbed on a timeline, with speed and loop; bones, points, what's
      solid and what's tried on follow. Events on their frames, kept in the same settings file
      by the clip's name and the seconds; those of a clip that's gone or shorter kept, said
      and moved. In the game told through `on_event(name, from)`, the C API unchanged:
      - `from` is the object whose clip it is, so a class's own model's come from itself and
        can't be taken for the level's, which come from another object
      - told: the model's object, or the nearest it's a part of that has a class (a prefab of
        several), but not what it's attached to in play
      - of two clips that blend, only those of the one that comes in (Unreal's by weight:
        one knob more, no use yet)
      - a sequence, a widget's model and a jump in a clip tell none
      - Footsteps don't use them: the Apartment's characters have no clips to put them on, and
        steps go by the way walked and the floor's surface, at any speed. Once a character
        with a walk clip is in the game, its own class can play the step on an event
      - In the Apartment: a clock on the living room's wall, heard on its pendulum's frames,
        and the tape held by a point "Grip" at its middle
- [x] **Part 3a: the texture window.** The **Texture** tab beside the Viewport, several open,
      opened by a double click in Assets: the picture as the engine prepared it with its
      settings, fit or at its own size (1:1), zoomed by the wheel to the pixel, always blocky,
      moved by a drag; its mipmaps one by one; red, green, blue and opacity, one alone in grey;
      what's see-through on squares. The same settings rows and undo as part 1's tab, the
      picture following once the file is read again; its size as imported and as used,
      mipmaps, memory on the graphics card, file, kind; what uses it. Its picture is made on
      another thread: a 4096 one costs one frame of about 33 ms to show another copy, 14 ms
      otherwise, nothing while hidden (the engine's own preparing of a 4096 file holds a frame
      longer, under Later). Keys, focus and undo as the Model tab's
- [x] **Part 3b: the sound window**, in two (too big for one review: the engine's loop
      region and the tab are each a part of their own):
      - [x] **3b-1: loop regions, in the engine.** A loop region (start and end, in seconds)
        kept in the sound's `<file>.import.ron` (`SoundImport::loop_region`, `LoopRegion`), as
        Unreal's Sound Wave loop region and Godot's Loop Begin / End. Wherever a sound loops
        on its own (Looping, without a pause between repeats: placed sounds, game code's
        `play_with`), it's played once to the region's end, then the region over and over, to
        the sample (kira's loop region, in the mixer, decoded or streamed); the voice's place
        goes round it the same way, so one that comes back within earshot or whose file is
        read again goes on at the same place in it. Played once, or repeating with a pause
        (each repeat a new start), it's heard whole; without a region, all as before. A
        region past the sound's end ends at its end; one that starts at or after it is left
        out (said in the log), as is one whose ends fall on one sample at the file's rate (a
        loop that would never end); one that ends before it starts can't be read. Game code needs
        nothing new: the loop comes with the file (the C API stays 55). Set by numbers in the
        Import Settings tab (Loop Region, Loop Start, Loop End), with its undo; turned on only
        once the sound's length is known; a region from the file outside the boxes' ranges is
        shown as it is and never rewritten by looking at it. In the Apartment: the neon buzz,
        whose quieter start and fading end came round every 0.94 s, loops its steady middle
        (0.217 to 0.886 s, at matching crossings), for the neon sign and the kitchen's ceiling
        tube and the prefabs that use it
      - [x] **3b-2: the Sound tab.** In the Viewport's stack as the Texture tab, opened by a
        double click or Open in Assets: its wave drawn per channel (made on another thread,
        so a 10-minute sound doesn't hold the editor up: measured), fitted, zoomed and moved
        in time; played and stopped from any place clicked or scrubbed, with a marker that
        moves, looping round the region or once, through the editor's own output (never
        heard in tests and hidden runs, stopped when the tab closes, is hidden or Play
        starts, never while playing); the loop region dragged on the wave; length,
        channels, rate, size on disk and in memory as it's unpacked; the same settings rows
        and undo; Used By; keys, focus and Edit's level commands as the Texture tab's. Needs
        from the engine, for tools: its wave per channel at any zoom, its channels and rate
        (read from its file's header), a voice started at a time (Unreal's
        `UAudioComponent::Play(StartTime)`, for game code too if a game needs it) and where
        a voice is. Done: `sound::wave` (`SoundHeader`: channels, rate and length from the
        header, memory as unpacked; `SoundWave`: made once on another thread, then any part's
        lowest and highest sample per channel, quick at any zoom to the sample),
        `sound::play_from` and `Voice::time`, for tools (game code: under Later). The loop
        region's band under the numbers: its ends dragged there or on the wave, its middle
        moves it, a new one dragged where it has none, one undo step each. A click or drag puts
        the marker there; while it plays, the marker is played from once let go of. Import
        Settings reads a sound's length from its header too. Measured on a 10-minute stereo
        file at 48 kHz: the frame that opens it 35 ms, the others while its wave is made 13 ms
        (21 ms at most), as before it was opened

## 8. Prefabs
Unreal's Blueprints are code and objects together; here code is C++ (rule 11) and a
prefab is the objects with all their settings and classes.
- [x] Save one object or a folder as an asset; place it again
- [x] Assets made from the Apartment: walls, floors, doors, lights, sounds
- [ ] Changing a prefab changes the placed ones, except what you changed yourself
      (shown in bold, as Unreal's overrides), with "Revert to prefab"
- [ ] Open a prefab on its own to edit it, in its own viewport
- [ ] Prefabs in prefabs
- [ ] Events inside a prefab find their target in the same prefab

## 9. Play In Editor
What there is: Play and Stop; the level goes back as it was on Stop.
- [x] Play options dropdown as Unreal's: Selected Viewport and Standalone Game (item 34
      part 6b: In Viewport, In Its Own Program), New Editor Window (item 34 part 7:
      In a New Window). Simulate is a button in the top bar's middle, beside Play, not a line
      here (done, item 34 part 4)
- [x] Pause and step one frame (item 34 part 2)
- [x] Eject (F8) to fly around freely while playing and
      select things, F8 again to go back to the player (item 34 part 3: Detach)
- [x] Play From Here (right-click in the viewport): the player starts where you clicked
      (item 34 part 6a: Start Here)
- [x] Keep a change made while playing (Unreal's "Keep Simulation Changes", K;
      item 34 part 5a: Keep Changes)
- [x] Move what's playing with the gizmo and in Properties (item 34 part 5b)
- [x] Esc stops, Alt+P plays, as Unreal's (item 17 part 4: the toolbar's Play and
      Stop, from the command table)
- [x] The editor's keys in Play come before the game's, as Unreal's PIE (item 18
      part 5): Esc stops Play and the game never sees it (Unreal keeps Esc for
      Stop in PIE; a game's own Esc works in the game built on its own); Shift+F1
      frees the mouse without changing the game's input mode, and a click in the
      viewport takes it back (Unreal: "Shift+F1 for Mouse Cursor"); while the
      mouse is free, a click on the editor's panels is the editor's, not the
      game's. Where it differs: Unreal shows "Click for Mouse Control" and
      "Shift+F1 for Mouse Cursor" in the viewport as Play starts; ours is in
      Help, controls only. The click in the viewport that takes the mouse back
      is passed on to the game too (a game binding the left button sees it).
      Unverified: what UE 5.8 does with that click by default (Project Settings,
      Input, Default Viewport Mouse Capture Mode: "Capture Permanently
      Including Initial Mouse Down" passes it on, "Capture Permanently" doesn't;
      which one a new 5.8 project has wasn't checked)
- [x] A cursor game code hides (`input.set_mouse_cursor_visible(false)`) hides
      only over the viewport, as Unreal's PIE does (item 34 part 3); in
      `InputMode::Game` the taken mouse can't leave the viewport
- [x] Live changes: Details edits while playing show at once, and go on Stop (item
      34 part 5a; what doesn't show until the next Play is listed there)

### Roadmap item 34 in parts (planned 2026-12-19)
Unreal: Play In Editor and Simulate In Editor. Our names: Play, **Simulate**,
**Pause**, **Step**, **Detach** (Eject), Stop. The middle of the top bar is
Play / Simulate / Stop, with Pause, Step and Detach there only while playing.
- [x] **Part 1: the game's pause, in the engine.** `world.set_paused`,
      `is_paused`, and a class's `ticks_when_paused`, Rust and C++
      (`UGameplayStatics::SetGamePaused`, `bTickEvenWhenPaused`): the game's
      time, physics, characters, sounds, videos, `on_tick`, timers and routines
      wait; widgets and events go on (`crates/nos_engine/src/pause.rs`). Then
      the Apartment: its options menu (Tab) pauses the game
- [x] **Part 2: Pause and Step in the editor.** Pause / Resume (the Pause key)
      and Step (one frame) on the top bar, in Edit > Play and Preferences >
      Shortcuts, by `nos_engine::pause::set_held` and `step_frame`
      (`bDebugPauseExecution`): a second reason beside the game's own pause, of
      which the game isn't told, with nothing of the game running. The mouse is
      the editor's meanwhile; a sign in the viewport says who paused it
      (`crates/editor/src/play_pause.rs`). Where it differs: a step is one of
      the editor's frames, so at a high frame rate physics (64 steps a second)
      doesn't move in each. Also: the animations of widgets in the world stand
      still in the game's own pause; Tab while playing no longer gives the
      panels the keyboard
- [x] **Part 3: Detach (F8)**, and Back to Player in its place. The editor's
      fly camera while the game goes on (or is paused), with the editor's views,
      shapes and picking; the player does nothing; F8 again gives them the view,
      mouse and keys as the game last asked (`crates/editor/src/detach.rs`,
      `nos_engine::detached_view`). Seen and heard from the editor's camera, so
      without the game's own camera effects and its widgets on the screen; a text
      box of the game loses the keyboard. Properties edits while playing show at
      once and go on Stop (Level Settings' too), a model's file can't change, and
      there's no Delete, Duplicate or Undo. The cursor
      the game hides hides only over the viewport (the line above)
- [x] **Part 4: Simulate (Alt+S).** Physics and classes run, no player is
      controlled, the editor's camera stays, in its own view: Play, detached
      from the start, before the game's first frame (`detach::play`). On the top
      bar beside Play, in Edit > Play and Preferences > Shortcuts; a sign in the
      viewport. F8 then says **Control Player** (Possess) and goes into the
      player; from there it's as Play: Detach, Back to Player. Stop leaves the
      editor's camera where it was flown while simulating, as Unreal's; a Detach
      later in the same play doesn't move it. Where it differs: in Unreal no
      player is made; ours is an object of the level, so it's there and stands,
      is seen by the game's classes and sets off what it stands in
- [x] **Part 5: changes while playing**, in two:
  - [x] **5a: Keep Changes (K)**, and what Properties says of changes while
        playing. The selected objects, as they are now, are in the level after
        Stop: one undo step, "Keep Changes", the level unsaved, its baked light
        baked again if one of them has any (also on undo). In Edit > Play, the
        Scene list's right-click menu while playing, and Preferences > Shortcuts;
        a toast says what's kept and why something isn't. K is the editor's while
        the view is detached (Simulate too) or the editor holds the game, else the
        game's. Nothing of the level changes before Stop, and saving stays refused
        (`crates/editor/src/keep.rs`)
  - [x] **5b: moving things while detached or simulating**: the move, rotate and
        scale tools (W / E / R) on what's selected, with the same snapping, World /
        Local and middle as while editing, also while paused by the editor or the
        game; not while the player has the mouse. The same for Location, Rotation
        and Scale in Properties. All of it goes on Stop, unless kept (K). Delete,
        Duplicate and assets dropped in stay refused (`crates/editor/src/live_move.rs`;
        in the engine `teleport.rs`: `transform.teleport` for game code too, and the
        hold, which only tools have)

  What moving does while playing (Unreal's from memory, not checked in 5.8):
  - What physics moves is held from the press until the button is up: no gravity, no
    push moves it, but it pushes what it's moved into. Then it goes on from there
    **at rest**: the speed and spin it had are gone, and it isn't thrown by the drag.
    What sleeps wakes, also what rested on it, or sleeps where it's put
  - What isn't simulated: its solid shape follows during the drag
  - The player and the game's other characters: put there, upright, looking the way
    they're turned, lifted out of what they're put into (up to 2 m) as where play
    starts; held, they don't walk or fall
  - Attached to another object: moved from what it's attached to, and stays attached
  - Moved by the game or the Timeline every tick: the game goes on, so a place it sets
    wins over the drag, and steps it takes add to it
  - Animated: the object moves, its animation goes on
  - Several selected: all held, moved and turned about their shared middle
  - Another size: the solid shape of what physics moves follows once let go of
  - Hangs until touched (Physics): hangs where it was put
  - Stop, F8 back to the player, another tool or selection, the object destroyed, or
    another program getting the keys (Alt+Tab; this while editing too, as one undo step)
    ends the drag; the mouse, still down, moves nothing more. Pause and Step don't.
    K during a drag keeps where it is then; the drag goes on and the rest of it goes

  What's kept, beside Unreal's (Unreal's from memory, not checked in 5.8):
  - The object's place and everything Properties shows of it, whoever changed it:
    physics, the game's code (a light it dimmed, a tag it added) or a person. Unreal
    likewise copies the playing actor's properties onto the level's
  - Never what only runs: speeds, timers, animations, a light switched off, and the
    class's own values as they change while playing. Unreal keeps a class's changed
    `UPROPERTY`s; ours keeps only its settings as Properties shows them
  - Attached by the game: its place in the world (the level has no attached objects)
  - Made by the game while playing: refused, and the toast says so (Unreal: the
    same, it only works on actors the level has). Destroyed after it was kept: it's
    in the level as kept
  - From a prefab: a placed prefab is objects of the level like any other, so they're
    kept alike; the prefab's file isn't touched
  - Locked: it stays where it was, the rest is kept. Names stay, as other objects
    and code go by them. The player: as other objects (where they stand now is where
    they start); the camera is no object. A part of a model by itself: refused
  - Kept twice: the last time counts; as before Play again: nothing is kept. Changed
    after it was kept: the later change goes
  - Level Settings aren't an object, so they always go on Stop
  - A value the game changes every tick (a light flickered by `set_intensity`, a Sky's
    time) is kept as it was the moment K was pressed
  - An edit still going on as play stops (a colour being picked, a number held or
    typed, a menu's line chosen) goes, with nothing to undo

  Changes while playing, gone over for every kind of object (a test makes one of
  everything the Create menu has). All go back on Stop. They show at once, but:
  - From the next Play: a class's settings, and all of Physics but Footsteps. Both
    sections say so
  - Baked light on what's static stays where it was, as while editing: Build > Bake
    Lighting
  - Refused: a model's file, and (new) the name, as in Scene; Delete, Duplicate and
    Undo as before
- [x] **Part 6: Start Here, and In Its Own Program** (our names for Unreal's Play
      From Here and Standalone Game, rule 15), in two:
  - [x] **6a: Start Here.** A right-click in the viewport while editing (not one that
        flew the camera), or the menu key or Shift+F10 with the mouse over it, opens a
        menu with it: Play, with the player standing on what was clicked, looking the
        way the camera does (`crates/editor/src/start_here.rs`;
        `nos_engine::character::place_to_stand` finds where, `nos_engine::actor::start_play_at`
        has them there). Only for that play: the level isn't
        changed, nothing to undo, Stop has them where the level does. Classes find them
        there from the first `on_begin`, and they're in no frame at their own place.
        Greyed out with the reason where they can't stand
  - [x] **6b: In Its Own Program.** Play's options, the dropdown beside Play and Edit >
        Play In: In Viewport, or In Its Own Program, which runs `nos_game` on the level
        as it is now, unsaved changes too, from a temporary copy. Kept per person
        (`.editor/Preferences.ron`); Play, Alt+P and Start Here play that way, Simulate
        always in the viewport (`crates/editor/src/own_program.rs`; the engine starts and
        follows it, `nos_engine::standalone`). `run.cmd` builds `nos_game` too

  Where Start Here has the player stand (Unreal's from memory, not checked in 5.8: the
  clicked spot, moved out of the surface by the player's size):
  - On a floor, or a slope they can walk: there. On a wall, a ceiling or a steeper slope:
    on the floor below that spot, out of the wall (Unreal drops them from up there)
  - Beside a wall or a thing, closer than they're wide: moved out of it, never through
    another thing, and the place they end at is free by play's own rules (the same
    meshes, capsule and lift). In a gap they only just fit, as a doorway of 0.8 m: there
  - Under something too low to stand under: lifted on top of it (2 m at most), as where
    play starts
  - Refused, with the reason: the sky, no floor below, no player in the level, a gap too
    narrow (also a click on a wall with something closer in front of it than they're
    wide), in something too high to be lifted on
  - Hidden in the editor: looked through, as in picking. It's there in play, so they're
    moved out of it or lifted on top like of anything. Locked: like anything else. What
    has no shape in play is looked through: grass, No Collision, characters' bodies and
    what's moved by bones
  - Top, Front and the other views without depth: works the same, but the player looks
    the way the level has them turned (those views have no way to look). From Top it's
    the topmost thing, so over a closed house its roof: hide that (H) to start inside
  - Looking up or down isn't taken over: a play starts looking level

  How In Its Own Program works (Unreal's from memory, not checked in 5.8):
  - Choosing a line of the dropdown only chooses; Play then plays there. Unreal starts
    playing at the choice
  - The level goes over in `%TEMP%\nos_standalone\<run>\`, under its own name
    (`CurrentLevel::name`); its file, the undo steps, what's unsaved and the last level
    opened stay as they are. The game bakes its light itself, as ever. No game function
    opens a level yet; one that opens this one again by name would get the saved file
  - Gone when the game's window is closed. Was the editor closed first, the next editor
    (or the next such Play) clears it; a log still open to write is a game still running
  - Settings the game saves go to `.editor/PlayedSettings.ron`, not over the player's own
    of a finished game or `run game` (Unreal: the project's `Saved/`). The game's screen
    is the project's, or what was chosen in such a play before
  - So once the game saved any there, those win over Project Settings in this way of
    playing, until that file is deleted; the viewport and In a New Window use none
  - The game ends with an error or crashes: a toast, and its log, kept for a day
  - The editor stays in editing, at its usual speed for a window behind another; several
    games can run, each with its sound; closing the editor leaves them open, also one
    started by `cargo run`, as `run.cmd` does (tried hidden: cargo and the editor ended,
    the game went on for 11 s and saved its picture). No Stop for them: their window is
    closed
  - The game's C++ is a copy in each program, so Build and Hot Reload work meanwhile; a
    running game keeps what it started with. It plays what's built, and not while Build
    C++ runs
  - `nos_game` missing, or made from another engine version (asked before each start, by
    its own number and the C++ API's): refused, with how to build it. An engine change
    that raises neither number isn't noticed; `run.cmd` builds both, so there they match
    (`run engine` builds the editor alone)
  - `cargo build`, so `run.cmd` too, can't write `nos_game.exe` while a game runs (Windows
    locks it): close the game first. `run.cmd` takes 31 s longer when the engine changed
    (127 s for 96 s here), nothing when it didn't
- [x] **Part 7: In a New Window.** The game's picture, mouse and keys in a window
      of its own, played by the same editor. In two:
  - [x] **7a: the window.** A third line of Play's options. Play, Alt+P and Start Here
        then play in a second window of the editor's program: the picture, the game's
        widgets, the mouse and the keys are there; Pause, Step, Detach, Stop, Keep
        Changes, Properties and the Scene list stay in the editor's
        (`nos_engine::game_window`, `crates/editor/src/new_window.rs`)
  - [x] **7b: its size and place remembered.** Per person, as it was left
        (`.editor/GameWindow.ron`), with a line in Play's options to go back to the
        project's size; always all of it on a screen

  Where the window opens (Unreal's from memory, not checked in 5.8: it keeps New Window
  Size and Position in Editor Preferences > Play):
  - As it was when play last stopped, if it was moved or resized; maximised if it was,
    and then back to the size it had before that. Minimised as it closed: as before that
  - Part of it off the screens (dragged there, a smaller resolution or another display
    scale since): moved back onto the screen it was mostly on, smaller in the same shape
    where it doesn't fit. Its screen is gone: in the middle of the editor's; left
    untouched there, it's on its own again once that screen is back
  - Its size is kept in real pixels, as the picture is drawn, so another display scale
    leaves it as it is
  - The project's resolution is another since: as big as that, in the middle of the
    screen it was on. Back at the old resolution, and the window not touched: as kept
  - Play's options and Edit > Play In > **Reset Window Size and Place**: as the first time,
    at the project's size in the middle of the editor's screen. Grey while playing, and
    with nothing kept
  - Hidden runs neither read nor write it. Two editors on one project: the one whose play
    stopped last is kept

  How In a New Window works (Unreal's from memory, not checked in 5.8):
  - It opens as it was left (7b); the first time on the editor's monitor, in the middle,
    at the project's resolution, or smaller in the same shape where that doesn't fit;
    always a window, also for a full
    screen game; titled with the project's name. It can be resized, maximised and moved to
    another screen: the picture follows in real pixels, at the game's render scale.
    Minimised, the game goes on
  - Mouse and keys are the game's while its window has the focus. Going to the editor's
    (or another program's) frees the mouse; what was held goes up, for the game and for the
    editor, until pressed again. Coming back, the mouse is taken at the first click in the
    picture, so the window can be dragged by its title; that click is the game's too, as in
    the viewport. A menu of the game has the mouse at once. As play starts, and with Back
    to Player, the mouse is taken as the window gets the focus, from the window's middle:
    Windows holds it where it is, which would be over the button just pressed
  - In either window: Esc stops (not while a text box of the game, or a field of the
    editor, has that window's keys), F8 detaches and goes back, the Pause key, F12 (the
    game's screen). Shift+F1 frees the mouse, in the game's window. K keeps changes while
    the editor's window has the focus, or paused or detached as ever; else it's the game's
  - A field being typed in is done with when the game's window is clicked
  - The viewport shows the same picture, fitted in, with a sign: nothing is drawn twice.
    It's only to look at. Where it differs: Unreal's goes on showing the level being
    edited, another world than the game's; here there's one
  - Detached, the viewport is the editor's again, with its tools and its size, and has the
    focus; the game's window shows that view, with bars. Back to Player gives the game's
    window the focus and the mouse, restored if it was minimised
  - While detached the editor's shortcuts work from the game's window too (G and
    the tools' keys, say), as the view is the editor's
  - The window's X is Stop; Stop closes it, however it was playing; the editor's X closes
    both, asking about what's unsaved
  - The game's own resolution, window mode and vsync settings don't change it, as in the
    viewport; its render scale does

  What took for granted that there's one window, and what became of it:
  - Now the window the game is played in: the mouse taken, freed and hidden, where widgets
    are pointed at (`player.rs`, `widget/input.rs`), Pause's and Shift+F1's free mouse
    (`play_pause.rs`, `camera.rs`)
  - Asks which window has the focus: every key and button the game reads (the input
    actions, `input.is_down`, text boxes), the editor's keys while playing, Tab in the
    panels, held keys
  - Ignores the game's window: the X that closes the editor (`ui::leave_level`), the end
    of a drag as the focus goes (`live_move.rs`)
  - The mouse over the viewport (egui isn't told that it went to the other window), a
    game's hidden cursor, the picture's size (`viewport::fit_picture`)
  - egui draws an empty interface in each window and kept a closed one's fonts for good:
    dropped with the window
  - Left as they are, on purpose: the fly camera, the title, the interface size and the
    hidden runs' pictures and clicks are the editor's window's; new files, C++ and key
    boxes also look again when the game's window gets the focus, which does no harm;
    autosave doesn't go by windows
- [x] **Part 8: a menu's sounds in a pause** (split off part 2). A sound group's
      **Plays while paused** (Project Settings > Sound; Unreal: a Sound Class's
      Is UI Sound): its sounds start and go on while the game is paused by its
      own code, not while the editor holds it

  What sounds do in a pause (Unreal's from memory, not checked in 5.8):
  - In a group with the switch: start, go on (music without a break), repeat, fade and stop
    as ever, also from the place they have in the level, heard from where the view is
  - In the others: what plays waits where it is, silent. One started meanwhile (by a
    widget's click, a class that ticks then, an event) waits too, and is heard from its
    beginning as the game goes on. One told to stop fades out then
  - Who starts it makes no difference, only its group. Left on Default it's the Default
    Group's switch; a group the project doesn't list waits. Groups have none under them,
    so nothing is inherited (Unreal's Sound Classes can)
  - The editor's Pause holds them all; a Step lets a frame of the menu's by
  - Stop in a pause: what waited is gone at once, not heard again (new: it was, for a
    tenth of a second); the menu's fades out as ever
  - In project.ron the line is only there when it's on, so older projects' files stay as
    they are
  - The switch changed while playing counts at once. The echo of a sound that waits still
    rings out. Videos have no sound
  - No function for game code: it chooses the group (`SoundSource.group`), as for volumes.
    Unreal has a flag per sound too (`bIsUISound`); a group does that job here

## 10. Project Settings and Editor Preferences
- [ ] Project Settings window as Unreal's, by section: the game's name and icon,
      start level, default game mode, input actions and their keys ([Game
      code](GAME_CODE.md) 4), collision channels and presets, physics, rendering
      (resolution, colour levels, PS2 switches), sound groups, how the game is built
- [x] Editor Preferences window: keyboard shortcuts (all changeable, searched),
      camera speed and mouse, autosave, interface size, units shown
- [x] Saved as files: project settings with the game, preferences per person

### Roadmap item 22 in parts (planned 2026-12-15)
Unreal's Project Settings (Edit > Project Settings: a list of sections, each a
page of rows, saved to the game's `Config/Default*.ini` at each change) and
Editor Preferences, which is our **Preferences** (rule 15). Project settings
are the game's, in its `project.ron` beside `assets/` (read by the engine,
`nos_engine::project`); preferences are each person's, in `.editor/`.
- [x] **Part 1: the Project Settings window, its file, the game's name and
      start level.** Edit > Project Settings... (SETTINGS) opens it in a window
      of its own (a tab that floats, 760 x 540; not in the Window menu, as in
      Unreal); sections listed under GAME on the left: **Description** (Name:
      the game window's title and the players' settings folder; the editor's
      title is "Level - Game - Nostic Engine Editor") and **Levels** (Start
      Level, Editor Start Level, level pickers; Unreal's Maps & Modes' Game
      Default Map and Editor Startup Map). Rows as Properties' with a reset
      arrow; each change saved to `project.ron` at once
      (`ProjectSettings::save`). The game opens its start level by itself
      (`--level` first: `level::level_to_start`), the editor the editor start
      level when there's no last level. The Apartment's `project.ron` names
      its start level; its launcher no longer names a level.
      `--project-settings levels` for screenshots.
- [x] **Part 2: input actions and their keys**, a section of Project Settings
      (Unreal: Project Settings > Input and Enhanced Input's mapping assets).
      Decided (2026-12-15): the keys a game ships with are a file of the
      project (Unreal's `DefaultInput.ini` / Input Mapping Context assets) that
      the engine reads and game code may still add to and rebind. In two parts:
  - [x] **2a: the keys in `project.ron`, made as play starts.** Its `input`
        section: mapping contexts (name, priority, On at Start: Unreal's
        Default Mapping Contexts with Add Immediately), each with its keys
        (action, key by name, value: Unreal's Negate / Swizzle / Scalar);
        `InputActions::add_project_input`, before any class's `on_begin`, so
        game code's `input.bind_key` / `add_context` and the players' CONTROLS
        rebinding work on top. The Apartment's keys (mouse look, WASD, Shift,
        Space, V, Esc, the left button, E, F, Tab, F10, F11, 1 to 9) moved
        there from its classes, which now only read their actions by name
        (`RoomSwitch` turns its context, off at start, on itself).
  - [x] **2b: the Input section of the window:** contexts listed with their
        priority and On at Start, each action with its keys under it (+ to add
        a key or an action, a bin to remove), a key box that waits for a key
        when clicked (any key, a mouse button; Esc cancels) with a dropdown of
        every key for the mouse's axes, the value as three numbers; editor
        shortcuts off while it waits; saved at each change;
        `--project-settings input` for screenshots. Done: Priority greyed out
        without On at Start (Unreal's), an action's last key removed leaves it
        with None, an empty key binds nothing; text rows (Name, context and
        action names) count on Enter or when left, Esc puts the old text back;
        `--project-settings-listen Context/Action`
- [x] **Part 3: collision channels, rendering and sound groups**, in three:
  - [x] **3a: Rendering:** the screen a player starts with (Resolution, Window
        Mode, Frame Rate Limit, VSync, Render Scale: `project.ron`'s `screen`
        and render scale), Textures and Models (Sharp Textures, Mipmaps, PS2
        Materials: the engine's `NosRenderSettings`, now read from
        `project.ron` and followed when changed), New Levels (Colour Levels,
        Dither, given to the editor's New Level); `--project-settings-row`
  - [x] **3b: collision channels and presets**, scoped to what the engine
        uses today (volumes): a **Collision** section with **Trigger Filters**
        (Unreal's presets with Overlap / Ignore per object channel): Anything
        and Only Characters built in, a game's own in `project.ron`'s
        `collision`, each counting or ignoring Characters, Physics Objects and
        Movable Objects (Pawn, PhysicsBody, WorldDynamic; Static never). A
        volume's Triggered By names one (`triggered_by`, in Rust and C++, C API
        30; old `only_pawns` still read); Properties lists them. The
        Apartment's doors use its "Door Sweep" (not other moving parts).
        Channels for solid objects and rays wait for the collision presets item
  - [x] **3c: sound groups** (the volumes of Tools > Sound Volumes); a search
        box over the sections once there are many. Done: the engine's five
        fixed groups became the game's, in `project.ron`'s `sound` (Unreal's
        Sound Classes and Default Sound Class): a **Sound** section with
        Default Group and Sound Groups (Add Group; each Name, bin, Volume,
        Reverb, Outdoors). A sound's Group (`SoundSource::group`, empty: the
        default; old `bus: Ambience` still read) chooses one in Properties;
        Tools > Sound Volumes has a slider per group. The Apartment lists its
        five (Effects the default). A **search box** over the sections keeps
        those whose title, description or rows have the words typed;
        `--project-settings-search`. Game code setting a group's volume (an
        options menu's sliders) waits ([Sound](SOUND.md) 1)
- [x] **Part 4: Preferences** (Unreal: Editor Preferences), per person in
      `.editor/`: keyboard shortcuts (all changeable, searched), camera speed
      and mouse, autosave (how often, on or off), interface size, units shown,
      and Load Level at Startup (the last level, as now, or the project's
      editor start level). In two:
  - [x] **4a: the window and its settings.** Edit > Preferences... (above
        Project Settings) opens a window as Project Settings' (sections under
        EDITOR, search box, reset arrows), saved in `.editor/Preferences.ron`:
        **Interface** (Interface Size 50 to 200 %, used once its slider is let
        go of; Show Units in number boxes), **Camera and Mouse** (Camera Speed
        and Speed Multiplier, the same as the viewport toolbar's and the wheel's,
        moved out of `viewport.ron`, whose old values are read once; Mouse
        Sensitivity; Invert Looking Up and Down), **Autosave** (timed copies on
        or off, Every 1 to 60 minutes; the copy right before Play kept either
        way), **Startup** (Startup Level: Last Level Opened or the
        Editor Start Level, the other when that one isn't there);
        `--preferences`, `--preferences-search`, `--preferences-row`,
        `--interface-size` for screenshots
  - [x] **4b: keyboard shortcuts**, a section of Preferences: every editor
        shortcut (menu.rs, ui.rs, viewport.rs, gizmo, camera) in one table
        instead of hard-coded keys, each changeable with Project Settings >
        Input's key box (`project_input::KeyCapture`), searched, kept in
        `Preferences.ron`; the menus and tooltips show the keys a person set.
        Done: `shortcuts.rs` (`Command`, `Keymap::chords`), a **Shortcuts**
        page (two key boxes per command, a warning with Use Here / Cancel,
        Reset All Shortcuts); fixed: Esc giving up, Enter, the mouse's
        modifiers, Shift flying faster

## 11. Logs, console and performance
- [x] Output Log tab: every message with time and source, filters by level and
      category, search, clear (item 45 part 1: the **Console** tab)
- [x] Console commands typed in the status bar, as Unreal's (`stats fps`,
      `stats times`, the game's own commands; `show collision` is item 58's debug
      drawing) (item 45 part 1)
- [x] Stats over the viewport: frame time, draw calls, triangles, lights, sounds
      (item 45 part 2: `stats times` with GPU, `stats draw`, `objects`, `sound`, `memory`)
- [x] A profiler window: time per system and per class over the last seconds
      (Unreal Insights, simply) (item 45 part 2: the **Profiler** tab)
- [x] Message Log: problems found in the level (missing assets, events whose
      target is gone), with a button to select the object (Unreal's Map Check).
      **Messages** has the build's errors and warnings since roadmap item 31
      part 3; the level's problems would be a second page in it (item 45 part 3:
      Messages > Level, Check Level, Build > Check Level)

### Roadmap item 45 in parts (planned 2026-12-25)
Unreal 5.8: the Output Log (Search Log, Filters with verbosities and categories,
Clear Log, copy), its Cmd line and the status bar's, with autocomplete and history;
`IConsoleManager` commands a game registers; the game viewport's console (Console
Keys, ~); `stat fps` / `stat unit`; Unreal Insights' timing view; the Message Log's
Map Check. Our names: **Console** and **Messages**, the commands `stats fps`, `stats
times`, `stats off` and `time_scale` (rule 15).
- [x] **Part 1: the Console tab, commands, the game's console, `stats fps` and `stats
      times`.** Engine `console`: every line the log says kept with its time, level and
      category (`OutputLog`, a layer of Bevy's log); commands by name (`ConsoleCommands`:
      `help`, `stats`, `time_scale`), run after the actors' turns and said in the log;
      game code's own (`console.add_command` / `remove_command` / `run`, Rust and C++,
      C API 78); `--run-commands` (Unreal's `-ExecCmds`); the game's console line
      (Project Settings > Input > Console Key, `` ` `` at first) with what it said above
      it, which has the keys while open; `stats fps` and `stats times` (Frame, Game, Draw
      from `FrameTimes`) in the game's corner. Editor: the Console tab (search, Filters,
      Clear, lines chosen and copied, its command line with the commands that fit and the
      history), a command line in the status bar, the stats over the viewport (Options >
      Show FPS is `stats fps`). The Apartment's player has `walk_speed`
- [x] **Part 2: measuring the whole engine.** For item 47: `stats times` with the GPU's
      time (Bevy's render diagnostics, timestamp queries); `stats draw` (meshes in view,
      triangles, the card's own triangle count, vertices, lights and shadows), `stats
      objects`, `stats sound`, `stats memory`; the frames' parts while asked (systems by
      schedule with Bevy's tracing, the engine's `profiler` feature, off by default as it
      costs 1 to 3 ms a frame even unasked; classes' events;
      jobs; the card's passes), `--profile`; the **Profiler** tab (bars with freezes
      marked, Pause, Save to a file, a frame chosen broken down in rows that open)
- [x] **Part 3: the level's problems.** The Messages tab's second page (missing assets,
      event calls and object references whose target is gone, things outside the world,
      duplicates; bake, import and load problems), run on load, on save and with a button,
      each line selecting its object or asset, as Map Check; the Apartment's coming up clean.
      Done: engine `level::checks` (`check_level`, `check_open_level`, `LevelProblems` with
      the log's load / bake / navigation / import warnings and files that couldn't be read);
      Messages' pages Level, C++ Build, Build Output; Check Level there and in Build

### Roadmap item 47 in parts (planned 2026-12-27)
Speed 2, the whole engine before a finished game, after item 32 with everything added
since. Unreal: Unreal Insights, `stat unit`, `stat gpu`, scalability settings. Measured
with `--frame-times` (item 32) and the stats and Profiler (item 45), each fix with numbers
before and after (session log). In 2 parts:
- [x] **Part 1: the known slowdowns, and timing runs that show a new one.** The level's
      light (sun, ambient, fog, per-vertex lights, flashlight) in one buffer all materials
      share (`render::level_light`), so a moving moon or a flickering light no longer
      changes every material and has every mesh sent again (render world of the
      Apartment's game: 8.3 to 5.1 ms per vertex, 22 to 14 per pixel; frames per pixel
      22.9 to 15.2); the Timeline's `drive_active_sequence` an ordinary system (it stopped
      every other system each frame); `bevy_egui`'s textures measured again (not seen:
      15 to 17 font-atlas updates in 600 frames, all while it opens, with the Profiler,
      Console and stats open); a static object's own material values from game code no
      longer bake its light again; `editor_speed.rs` plays the Apartment in both lighting
      methods (moon, flickering lights, the intro, the Stalker's animation, navigation and
      senses) with the Profiler and stats open: no hitch over 100 ms, the middle frame
      within 16.7 ms per vertex and 33.3 per pixel
- [x] **Part 2: the rest measured and the slowest fixed.** The game in its own program
      and a release build, on both of this laptop's cards (the Intel Arc as the low-end
      stand-in: `WGPU_POWER_PREF=low`), the test levels, opening a level, baking (vertex
      light and lightmaps, the lightmaps in the per-pixel timing run), memory; the main
      world's PostUpdate per vertex (about 4 of the game's 10 ms, 6 of the editor's 14)
      looked at with the `profiler` feature; a timing run of the game itself (its own exe);
      the targets below checked on both cards and fixed until met. Done: moving objects'
      baked light worked out again only when the level's light changed visibly (a moon
      turning a degree, 2 % brighter), not each frame (`light_moving_objects` 1.5 to 0.4 ms
      a frame); bakes on threads of their own below the frame's (`bake::bake_pool`), as
      Bevy's scheduler let a frame wait up to 230 ms behind a bake's turns; `editor_speed.rs`
      bakes the Apartment's lightmaps (no freeze), plays per pixel with them, and times the
      game's own program in both lighting methods; all targets met (session log 206)

Targets (written 2026-12-27; met or not in the session log):
- Playing, in the game and the editor: no hitch (a frame over 100 ms) once the level is
  loaded and lit
- Per pixel on a mid-range card (this laptop's RTX 4070): 60 frames a second in the game
  (its middle frame within 16.7 ms)
- Per vertex on a low-end laptop (this laptop's Intel Arc graphics): 60 frames a second in
  the game
- In the editor while playing, with its Profiler and stats open: 60 per vertex, 30 per pixel
  on the mid-range card (`editor_speed.rs`)

### Roadmap item 32 in parts (planned 2026-12-18)
Speed in the editor, measured first. Unreal: `stat unit` (Frame, Game, Draw), its
hitch log, the CSV profiler (`-csvCaptureFrames`) and Unreal Insights; a setting
changes without a hitch, and lighting is rebuilt when asked (Build Lighting), not
by freezing the editor.
- [x] **Part 1: measuring, a hidden run that times, the tabs' cursor.**
      `nos_engine::frame_timing`: every frame timed whole and by main schedule,
      the render world's time beside it (`FrameTimes`); a frame over 100 ms is
      a hitch in the log, with its slowest systems in a build with Bevy's
      tracing (`--features bevy/trace`, also Tracy's); `--frame-times FILE`
      writes every frame as CSV at exit. Editor flags `--press "G@150"`,
      `--drag "x,y,dx,dy@frame"` or from a Properties row's name (the window's
      own input, as a hand) and
      `--save-level FILE@frame`. `test_level/tests/editor_speed.rs` times G
      twice and a Tube length drag in both lighting methods. Tabs show the
      plain pointer until dragged (over the tab bars only). Found (session log): G and Tube length don't
      freeze in hidden runs; a Static shape's Size (any change to a Static
      shape's mesh) freezes the editor 1.3 s per vertex, the bake afterwards
- [x] **Part 2: Bake Lighting without a freeze.** The bake after an edit
      worked out off the editor's thread (Bevy's async compute pool), the old
      light kept until the new arrives, a newer edit starting it again;
      dragging a shape's Size added to the hidden run. Pictures compared
      before and after (the same light). Done: `bake::LightingBuild` (the level
      taken as it is, driven from a thread of its own, worked out in turns on
      the compute pool, the light shown
      on meshes that didn't change meanwhile), "Baking lighting" with its
      percent for a bake over 0.3 s, `--screenshot` waiting for the light,
      `--drag "Size/X,..."`; the level-open bake too (1.8 s freezes gone, the
      worst frame 46 ms; the same fingerprints in the runs compared). Only the
      editor bakes in the background: a game waits for its light as a level
      opens, as before (`BakeSettings::in_background`), so it never shows unlit
- [x] **Part 3: what else measuring finds**, each with numbers before and
      after: `light_moving_objects` works out every moving object's light each
      frame though nothing moved (1 ms per vertex); the first frames' surface
      and texture work (0.3 s, Bevy's and mipmaps) on opening a level; and G and
      Tube length again once the user says how they freeze (a visible window,
      which hidden runs aren't). Done: a moving object's light worked out again
      only when it moved or a baked light, the level's light or the bake
      changed (1.4 ms a frame to none); opening a level, textures' smaller
      copies and leaf textures' full ones made side by side on the compute
      pool, the leaf ones once, not again as the mipmaps come (97 ms to 11-16,
      40 + 51 to 23-27), screen effects checked once each, not again for each
      shader Bevy loads (84 ms to 32-50). What's left of opening is Bevy's (the
      window's surface 0.3 s, its pipelines waited for). G and Tube length
      don't freeze in a shown window either (`--show-window`): the user
      says they don't in their own editor now either (2026-12-19: G very quick,
      resizing a light's bulb without a freeze)
- [ ] **Follow-up: walls blink out as the first bake lands** (found in item 33
      part 1; from the code and a picture, not yet seen by a person). Per
      vertex, a baked mesh needs another pipeline than the unlit one, and isn't
      drawn until that's compiled (30 to 80 ms in the log). Keep the old mesh
      until the lit pipelines are ready, or compile them while the bake runs;
      not by compiling in place, a hitch. Looked at first with `--show-window`

## 12. Sequencer
- [x] Sequencer with keys for objects and bones
- [x] Camera cuts, events and sounds on the timeline (item 44 part 2a: the Timeline tab
      with + Track, keys added, chosen, dragged and deleted, the playhead and transport;
      sequences as `.sequence.ron` assets made and opened in Assets; Restore State: what
      a scrub moved is saved where it was, and goes back as the tab closes, another
      sequence opens or Play starts, and what it found while playing is forgotten at Stop;
      as in Unreal, a posed object moved by hand and not keyed is saved where it was
      before the pose)
- [x] Every track previewed (item 44 part 2b): the viewport through the camera cut with its
      letterbox (the eye on the Camera Cuts track, an x on the viewport's sign, flying lets
      go), models posed in their clips, the subtitle line over the picture; a placed
      Sequence Player with its Properties
- [ ] Curve editor, choosing bones in the viewport
- [ ] The rest is in [Cutscenes](CINEMATICS.md)

## 13. Tools
- [x] Undo and redo, also for folders
- [x] Warning before unsaved work is lost
- [x] Autosave and recovery after a crash
- [ ] Undo History window, as Unreal's: the list of changes, click one to go back to it
- [ ] Find in level: search objects by name, kind, class, tag, asset used
- [ ] Reload models and textures when they change on disk
- [ ] Walls and rooms by drawing boxes (blocking out, as Unreal's geometry brushes)
- [ ] Version control (git) in the status bar: what's changed, commit from the editor
- [ ] Editor tools written by a game: a panel or button added from the game's code
      (Unreal's Editor Utility widgets), later
- [x] Bug: `--ui-screenshot` with `--window` saves a garbled picture at display
      scales other than 1: `set_up_mirror` (`crates/editor/src/screenshot.rs`) makes
      the mirror at Startup at the window's physical size, the window is then
      resized to `--window`'s real pixels, so `save_pixels` reads rows at the wrong
      width (without `--window`, at a display scale of 1.5, the picture is 1.5 times
      the editor's size with the editor in its top-left corner, probably the same
      cause). The mirror should follow the window's size (found in item 16 part 2).
      Fixed in item 21 part 5: the mirror follows the window's real size and
      draws at its display scale
- [ ] Bug: in a narrow viewport (about 760 points, `--window 1280x720` at a
      display scale of 1.25) the viewport toolbar's right group (transform
      tools, snapping, camera speed) is drawn over its left group (Options,
      Perspective, Lit, Show) instead of giving way (found in item 21 part 5)
- [ ] Properties' X / Y / Z letters left out by the box width alone (a fixed
      reference such as "-180.0°"), not by each row's widest number, so every
      vector row agrees in a narrow panel (found in item 25: Location and
      Rotation drop them while Scale keeps its X)
- [ ] Bug: the screenshot tool's `--scroll` and `--click` did nothing in item 49 part
      a4b3's hidden runs (they worked in a3 and a4b2): the wheel and click events were
      written, nothing moved. Possible causes: positions in window pixels under another
      window size or Interface Size, or no hover / focus in the hidden window that frame.
      Also `property_menu::scroll_to` calls `scroll_to_me` every frame while it's set,
      which would undo a `--scroll` (found in a4b3's review)
- [ ] Bug: `build_cpp::tests::a_build_that_works_says_so_and_hands_over_to_hot_reload` fails now
      and then under a full test run's load (the built library not seen as changed):
      `BuildJob::start` runs before `CppBuilds::start` takes the libraries' "before" stamps, and
      the editor's own `start_build` has the same order, so a build that ends quickly can
      write its library before them. Take the stamps before starting the job (found in item
      49 part a4c1's review)
- [x] Bug: the editor opens another project's level. `crates/editor/src/ui.rs` wrote
      `.editor/last_level` as a path from the working folder, and `last_level()` took any
      file that exists, also one outside the open project: a copied project (its `.editor`
      copied too) opened the original's level, and Ctrl+S would write over it (happened in
      item 49 parts a4a and a4c2a's screenshot runs, nothing saved; found in item 49 part
      a4c2a's review). Fixed (session 218): noted from the project's `assets/`
      (`levels/Hall.level.ron`, as Unreal keeps the last map as a `/Game/...` path in the
      project's own Saved config); one that leads outside the open project is ignored and
      the start level opens; an older note of a level in the project still opens

## Later
Extras left out by rule 15 (Unreal-like, core first), one line each, built when
a game needs them:
- [ ] Project Settings > Export > Always Export (item 48 part 3d): a picker of the game's folders and
      files instead of typing the path (Unreal's directory picker), and a warning on a path that isn't there
      as it's typed (the export says it now)
- [ ] Console (item 45 part 1): the history kept from one run to the next, a choice of
      how times are shown (Unreal's Timestamp Mode), word wrap, lines cleared as Play
      starts, a file or code line in a message opened with a click, the filters kept
      after a restart, console variables (Unreal's CVars, `r.` settings) and suggestions
      for a command's words, a category's verbosity set by a command (`log game verbose`),
      the game's console bigger with a second press of its key (Unreal's full console), the
      console line over the viewport while editing (the status bar's and the tab's are there)
- [ ] Profiler (item 45 part 2): a timeline of threads as Insights' (each system where it
      ran in the frame, the render world's beside the next), a saved capture or a game's
      own program's (`--profile --frame-times`) opened in the tab, a live link to a game in
      its own program, game code's own timed scopes (Unreal's `TRACE_CPUPROFILER_EVENT_SCOPE`),
      the engine's own render passes timed on the card (screen effect, ambient occlusion,
      volumetric fog, the picture), a search of the systems, memory over time, frames
      compared; `stats` pages of draw calls after Bevy batches them, physics and navigation
- [ ] Messages' Level page (item 45 part 3): a Show filter (errors, warnings, notes) and a
      search, as the Console's; a count on the tab's title; game code's own checks (Unreal's
      `AActor::CheckForErrors` overridden in a class, in Rust, the C API and C++); an event
      call's event checked against what its object's class says it answers; every level of
      the project checked at once; a line's place in its file opened; a missing file's
      folder shown in Assets; lines kept after a restart; the load and bake lines of the level
      being edited kept through Play (a level opened while playing empties them now); on big
      levels, names and attachments found through a map rather than by looking at every
      object for each one; a model's own files (its textures) that can't be read listed too
      (only files the level names are)
- [x] The game's console in an exported game: on now; off in Export Game's final kind,
      as Unreal's Shipping builds, once Export Game has a development and a final kind;
      Export Game's final kind builds without the `profiler` feature (item 48 part 2b1:
      Game Build > Final, the game program's `final` feature)
- [ ] Timeline (item 44 part 2a): zoom and scroll along the timeline (it fits the sequence's
      length now), keys chosen with a box, copy and paste of keys, a section's end dragged
      to trim it, a sound's section as long as its sound, folders of tracks, tracks with
      no keys kept in the file (only a Move track is), its file read again when changed
      outside, a change still held when a clip is baked in Properties kept (it's dropped),
      older plain `.ron` sequences' sounds followed when moved (only `.sequence.ron` are)
- [ ] Timeline preview (item 44 part 2b): sounds heard while it plays in the editor (silent
      now: the Sound tab plays one), a clip's blend in shown (it cuts to the clip), a voice
      line's own subtitles over the viewport (only the Subtitles track's are), piloting the
      cut's Camera from the viewport (flying lets go of the cut); a Sequence Player's own
      Letterbox and Skippable (the Camera has the Letterbox; skipping is the game's key
      sending `skip`), its play rate and loop count
- [ ] The editor closed or crashed in the middle of a Replace leaves the old file beside
      its place as `.replaced-<number>-<name>`; nothing puts it back at the next start
- [ ] Import settings (item 36 part 1): a model's parts merged into one (its parts have
      materials, culling, copies and hulls of their own here; Ctrl+J in Blender does it);
      a shape for all of a model together, not for each part; settings of several files at
      once; a `.ktx2` made smaller
- [ ] A sound read from the disk as it plays, not only unpacked then (its packed file is
      kept in memory, so it can be replaced meanwhile); for films' worth of music
- [ ] Import: whole folders; a choice for each taken name, not one for all; Reimport From
      another file; the original watched too, not only the one in Assets
- [ ] Textures painted over each other on one surface are all filtered as its first one
- [ ] The Model tab (item 36 part 2a): a point put where you click on the model; the solid
      shape filled in, not only its edges; the models that were open opened again after a
      restart; a light turned around the model; parts hidden one by one; UVs drawn
- [ ] Titles of tabs in one stack made narrower when they don't all fit: now they scroll, so
      one at the edge can be cut off
- [ ] To check by hand: clicking Create > Lights, not only hovering it, may place a light at
      once, as the submenu seems to open over its own line at the window's right edge (seen
      in a test of item 35 part 2b)
- [ ] The Apartment's options menu has no sounds: once it has clicks, play them in the
      group "Interface" with its Plays While Paused on (item 34 part 8 has no use in the
      test level until then, rule 4)
- [ ] Autosave keeps the level only, not unsaved changes of open data files (item 35 part 2b)
- [ ] The data files that were open aren't opened again after a restart
- [ ] An asset dropped on an array's header as a new item (now only on a picker of it)
- [ ] New by a right click on the empty space of Assets (now its button and a folder's menu)
- [ ] A button that takes one line of a data file's Not Used out of its file
- [ ] In a New Window's kept place: a few pixels of slack in "can all of it be seen" (a
      window snapped to a full-height half on a scaled screen without a taskbar may open
      smaller), and a taskbar at the top on Windows 10 (from a review, not tried)
- [ ] Found in a review (2026-12-19), an older bug in play, seen in the code but not tried:
      an object with a negative scale (mirrored) collides as if it weren't mirrored, as
      avian's `scale_shape` takes the scale without its sign. Shows on lopsided models.
      Start Here goes by the mirrored shape, as it's seen
- [ ] Preferences > Shortcuts: import and export, named sets of keys, a
      description per command, Esc as a key (the box gives up on Esc; the
      reset arrow brings it back) (left out of roadmap item 22 part 4b)
- [ ] Details' settings dropdown, its other entries: Show All Advanced, Show
      Hidden Properties while Playing, Collapse All Categories, Expand All
      Categories (left out of roadmap item 19 part 9a)
- [ ] The viewport's right-click menu: selecting what's under the mouse, and the
      object's lines (Duplicate, Delete, Hide, Drop to Floor; they're in the Object
      menu and Scene's) (left out of roadmap item 34 part 6a)
- [ ] In Its Own Program: a Stop for the games it started, their window's size chosen in
      Preferences, more command line arguments, more than one game at a press (left out of
      roadmap item 34 part 6b)
- [ ] In a New Window: kept in front of the editor, full screen, its size and place typed
      in Preferences (Unreal: New Window Size, Position, Always Center), more than one at a
      time (left out of roadmap item 34 part 7)
- [ ] Detach: a warning in Preferences > Shortcuts where a Play key is also one
      of the editor's that work while detached (left out of roadmap item 34 part 3)
- [ ] Keep Changes of one setting by itself, from its right-click menu, and on a
      property of Level Settings (left out of roadmap item 34 part 5a)
- [ ] Keep Changes: a mark in the Scene list on what's kept (Properties says it
      now), and taking it back without Undo (left out of roadmap item 34 part 5a)
- [ ] If the game opened another level while playing, an object of the old level it had
      destroyed would be revived into the new one on Stop, and kept if K was pressed
      (`replace_level` doesn't see `Disabled` objects); nothing opens a level from game
      code today (found in roadmap item 34 part 5a)
- [x] An object physics moves that game code attaches to another keeps its body, whose
      place in the world is then taken for its place from that other: it jumps
      (found in roadmap item 34 part 5b; its body now goes, as Unreal's: item 35 part 1)
- [ ] Level Settings changed while playing after the game opened another level:
      Stop puts them back only in the level Play started in. No game function
      opens a level yet (left out of roadmap item 34 part 3)
- [ ] Post Process Materials: Unreal's "Asset reference / Choose" dropdown in
      each element, and a material instance asset of its own to share settings
      between cameras (left out of roadmap item 20 part 2)
- [ ] The Content Browser's type filter for shaders (left out of roadmap item
      20 part 2; shaders show with their own icon and colour)
- [ ] A screen effect's colour setting opened out into its R, G, B (, A) number
      rows under the swatch, as Unreal's vector parameter can be (left out of
      roadmap item 20 part 5; the swatch opens the colour picker, which has them)
- [ ] A light's Bulb size drawn round it in the viewport, as Unreal's source
      radius is (left out of roadmap item 33 part 3)
- [ ] Project Settings: Export... / Import... of a section's settings (left out
      of roadmap item 22 part 1)
- [ ] Project Settings: a right-click menu on its rows (Copy, Paste, Reset to
      Default) as Properties' (left out of roadmap item 22 part 1)
- [ ] Project Settings > Input: a search box in a key box's list of keys, and
      over the actions (left out of roadmap item 22 part 2b)
- [ ] Project Settings > Input: a key used twice in contexts that are on
      together shown in a warning colour (left out of roadmap item 22 part 2b)
- [ ] Project Settings > Input: Export... / Import... of the keys, and the
      mouse wheel and gamepad as keys (left out of roadmap item 22 part 2b)
- [ ] Project Settings > Input: a warning when an action is renamed to another
      action's name (their keys merge) or to nothing (left out of roadmap item
      22 part 2b)
- [ ] Project Settings > Rendering: a colour depth for the whole game that
      every level follows unless it sets its own (for now Colour Levels and
      Dither are what a new level starts with; left out of roadmap item 22
      part 3a)
- [ ] Project Settings > Rendering: Sharp Textures, Mipmaps and PS2 Materials
      applied at once to textures and models already loaded, without reopening
      the level (left out of roadmap item 22 part 3a)
- [ ] Project Settings > Rendering: Resolution chosen from a list of common
      sizes (720p, 1080p, 1440p, 4K) beside its boxes (left out of roadmap
      item 22 part 3a)
- [x] Project Settings > Collision: object kinds of a game's own (Unreal's
      custom Object Channels, an object choosing its kind) and trace channels
      for `physics.cast_ray` (Trace Channels); Block beside Overlap / Ignore
      for solid objects' presets: with the collision presets item (left out of roadmap
      item 22 part 3b; done in roadmap item 40 part 1)
- [ ] Project Settings > Collision: renaming a collision filter or a kind
      renames it in the levels' objects and volumes too (Unreal's profile
      redirects); for now one naming a removed or renamed filter shows it in the
      warning colour (an object collides as its Default, a volume overlaps all
      movable things) and a removed kind is left out (left out of roadmap item
      22 part 3b and item 40 part 1)
- [ ] Properties > Collision: a row that sets every response at once (Unreal's
      Collision Responses' top row), and the responses as a table with Ignore,
      Overlap and Block as columns rather than radio buttons in a row (left out
      of roadmap item 40 part 1)
- [ ] Properties > Collision: Collision Enabled (Unreal's Query Only, Physics
      Only, Query and Physics: rays but no pushing, or the other way round);
      for now a filter's responses do both (left out of roadmap item 40 part 1)
- [ ] Properties > Collision and Project Settings > Collision: a filter's
      description (Unreal's preset Description) shown as its hint (left out of
      roadmap item 40 part 1)
- [ ] Import settings > Model: a switch to leave a model's collision parts
      (`UCX_` and the rest) unused (Unreal's Import Collision According to Mesh
      Name), and how many it has shown beside Solid As; for now they're always
      used, said in Solid As's hint (left out of roadmap item 40 part 2)
- [ ] The Model tab: simple collision shapes made, moved and sized in the editor
      (Unreal's Static Mesh Editor: Add Box / Sphere / Capsule Simplified
      Collision, Auto Convex Collision with its hull count); for now in Blender, as
      `UCX_` parts, or Solid As (left out of roadmap item 40 part 2)
- [ ] View mode: a second Collision view of what blocks Sight rays beside the one
      of what blocks characters (Unreal's Visibility Collision beside Player
      Collision) (left out of roadmap item 40 part 2)
- [ ] Physics: a kind of ray of its own for sound through walls and for the
      senses (for now Sight's), and `physics.set_collision_kind` to change only
      an object's kind from code (for now `set_collision_response` and a Custom
      filter; left out of roadmap item 40 part 1)
- [ ] Project Settings > Sound: groups inside groups (Unreal's parent Sound
      Class, a parent's volume counting for its children) and a group's own
      pitch (left out of roadmap item 22 part 3c)
- [ ] Project Settings > Sound: renaming a group renames it in the levels'
      sounds too; for now a sound naming a removed or renamed group shows it in
      the warning colour and plays at full volume (left out of roadmap item 22
      part 3c)
- [ ] Project Settings: the search box also hiding the rows of a page that
      don't match and lighting the words found, as Unreal's (for now it keeps
      the sections that have them; left out of roadmap item 22 part 3c)
- [ ] Preferences > Autosave: a countdown warning before a copy is kept, and
      how many copies to keep (Unreal's Warning in Seconds; left out of roadmap
      item 22 part 4a)
- [ ] Preferences > Camera and Mouse: turning over the right-button drag of
      the top, front… views and the wheel's direction, and a speed that grows
      with the distance to what's looked at (left out of roadmap item 22 part
      4a)
- [ ] Preferences: Export... / Import... and Set as Default, as Project
      Settings' (left out of roadmap item 22 part 4a)
- [ ] Sky > Time of day: shown and typed as a clock (18:30), and the sun moved
      in the viewport with Ctrl+L and the mouse, as Unreal's (left out of
      roadmap item 28 part 3b)
- [ ] Show: Bloom and Tone mapping switches in the viewport (Unreal's show
      flags; Project Settings' two rows do it meanwhile; left out of roadmap
      item 29 part 1)
- [ ] Placed Cameras: picture settings of their own in Properties, as the
      Effect Volume's (Unreal's camera Post Process; game code can already set
      them; left out of roadmap item 29 part 1)
- [ ] Picture settings: colour grading (contrast, saturation, tint) and bloom's
      size and tint (left out of roadmap item 29 part 1)
- [ ] Effect Volume > Picture: an unticked row showing the value it has there,
      greyed out (left out of roadmap item 29 part 1)
- [ ] The editor's lines (boxes, grid, light shapes) drawn after the picture's
      exposure, bloom and screen effects, as Unreal's (left out of roadmap item
      29 part 1)
- [ ] Show: an Ambient occlusion switch in the viewport, and a view mode of it
      alone (Unreal's show flag and buffer view; its quality row and Lighting
      Only do it meanwhile; left out of roadmap item 29 part 2)
- [ ] Picture settings: ambient occlusion's finer ones (Unreal's static
      fraction, fade out distance, power, bias, mip blend; left out of roadmap
      item 29 part 2)
- [ ] Texture Layers: the layers kept as an asset of their own, named and shared
      by several grounds (Unreal's landscape material and Layer Info; for now
      copied between objects; left out of roadmap item 30 part 1)
- [ ] Properties: a row under a file picker covers the bottom of its thumbnail
      (Material > Texture and Tiling, and Texture Layers), found in roadmap item
      30 part 1
- [ ] Wind: an arrow in the viewport for where the level's wind blows to (Unreal's
      Wind Directional Source is an actor with one; for now a number in Level
      Settings), left out of roadmap item 30 part 3a
- [ ] Hot Reload: a Preferences switch to stop watching the game's C++, and a
      window with what each reload did (Unreal's Enable Live Coding and its
      console; for now always on, said in toasts and the log), left out of roadmap
      item 31 part 2
- [ ] Build C++: Preferences > Source Code Editor to choose Visual Studio, VS
      Code or another (Unreal's Source Code Editor; for now the first found),
      a Build C++ dropdown beside the top bar's button (the configuration, Debug
      or RelWithDebInfo, and Live Coding's options), and Messages' extras:
      search, filter by errors / warnings, Clear, Copy, a click on a linker
      error finding its function (left out of roadmap item 31 part 3)
- [ ] File > Open Project, New Project and the recent ones (Unreal's project
      browser); for now `--project folder` as the editor starts (left out of
      roadmap item 31 part 5)
- [ ] New C++ Class: a game's own class as the parent (needs a class's fields
      to take its parent's: `nos::Fields` adding a parent's list), the classes
      Unreal lists under All Classes, a subfolder or public / private choice, and
      making the CMakeLists.txt for a game with no C++ yet (Unreal makes its
      project files); C++ Classes: a folder per library and per subfolder of the
      sources, Create C++ class derived from a game's class, a class's own
      picture (left out of roadmap item 31 part 4)
- [ ] The "Baking lighting" toast: a Cancel link that stops the bake, and the
      bake started only by hand while a setting says so (Unreal's lighting
      build notification's Cancel; left out of roadmap item 32 part 2)
- [ ] The Texture tab (item 36 part 3a): fill the tab, a background of one colour, the
      picture smoothed when it's smaller than its size, a texture packed for the graphics card
      (`.ktx2`) shown (now only said), two copies side by side, what uses it brought up to date
      while it's open (now as it was opened); an open texture that isn't shown letting go of
      its picture (each keeps it in memory and on the graphics card while it's open)
- [ ] Preparing a big texture holds that frame (its mipmaps made at once): a 4096 one about
      200 ms, as a level loads it or the Texture tab opens one not loaded yet. Made over a few
      frames on a thread instead (found measuring item 36 part 3a)
- [ ] Model tab, clips: Space and the arrows for play and a frame on (Unreal's), zooming
      and scrolling the timeline, several tracks with names, an event that lasts a while
      (Unreal's Notify States), an event told by how much its clip weighs in a blend, the
      names already used offered as one is typed, several events chosen at once (left out
      of roadmap item 36 part 2b)
- [x] The Import Settings tab reads a whole sound to know its length for its loop region
      (about 230 MB unpacked for 10 minutes of stereo at 48 kHz, while it's shown): the
      length read from its file's header instead, as part 3b-2 reads channels and rate (found
      in the review of item 36 part 3b-1; done in part 3b-2: only an .mp3 that doesn't say how
      long it is is still loaded whole, as the engine plays it then)
- [ ] The loop region tests of a sound unpacked while it plays give kira's decoder thread
      4 ms a frame to keep up: on a very busy machine they could fail; waiting for what it has
      unpacked instead needs a look into kira (found in the review of item 36 part 3b-1)
- [ ] Clips and their events in a file with several animated roots: only the last root's
      player is used (found in roadmap item 36 part 2b, as it was before)
- [ ] The Sound tab (item 36 part 3b-2): Space to play and stop and Home / End (Unreal's), a
      scroll bar under the wave, the wave zoomed in height and in decibels, the loop region's
      ends snapped to where the wave crosses the middle, a part chosen to play only it, cue
      points, played at another pitch or volume, heard while the marker is dragged (now from
      where it's let go of), two sounds side by side
- [ ] A sound's subtitle lines (item 44 part 2c, typed in Subtitles > Lines and drawn along
      the wave): one added at the marker, dragged along the wave or chosen there, a line's
      speaker, lines in other languages
- [x] Known bug, Properties' search doesn't find a class's field by its name (found in item 44
      part 2c, seen again in item 50 part 3c1: "particle" on the kitchen zone finds nothing):
      it finds Game Class by its section's words, so a field like Cutscene shows only by
      pinning it or scrolling; Unreal's Details search matches each property's name. Fixed in
      item 50 part 3c2: found by its fields' names, only those shown
- [ ] A long sound's wave keeps all of it unpacked while its Sound tab is open (about 230 MB
      for 10 minutes of stereo at 48 kHz; for a moment while it's made more than twice that,
      its file's bytes and kira's unpacking beside it): only the part zoomed in to read from
      its file instead (found in item 36 part 3b-2)
- [ ] The Sound tab's preview isn't dry: it plays in the project's Default Group, at that
      group's volume, with the echo of the zone the editor's camera is in (Unreal's preview is
      dry): a voice the groups and zones leave alone (found in the review of item 36 part 3b-2)
- [x] Game code: a sound started a time into its file (`sound::play_from`, Unreal's
      `UAudioComponent::Play(StartTime)`), in Rust and C++, once a game needs it (for now the
      Sound tab's, for tools; left out of item 36 part 3b-2): `sound.play_from` (item 42 part 2)
- [ ] Event calls in Properties (item 37 part 1): an event typed by hand that the object
      doesn't list (a class that doesn't say its events), a right-click menu of the Event row
      itself (the element's row copies and pastes the whole call), a value passed with the
      event (Unity's argument of a persistent call)
- [ ] Game code: a thing moved to a place over a time with an easing, in the engine
      (`transform.move_over(of, to, seconds, ease)`, Unreal's `MoveComponentTo`, Godot's Tween),
      and Quat lerp / slerp in `actor.hpp`; the Apartment's `EventZone` then uses them in place
      of its own blend (item 37 part 1)
- [ ] The Event dropdown lists the events of the first object of the name chosen, so inside a
      prefab's copy it may show another copy's object's (Play finds the right one) (item 37 part 1)
- [ ] While playing, the game's flags and counts shown (and changed) in a panel of the
      editor, as a debugger's watch (Unreal's Gameplay Debugger shows a game's own values only
      through its categories); for now the log and the save file show them (item 37 part 2)
- [ ] A way to delete the editor's Play saves (`EditorSaveGames`) from the editor, for a fresh
      start (Unreal has none either: the files are deleted by hand) (item 37 part 2)
- [ ] Choosing which values go into a save: a slot holds every flag and count now, where
      Unreal's `USaveGame` holds only what the game puts in it (a save object of the game's
      own fields, or the flags and counts named) (item 37 part 2)
- [ ] An EventZone's conditions grouped under a heading in Properties: C++ fields have no
      categories yet (Unreal `UPROPERTY(Category=...)`) (item 37 part 2)
- [ ] An Ambient Light whose colour is taken from the sky's (Unreal's Sky Light captures
      the scene or a cubemap); now a colour and brightness (item 38 part 1)
- [ ] A Directional Light's Warmth in kelvin, as point and spot lights have; a sun disc
      size for soft shadows (Unreal: Source Angle) (item 38 part 1)
- [ ] Height Fog from game code (Unreal `SetFogDensity`, `SetFogInscatteringColor`,
      `SetStartDistance`); shown and hidden already works (item 38 part 1)
- [ ] A project's own gravity in Project Settings (Unreal: Physics > Default Gravity Z), which
      a level's World > Gravity overrides; now Earth's unless the level has its own (item 38 part 2a)
- [ ] An object's own time scale (Unreal `AActor::CustomTimeDilation`): its `on_tick`, its
      movement and its animations faster or slower than the rest (item 38 part 2a)
- [ ] The kill height from game code and drawn in the viewport (Unreal has neither: `KillZ`
      is set in World Settings only); a pain or kill volume is in WORLD.md 7 (item 38 part 2a)
- [ ] Level Settings > Game's classes shown with their own fields to set (Unreal's Selected
      GameMode expander); the rules and HUD objects are made with their class's defaults
      (item 38 part 2b)
- [ ] A player made at the world's middle (or a start point) for a level with a player class
      but no Player object (Unreal spawns the default pawn at a PlayerStart or the origin);
      now the player class only goes on the level's Player objects (item 38 part 2b)
- [ ] A player controller class in Level Settings > Game (Unreal `PlayerControllerClass`), and
      game state and player state classes; now the Player's class and the HUD class do
      their jobs (item 38 part 2b)
- [ ] A rules class for the Apartment once it has a real level rule: the first candidate is
      putting the player back below the kill height (Unreal `AGameModeBase::RestartPlayer`),
      now in its PlayerCharacter's `on_fell_out_of_level` (item 38 part 2b)
- [ ] Lightmaps (item 39 part 1): Build > Bake Lighting Only and Build > Bake Lightmaps as
      separate entries (one entry bakes what the lighting method needs now); a bake of the
      selected objects only; a Lighting Quality (Preview / Production) choice
- [ ] Lightmaps (item 39 part 3): the "Lighting needs baking" sign's objects listed or
      selected by a click; Lightmap Texels' colours explained over the viewport; a Bake
      Bounds' box sized by dragging its faces (now its Size and the scale gizmo); Lightmap
      Resolution for several parts of one model apart
- [ ] Components (item 40 part 3a): a component's light or particles drawn apart when
      chosen (the gizmo moves it since part 3b); dragging a model
      or sound from Assets onto the Components list; reordering, renaming with F2,
      duplicating and copy / paste of a component; a search over the list; components of
      several selected objects at once; a model component's own materials, Rendering and
      shadow settings (it takes its object's)
- [ ] Components (item 40 part 3b): clicking a component in the viewport to choose it
      (a click chooses its object, then the list); a component class's own icon and
      category in + Add (all under Game Classes with one icon); + Add's own search
      box; a new C++ component class made from + Add (as Unreal's New C++ Component)
- [ ] Attaching (item 40 part 3c): Scene's and the viewport's right-click Attach To (a
      list of objects, then of points) and a Detach row; dropping a row on a bone or point
      row of a model in Scene; Alt+drag in the viewport onto another object; what's
      attached outlined with its object when that's selected only if it's selected
      too (now its meshes are boxed with it); hiding an object in Scene hiding what's
      attached to it (now each by itself, as game code's attaching); a Static object
      attached to a Movable one warned about, as Unreal's (done in part 3d: in the log
      and under Properties > Attach)
- [ ] Components tree (item 40 part 3d): a right-click Attach To and Detach on a
      component's row; dragging a row between two to change the list's order; dropping a
      component on a bone row of a model component; a component dragged from one object
      onto another in Scene; the tree's rows folded and opened (all shown open)
- [ ] The Animation States tab: its states and transitions as a graph of boxes and
      arrows, dragged about, as Unreal's state machine (for now lists in the order
      they're tried, with Move Up; left out of roadmap item 41 part 2a)
- [ ] The Animation States tab: a state's or transition's right-click menu (copy,
      paste, duplicate), and values and blend clips dragged to reorder (left out of
      roadmap item 41 part 2a)
- [ ] The Animation States tab: the preview's values kept between openings, and
      several preview models to switch between (Unreal's Preview Scene Settings;
      left out of roadmap item 41 part 2a)
- [ ] Properties > Animation > Animation States changed while playing taking effect
      at once (for now from the next Play), and the Animation States tab showing what
      a selected playing model's states are doing (Unreal's debug object; left out of
      roadmap item 41 part 2b)
- [ ] Show > Navigation drawing the mesh filled (green see-through polygons, as Unreal's), and
      with its detail triangles; for now its polygons' edges in lines (left out of roadmap
      item 41 part 3b-1)
- [ ] Editor Preferences > Update Navigation Automatically (on or off) and Build > Build
      Paths, for big levels whose mesh takes long; for now always kept up to date while
      editing (left out of roadmap item 41 part 3b-1)
- [ ] Project Settings > Navigation with several walkers (Unreal's Supported Agents: a mesh
      for each size), and its cell size and region settings (Unreal's Generation); for now
      one walker, Recast's own cell sizes (left out of roadmap item 41 part 3b-1)
- [ ] Noises drawn while playing (Unreal's Gameplay Debugger and its hearing sense: a sphere
      where each noise was made, as far as it carries, and each listener's hearing range);
      for now noises are only in what game code is told (left out of roadmap item 42 part 1)
- [ ] Project Settings > Sound > Ducks: each ducked group at a volume and fade of its own (an
      Unreal Sound Mix's adjuster per class, with pitch and children too); for now one Ducked
      Volume and one pair of fade times for all it ducks, and a sound counts while it's heard
      at all (Unreal's passive mix's volume thresholds; left out of roadmap item 42 part 2)
- [ ] Sound groups' volumes, ducking and game code's changes shown while playing (a level
      meter per group in Tools > Sound Volumes, Unreal's `au.Debug.SoundMixes`); left out of
      roadmap item 42 part 2
- [ ] Group volumes from code and ducking kept until Stop's 0.1 s fade-out has finished: now
      they are forgotten as Stop is pressed, so a group faded to 0 or being ducked is heard for a
      moment; also a sound in a muted group still ducks others, and layers started together keep
      in step only as far as game time and the audio clock agree (Unreal's Quartz for sample-
      accurate music); found in review of roadmap item 42 part 2
- [ ] Properties > Perception on objects whose class isn't a pawn (a security camera's), and
      what perception sees and hears drawn while playing (Unreal's Gameplay Debugger: the view
      cone, sight and losing distances, what's sensed); for now a non-pawn's senses are turned
      on from code (`perception.set_sense_enabled`), and nothing is drawn (left out of roadmap
      item 43 part 1)
- [ ] Show > Navigation drawing the Navigation Links (Unreal draws a smart link's arrow), and a
      Navigation Link tick on components (Properties' component Collision); for now a link is
      only its tick in the object's Collision section, nothing drawn (left out of roadmap item 43
      part 3)
- [ ] Materials (left out of roadmap item 46 parts 1 and 2): a material file edited
      doesn't bake the light again by itself (a slot changed does); a cut-out's threshold
      and fog per material; Make a Material from This on a model writing its packed
      textures out as files (now named inside the model, `chair.glb#Texture0`) and keeping
      its normal and roughness maps (a material file has none yet); the Level check of a slot name a model
      doesn't have; the Material tab's preview on any model chosen from Assets (now
      shapes and the level's models that show it), with its own light and background; a
      material dragged from Assets onto an object in the viewport (now chosen in Properties)
- [ ] Material instances (left out of roadmap item 46 part 3): Unreal's parameter groups and
      their order (ours are listed in the settings' own order), a parameter's slider range and
      description, "Show only overridden", the instance's own Parent History list, a
      right-click Copy / Paste of a parameter's
      value, reparenting many instances at once, the values game code set shown in Properties
      while playing (Unreal's dynamic instances aren't shown either), and Glow lit per vertex
      taking its brightness (it's full brightness or none, as a material's Glows is)
- [ ] Materials from blocks (left out of roadmap item 46 part 4): the graph's search box in the
      add-block list, a line dragged from a pin onto nothing opening that list and joining what's
      chosen, choosing several blocks (a drag box, Ctrl+click), Ctrl+C / Ctrl+V / Ctrl+D of
      blocks, comments and reroute points, Home to see all of them (they're framed as the tab
      opens), a block's input taking a value of its own when no line goes in (Unreal's Const A /
      Const B: for now a Number joined to it), a preview picture on each block, the instructions
      a material takes in the tab's Cost (now its blocks and textures read), Camera Distance and Facing Camera in a cut-out's shadow
      (the light's there, as the view is), each texture its own filtering
      (all are read as its first is), shaders of blocks no longer used let go of while the
      editor is open, the light a bake bounces off it taking what its blocks make (now its
      first texture's colour, and a change to its blocks doesn't bake again), and turning a
      material of blocks back into plain settings (Undo does it after Use Blocks)
- [ ] Block groups and other kinds (left out of roadmap item 46 part 5): Unreal's Make Function
      from the blocks chosen, a group's inputs given a default value (Preview Value) and a sort
      order of their own (now by when they were added), a group's description and its own
      folder in the add-block list (Unreal's Expose to Library), a Code block's text with WGSL
      colours, its line numbers and a code box in its block, its own functions (Unreal's
      Additional Code) and more outputs than one (engine gaps: MATERIALS.md's Later line for
      part 5), a material's Kind changed with its old settings kept,
      Check Level saying a mesh's slot showing a screen effect material or a widget's (now drawn
      as a surface's or as glow), and the Assets thumbnails of block groups and screen effects
- [ ] Speed's extras (left after roadmap item 47; the targets are met without them): the
      level's vertex light kept beside it as its lightmaps are, so a game opening a level lit
      per vertex doesn't wait the 1.5 s of its bake (Unreal's built lighting data); the
      render world's own time per pixel (Bevy's `render_system` about 9 of its 14 ms, the
      shadow passes' draws, the graphics card only 3), fewer shadow views or Bevy's GPU
      culling; the first per-pixel run on the Intel Arc compiling its shaders in one 2 s frame
      (a pipeline cache made before play, Unreal's PSO cache); Bevy's `check_visibility`
      (0.7 ms) and transform systems (0.6) per frame, and per pixel the lights' visibility of the
      woods' 2,800 copies (1.7 ms); a physics step (Avian's 6 substeps, about 3.5 ms a step in a dev
      build, most of the main thread's time per pixel after visibility; fewer substeps change how
      things move, so it waits for a Project Settings > Physics choice, Unreal's Substepping);
      `light_moving_objects` going through every moving mesh each frame (0.4 ms)
- [ ] Materials' extras (left out of roadmap item 46 part 6): a Material Quality chosen for the
      editor alone in the viewport's menu (Unreal's Settings > Material Quality Level; now the
      editor shows Project Settings > Rendering > Material Quality), the Frames block's frame
      chosen by a pin (Unreal's Flipbook Animation Phase) and its frames shown on the block, a
      cube-map environment picture beside the sphere map (the PS2's), and the Assets picture of
      a material turned with the mouse or shown on another shape, and its Assets picture waiting
      for its blocks' shader to be compiled as it waits for its textures (one taken while Bevy
      still compiles it shows no ball until it's taken again)
- [ ] Export Game (item 48 part 2a): a Cancel on its toast and a link that opens the folder
      it went to (Unreal's packaging toast has Cancel and Show Output Log; ours have no
      buttons yet), unsaved levels and data files offered for saving first (Unreal's Save
      Content prompt; now its toast says they went in as saved)
- [ ] Export > Game Build (item 48 part 2b1): a third kind with the game's C++ built for a
      debugger (Unreal's DebugGame), Show Output Log on the toast while the Final kind builds
      (what it says is in the Console, the toast shows the last line); the game's own icon on
      its program was done in item 48 part 3c
- [ ] Project Settings > Description (item 48 part 3c): Unreal's other rows (Description,
      Homepage, Support Contact, Licensing Terms, Privacy Policy, the company's distinguished
      name), an `.ico` file chosen as it is, a splash
      picture while the game starts (Platforms > Windows > Splash); once a game needs them
- [ ] Properties > Particles (item 50 part 1): a Particles object's own size, colour and
      speed over its life edited there (read from its settings; the Particle System tab of
      part 2 edits a system's), and a system's emitters' settings shown read-only under its
      picker (Unreal's Niagara component shows its User Parameters only)
- [ ] Particle System tab (item 50 part 2): each over-life value drawn as a curve, its keys
      added, dragged and deleted on it (Unreal's curve editor in the Niagara stack); a list of
      keys with their numbers is enough for now
- [ ] Particle System tab (item 50 part 2): a timeline under the preview to pause and scrub
      it (Niagara's Timeline), the camera framed on what's out (F goes back to the first view
      now), the preview's own background and lighting, emitters dragged to reorder (Move Up /
      Down now) and a right-click menu on them, the emitters side by side as Niagara's System
      Overview
- [ ] Particle System tab (item 50 part 3a): a start's particles taking over some of the
      one that died or was born (its speed, colour, size: Unity's sub-emitter Inherit, Niagara's
      Inherit Velocity), a most per frame (Niagara's Max Events Per Frame), and lines in the
      emitter list showing which starts which
- [ ] Particles hitting the level (item 50 part 3b): what they hit chosen by a ray kind
      (Niagara's trace channel, Unity's Collides With; Sight now), collision planes (Unity's
      Planes), against the depth buffer for many (Niagara's GPU Depth Buffer collision), a
      radius of their own (Niagara's Radius Calculation, Unity's Radius Scale), a cheaper
      quality for many (Unity's Collision Quality; a most of rays a frame now), life lost on
      each hit (Unity's Lifetime Loss), slower and faster than a speed dying (Unity's Min / Max
      Kill Speed), and the preview's floor hit in the Particle System tab
- [ ] Particle System tab (item 50 part 3b): a start's Particle System chosen in its Emitter
      dropdown's list too (it's the asset picker under the row now), and a start playing a
      system Count times
- [ ] Particle System tab (item 50 part 3c2): a parameter's kind changed after it's made (chosen
      as it's added now), parameters dragged to reorder, a right-click menu on them, a
      parameter's uses shown (which emitters' settings are bound to it), and a binding made
      from the setting's own row in its section (Niagara's dropdown on each module input; the
      Bindings section now)
- [ ] Properties > Particles (item 50 part 3c2): the level's parameter values following a
      parameter renamed or deleted in the tab (they're kept by name now: one left behind
      stays in the level file, unseen in Properties, counting for nothing, and counts again
      if a parameter of that name and kind comes back; it should follow the rename, or be
      dropped or shown as such), Check Level saying such a value, and values kept for the
      parameters both systems have when another is chosen (cleared now)
- [ ] Properties > Particles (item 50 part 3c2): a value stored on an object that later
      equals the system's default (the default changed to it in the tab) stays stored,
      so it no longer follows the default; only an edit in Properties drops it now
- [ ] Particle System tab and Properties > Particles (item 50 part 4b): the Collision and
      Starts rows greyed out, each with why, while Simulate On is Graphics Card (Niagara
      marks the modules a GPU emitter can't run); the note under Simulate On and the
      file's problems say it now
- [ ] Data Table tab (item 51 part 2a): a right-click menu on a row (Unreal's Insert Above / Below,
      Duplicate, Rename, Delete, Move to Top / Bottom), rows copied and pasted (Ctrl+C / Ctrl+V), rows
      dragged to a new place, columns sorted by a click on their name, columns made wider or narrower
      by dragging, a cell edited in the grid itself (it's edited in the row's settings under it), a column
      hidden; comments in a table written by hand kept on saving (as a data asset's `DataText` does)
- [x] Data Table tab and data-asset tab shared: one `Document<T>` (now / saved / undo / the file looked at)
      and one "Save the changes?" window for `table_tab.rs`'s `OpenTable` and `data_assets.rs`'s
      `Document`, which are near-copies; `free_name` and `row_key` kept once. (Item 51 part 3b:
      `document.rs`'s `Document<T>` under the Data Table and Curve tabs, its "Save the changes?"
      window and changed-outside notice shared by all three; the Data File tab's own document
      edits a file's text in place and stays, see the Curve tab line.)
- [ ] Data Table tab: a note when Search rows hides the chosen row (Delete, Ctrl+D and F2 still act on
      it); undoing a Move Row chooses the moved row again, not the one now in its place.
- [ ] Data tables and CSV (item 51 part 2b): Reimport With New File (a table's CSV chosen again in a
      file window), Import All for several CSVs dropped at once (one kind for all), a CSV imported
      onto a table of its name offering Reimport instead of a second table, Import as Data Table
      on a `.csv` already in Assets (its menu), Export as JSON, the import window's Ignore Extra
      Fields / Ignore Missing Fields options, what an import left out in the Messages tab too;
      while playing, Bevy's debounced watcher can read a table just saved after a newer change
      in the tab was told to the game (the tab's told again only at its next change); a table
      changed outside while its tab has unsaved changes gives the game the file's rows, not the
      tab's; Row Kind's first guess splits the CSV's first line at every comma, so a quoted
      column title with one in it is miscounted
- [ ] Properties with several objects chosen (item 50 part 4b): a Particles object's
      Collision is copied as a whole, so a change to its Bounciness also gives the others
      the first one's Collides, On Hit and Friction; Unreal's multi-edit changes only the
      field edited
- [ ] Row fields (item 51 part 2c): a search box in the Row dropdown for long tables (Unreal's
      row picker has one; the list scrolls for now), the Row dropdown offering rows not yet
      saved in an open Data Table tab (it shows the table as saved), copy / paste on the Row
      row (the table picker's row has its own), an eyedropper-style "Use Selected" for a row
      chosen in the Data Table tab, a row field's reset arrow on the Row row too
- [ ] Renaming a row (item 51 part 2c's review): renaming a row in the Data Table tab leaves the
      row fields that name it (in levels, prefabs, data assets and other tables) naming the old
      name, which Properties and Play then warn is missing; Unreal can redirect a renamed row's
      handles
- [ ] Curves in Properties (item 51 part 3a): a curve field's small picture of its curve in
      the picker and the row (Unreal's curve thumbnail), a curve drawn inside a class's field
      instead of a file (Unreal's `FRuntimeFloatCurve` with its inline curve editor)
- [ ] Curve fields of a kind (item 51 part 3b, from 3a's review): a curve field filtered to
      number, vector or colour curves, as a typed `TObjectPtr<UCurveFloat>` offers only float
      curves; the picker offers every curve for now, and game code warns once when it reads
      one of another kind
- [ ] Curve tab (item 51 part 3b): Frame Selection (Unreal's F frames the chosen keys; ours
      frames all), a right-click menu on the graph and its keys (Add Key, Delete, interpolation,
      Flatten and Straighten tangents), keys copied and pasted, Shift held to move keys in time
      or in value only, snapping to a grid of times and values, weighted tangents, several curves
      on one graph (Unreal's tree of curves), a normalized view, key reduction, the time or value
      of several keys typed at once, a handle for an end key's outside tangent where it goes on
      Extend, the Data File tab on the shared `Document<T>` too (it edits a file's text in place,
      so it keeps its own; it shares the questions), comments written by hand in a `.curve.ron`
      kept on save (it writes the file again from the curve, so they're lost)
- [ ] Project Settings > Physics (item 52 part 2a): a list of the game's surface types
      reordered by dragging (a renamed one is followed into its physics materials since
      part 2b)
- [ ] Physics Material tab (item 52 part 2a): Unreal's Static Friction and Density rows (the
      engine has neither yet: OBJECTS.md's Later line), and the combine rows' "Override" ticks
      (ours always count: of two that differ, the later of Max, Multiply, Min and Average)
- [ ] Open files' lists (item 52 part 2b, from 2a's review): one shared `OpenDocuments<T>` for
      the list of open files the Curve and Physics Material tabs (and the Data Table tab) each
      keep almost line for line (`has_keys`, `now`, `unsaved_texts`, `save_all`, `close`,
      `open`, `save`, `show_to_game`, `follow_move`, `close_deleted`); the Curve tab's files
      are `OpenCurve`s round a `Document`, so it takes a trait for them: to be done before a
      fourth such tab is added
- [ ] Tab rows with no room (item 52 part 2b): the tabs behind the one in front show their
      icon alone (named when hovered) where a stack's titles don't fit; Unreal shrinks each
      tab and cuts its name short with a dropdown of the rest, which egui_dock doesn't do (a
      tab is never narrower than its title)
- [ ] Properties > Physics (item 52 part 2b, from its review): Friction and Bounciness (and
      Made of) greyed with "its physics material's counts" for a physics object whose model's
      material file has a physics material too, not only when its Collision > Physics
      Material is set (today they're greyed only then)
