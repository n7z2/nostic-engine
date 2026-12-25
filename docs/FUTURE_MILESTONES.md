# Future milestones

Ideas for long-term engine and editor milestones, made on 2026-12-21, kept here until
the user picks one for [ROADMAP.md](ROADMAP.md). On 2026-12-24 the user had all of them
added: 1 is roadmap item 46, and 2 to 13 are items 50 to 61, in this order (10's console
being item 45's); 14, visual scripting, the user decided isn't needed, and on 2026-12-25
the user removed item 60 (12, editor plugins) and item 49 (writing the docs) from the roadmap. They are general tools any game made with
the engine can use, not mechanics of one game (rule 13).

## Content tools (editor tabs)
1. **Material editor.** Added as roadmap item 46, planned in
   [roadmap/MATERIALS.md](roadmap/MATERIALS.md).
2. **Effects editor.** A tab for particle systems with a live preview: several emitters
   per effect, values that change over a particle's life (size, colour, speed), effects
   that start other effects, and later many particles drawn by the graphics card. Today
   there are only simple emitters in Properties. (Unreal: Niagara.)
3. **Data tables and curves.** Spreadsheet-like tables (item lists, enemy stats,
   dialogue lines) imported from CSV and edited in the editor, and curve assets drawn by
   hand, both read by name from game code. (Unreal: DataTable, Curve assets.)
4. **Physical materials.** Surface types (wood, metal, carpet) with friction and bounce,
   which the engine reports on hits and footsteps so sounds and effects can follow the
   surface. ([Objects](roadmap/OBJECTS.md) 1 has a line for it.) (Unreal: Physical
   Materials, Surface Types.)

## Rendering
5. **Rooms and portals for interiors.** Only the rooms seen through doorways are drawn, a
   classic trick that suits apartments and corridors, with mesh detail levels (LODs).
6. **Reflections for per-pixel mode.** Reflection probes placed in rooms, for shiny
   floors, puddles and glass. (Unreal: Reflection Capture.)
7. **Face shapes (morph targets).** Blend shapes from Blender for faces and lip-sync,
   driven from animation or code; useful with item 44's voice lines.

## Building and shipping
8. **Cooking and packing.** Textures compressed for the graphics card, assets packed
   into a few files, big textures loaded as they're needed: smaller and faster builds.
   (Unreal: cooking, .pak files, texture streaming.)
9. **Translations.** Text tables for every on-screen line and subtitle, chosen by
   language, with font fallback. (Unreal: Localization Dashboard, String Tables.)

## While making games
10. **Debug drawing and a console.** Lines, boxes and text drawn in the world from game
    code for a frame or a few seconds, and a console for settings and commands while
    playing. (Unreal: DrawDebug functions, console variables.)
11. **Screenshot comparison tests.** Pictures of set views kept as references; a test
    fails when a change makes them look different, catching lighting and rendering
    mistakes without checking by eye. (Unreal: Screenshot Comparison tool.)
12. **Editor plugins.** A project adds its own panels, menu entries and tools. (Unreal:
    editor modules and plugins.)
13. **The engine as a program.** `NosEditor.exe` with a project browser and a portable
    folder, nothing to install and no commands to run. (Unreal: the launcher's project
    browser.)

## Very big, only if wanted someday
14. **Visual scripting.** Logic built from connected boxes in the editor, next to C++.
    (Unreal: Blueprints.)
