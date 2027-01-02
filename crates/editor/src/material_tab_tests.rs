use super::*;
use crate::import::tests::Desk;

const FILE: &str = "Materials/Brick.material.ron";

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

/// A brick material, open in the tab.
fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    desk.app.init_resource::<EguiUserTextures>().init_resource::<nos_engine::render::NosEnvironment>();
    let brick = MaterialAsset { texture: Some("Textures/brick.png".into()), tiling: [2.0, 2.0], ..default() };
    write_safely(&desk.root.join(FILE), brick.to_text()).unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, FILE);
    desk.draw(vec![], draw);
    desk
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

fn file(desk: &Desk) -> MaterialAsset {
    MaterialAsset::load(&desk.root.join(FILE)).unwrap()
}

/// Clicks a row's box, in the column after the names.
fn click_beside(desk: &mut Desk, name: &str) {
    let drawn = desk.draw(vec![], draw);
    let rect = drawn.iter().find(|(text, _)| text == name).unwrap_or_else(|| panic!("no {name}: {drawn:?}")).1;
    let at = egui::pos2(rect.left() + 104.0, rect.center().y);
    desk.draw(vec![egui::Event::PointerMoved(at)], draw);
    for down in [true, false] {
        desk.press(at, down, draw);
    }
    desk.draw(vec![], draw);
}

#[test]
fn a_material_opens_with_its_settings_in_groups_and_a_preview() {
    let mut desk = desk("material_shown");
    // (All of them on the screen.)
    desk.screen = egui::vec2(700.0, 1100.0);
    for what in ["MATERIAL", "Kind", "Surface", "COLOUR AND TEXTURE", "TILING AND MOVEMENT", "GLOW", "SEE-THROUGH AND CUT-OUT", "PS2 LOOK", "LIT PER PIXEL", "PHYSICS", "TEXTURE MEMORY", "USED BY"] {
        assert!(says(&mut desk, what), "{what}");
    }
    for what in ["Blend", "Up Close", "Vertex Colours", "Both sides", "Roughness", "Sphere", "Per-vertex", "Brick", "Nothing uses it"] {
        assert!(says(&mut desk, what), "{what}");
    }
    assert_eq!(desk.state().open_tab, Some(EditorTab::Material));
    assert_eq!(desk.state().materials.with_keys(), Some(FILE), "opened, it has the keys");
    // Its preview: a sphere showing it, lit as the level is.
    let look = desk.state().materials.open[0].look;
    let shown = desk.app.world().get::<ModelLook>(look).unwrap().clone();
    assert_eq!(shown.shape, Some(Shape::Sphere { radius: 0.5 }));
    assert_eq!(shown.materials, BTreeMap::from([(SHAPE_SLOT.to_owned(), FILE.to_owned())]));
    assert_eq!(shown.lighting, Some(LightingMethod::PerVertex));
    // A screenshot's choices reach it.
    set_up(desk.app.world_mut(), Some("cube"), Some("pixel"), None, Some("physics"));
    desk.draw(vec![], draw);
    let shown = desk.app.world().get::<ModelLook>(look).unwrap().clone();
    assert_eq!((shown.shape, shown.lighting), (Some(Shape::Cuboid { size: [0.8; 3] }), Some(LightingMethod::PerPixel)));
    assert!(says(&mut desk, "Per-pixel") && says(&mut desk, "Cube"));
    assert!(says(&mut desk, "Physics Material") && !says(&mut desk, "GLOW"), "only what its search finds");
    set_up(desk.app.world_mut(), None, None, None, Some(""));
    // Its texture isn't in assets/: said, so the plain colour it shows is understood.
    assert!(says(&mut desk, "brick.png (missing)"));
    std::fs::create_dir_all(desk.root.join("Textures")).unwrap();
    std::fs::write(desk.root.join("Textures/brick.png"), b"").unwrap();
    assert!(says(&mut desk, "brick.png (reading"), "there now");
    // See-through, it has an opacity.
    assert!(!says(&mut desk, "Opacity"));
    desk.state().materials.open[0].now.blend = nos_engine::material::Blend::SeeThrough;
    assert!(says(&mut desk, "Opacity"));
}

#[test]
fn a_change_is_written_once_let_go_and_undone_in_the_tab() {
    let mut desk = desk("material_change");
    click_beside(&mut desk, "Glows");
    assert!(file(&desk).glow, "written");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Glows"));
    assert!(says(&mut desk, "Glow brightness"), "its brightness, once it glows");
    let root = desk.root.clone();
    undo_or_redo_in(desk.app.world_mut(), &root, false);
    assert!(!file(&desk).glow, "undone, and written");
    undo_or_redo_in(desk.app.world_mut(), &root, true);
    assert!(file(&desk).glow, "done again");
    // Its file changed outside: read again, an undo step.
    let mut outside = file(&desk);
    outside.both_sides = true;
    write_safely(&desk.root.join(FILE), outside.to_text()).unwrap();
    (desk.state().materials.open[0].looked, desk.state().materials.open[0].stamp) = (f64::NEG_INFINITY, None);
    desk.draw(vec![], draw);
    assert!(desk.state().materials.open[0].now.both_sides);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Read Again"));
}

#[test]
fn moved_it_follows_and_deleted_it_closes() {
    let mut desk = desk("material_moved");
    let root = desk.root.clone();
    std::fs::create_dir_all(root.join("Walls")).unwrap();
    std::fs::rename(root.join(FILE), root.join("Walls/Brick.material.ron")).unwrap();
    follow_move(desk.app.world_mut(), "Materials", "Walls");
    assert_eq!(desk.state().materials.with_keys(), Some("Walls/Brick.material.ron"));
    let world = desk.app.world_mut();
    close_deleted(world, "Walls");
    assert!(desk.state().materials.open.is_empty());
    assert!(says(&mut desk, "No material is open"));
}

/// New Material and Make a Material from This: a free name in the folder, as Unreal's.
#[test]
fn new_materials_have_names_of_their_own() {
    let desk = Desk::new("material_new");
    let root = desk.root.clone();
    let first = crate::content::new_material_asset(&root, "Materials").unwrap();
    let second = crate::content::new_material_asset(&root, "Materials").unwrap();
    assert_eq!((first.as_str(), second.as_str()), ("Materials/New Material.material.ron", "Materials/New Material2.material.ron"));
    assert_eq!(MaterialAsset::load(&root.join(&first)).unwrap(), MaterialAsset::default());
    assert_eq!(crate::content::kind_of(&first), ContentKind::Material);
    assert_eq!(shown_name(&first, Some(ContentKind::Material)), "New Material");
    let named = write_new(&root, "Materials", "Wall: Left/Right", &MaterialAsset::default()).unwrap();
    assert_eq!(named, "Materials/Wall Left Right.material.ron", "what a file's name can't have left out");
    assert!(crate::content::new_material_asset(&root, "levels").is_err(), "a fixed folder");
}

const INSTANCE: &str = "Materials/Brick Red.material.ron";

/// A brick naming its colour and tiling as parameters, and an instance of it changing its
/// tiling, open in the tab.
fn instance_desk(test: &str) -> Desk {
    use nos_engine::material::{MaterialSetting, MaterialValue};
    let mut desk = Desk::new(test);
    desk.app.init_resource::<EguiUserTextures>().init_resource::<nos_engine::render::NosEnvironment>();
    let parameters = BTreeMap::from([(MaterialSetting::Colour, "Tint".to_owned()), (MaterialSetting::Tiling, "Repeat".to_owned())]);
    let brick = MaterialAsset { colour: [1.0, 0.0, 0.0, 1.0], parameters, ..default() };
    write_safely(&desk.root.join(FILE), brick.to_text()).unwrap();
    let mut red = MaterialAsset::instance_of(FILE);
    red.values.insert("Repeat".into(), MaterialValue::Pair([4.0, 4.0]));
    write_safely(&desk.root.join(INSTANCE), red.to_text()).unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, INSTANCE);
    desk.draw(vec![], draw);
    desk
}

/// Clicks the tick box before a parameter's name.
fn tick(desk: &mut Desk, name: &str) {
    let drawn = desk.draw(vec![], draw);
    let rect = drawn.iter().find(|(text, _)| text == name).unwrap_or_else(|| panic!("no {name}: {drawn:?}")).1;
    let at = egui::pos2(rect.left() - 12.0, rect.center().y);
    desk.draw(vec![egui::Event::PointerMoved(at)], draw);
    for down in [true, false] {
        desk.press(at, down, draw);
    }
    desk.draw(vec![], draw);
}

/// An instance shows its parent and its parent's parameters, each with a tick box: ticked,
/// its own value is written; unticked, the parent's is shown and it's taken out.
#[test]
fn an_instance_shows_its_parent_and_ticks_the_values_it_changes() {
    use nos_engine::material::MaterialValue;
    let mut desk = instance_desk("material_instance");
    for what in ["PARENT", "PARAMETERS", "Parent", "Tint", "Repeat", "Brick", "TEXTURE MEMORY", "USED BY"] {
        assert!(says(&mut desk, what), "{what}");
    }
    for not in ["COLOUR AND TEXTURE", "GLOW", "Add Parameter"] {
        assert!(!says(&mut desk, not), "{not}: an instance has only its parent's parameters");
    }
    let instance = |desk: &Desk| MaterialAsset::load(&desk.root.join(INSTANCE)).unwrap();
    tick(&mut desk, "Tint");
    assert_eq!(instance(&desk).values.get("Tint"), Some(&MaterialValue::Colour([1.0, 0.0, 0.0, 1.0])), "ticked: the parent's value, its own now");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Edit Parameter Values"));
    tick(&mut desk, "Repeat");
    assert!(!instance(&desk).values.contains_key("Repeat"), "unticked: its parent's again");
    let root = desk.root.clone();
    undo_or_redo_in(desk.app.world_mut(), &root, false);
    assert_eq!(instance(&desk).values.get("Repeat"), Some(&MaterialValue::Pair([4.0, 4.0])), "undone");
    // Its preview shows it, as a plain one's does.
    let look = desk.state().materials.open[0].look;
    assert_eq!(desk.app.world().get::<ModelLook>(look).unwrap().materials, BTreeMap::from([(SHAPE_SLOT.to_owned(), INSTANCE.to_owned())]));
    // A plain one names its parameters.
    open_in(desk.app.world_mut(), &root, FILE);
    for what in ["PARAMETERS", "Add Parameter", "COLOUR AND TEXTURE"] {
        assert!(says(&mut desk, what), "{what}");
    }
}

/// New Instance (Assets' right click, the tab's bar): beside its parent, a free name; a
/// parent that would come round to it again is a loop.
#[test]
fn new_instances_sit_beside_their_parents_and_loops_are_found() {
    let desk = instance_desk("material_new_instance");
    let root = desk.root.clone();
    let first = crate::content::new_instance_asset(&root, FILE).unwrap();
    let second = crate::content::new_instance_asset(&root, FILE).unwrap();
    assert_eq!((first.as_str(), second.as_str()), ("Materials/Brick Instance.material.ron", "Materials/Brick Instance2.material.ron"));
    assert_eq!(MaterialAsset::load(&root.join(&first)).unwrap(), MaterialAsset::instance_of(FILE));
    let world = desk.app.world();
    let parent = parent_of(world, &root, INSTANCE, &MaterialAsset::load(&root.join(INSTANCE)).unwrap()).unwrap();
    assert!(parent.trouble.is_none() && parent.material.colour == [1.0, 0.0, 0.0, 1.0]);
    // The brick made an instance of its own instance.
    let looped = parent_of(world, &root, FILE, &MaterialAsset::instance_of(INSTANCE)).unwrap();
    assert_eq!(looped.trouble, Some(ParentTrouble::Loop(vec![FILE.to_owned(), INSTANCE.to_owned(), FILE.to_owned()])));
}

/// The brick open on a screen wide enough for its preview, blocks and settings side by side.
fn wide(test: &str) -> Desk {
    let mut desk = desk(test);
    desk.screen = egui::vec2(1600.0, 1000.0);
    desk.draw(vec![], draw);
    desk
}

fn blocks_of(desk: &mut Desk) -> nos_engine::material::graph::MaterialGraph {
    desk.state().materials.open[0].now.graph.clone().expect("built from blocks")
}

/// A right or left click at `at`.
fn click_at(desk: &mut Desk, at: egui::Pos2, button: egui::PointerButton) {
    desk.draw(vec![egui::Event::PointerMoved(at)], draw);
    for pressed in [true, false] {
        desk.draw(vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers: default() }], draw);
    }
    desk.draw(vec![], draw);
}

/// A drag with the left button from `from` to `to`.
fn drag(desk: &mut Desk, from: egui::Pos2, to: egui::Pos2) {
    desk.press(from, true, draw);
    for step in 1..=4 {
        desk.draw(vec![egui::Event::PointerMoved(from + (to - from) * step as f32 / 4.0)], draw);
    }
    desk.press(to, false, draw);
    desk.draw(vec![], draw);
}

/// Where the middle of the pin is whose name is `name` (an input's: its name is beside it on
/// its right), the last drawn of that name.
fn input_pin(desk: &mut Desk, name: &str) -> egui::Pos2 {
    let zoom = desk.state().materials.open[0].blocks.zoom();
    let drawn = desk.draw(vec![], draw);
    let rect = drawn.iter().rev().find(|(text, _)| text == name).unwrap_or_else(|| panic!("no {name}: {drawn:?}")).1;
    egui::pos2(rect.left() - 10.0 * zoom, rect.center().y)
}

/// The middle of a one-output block's output, by its title.
fn output_pin(desk: &mut Desk, title: &str) -> egui::Pos2 {
    let zoom = desk.state().materials.open[0].blocks.zoom();
    let drawn = desk.draw(vec![], draw);
    let rect = drawn.iter().rev().find(|(text, _)| text == title).unwrap_or_else(|| panic!("no {title}: {drawn:?}")).1;
    egui::pos2(rect.left() - 10.0 * zoom + 150.0 * zoom, rect.center().y + (34.0 - 12.0) * zoom)
}

#[test]
fn use_blocks_builds_it_from_blocks_that_draw_it_as_it_was() {
    let mut desk = wide("material_use_blocks");
    assert!(!says(&mut desk, "Output"));
    desk.click(&format!("{}  Use Blocks", icons::GRAPH), draw);
    let blocks = blocks_of(&mut desk);
    assert!(blocks.compile().is_usable());
    for what in ["Output", "Texture", "Multiply", "Colour", "UV", "BLOCK", "Click a block to see its settings here. Right-click the graph to add one"] {
        assert!(says(&mut desk, what), "{what}");
    }
    // Its colour, texture, tiling and glow are its blocks' now: their rows gone.
    for gone in ["COLOUR AND TEXTURE", "TILING AND MOVEMENT", "GLOW"] {
        assert!(!says(&mut desk, gone), "{gone}");
    }
    assert!(says(&mut desk, "SEE-THROUGH AND CUT-OUT") && says(&mut desk, "PS2 LOOK"));
    assert!(says(&mut desk, "brick.png (missing)"), "its blocks' texture's memory");
    assert_eq!(file(&desk).graph, Some(blocks.clone()), "written");
    assert_eq!(file(&desk).textures(), [Some("Textures/brick.png".to_owned())]);
    assert_eq!(desk.state().materials.steps().0.as_deref(), Some("Use Blocks"));
    let root = desk.root.clone();
    undo_or_redo_in(desk.app.world_mut(), &root, false);
    assert!(file(&desk).graph.is_none() && file(&desk).texture.is_some(), "undone");
    undo_or_redo_in(desk.app.world_mut(), &root, true);
    assert_eq!(file(&desk).graph, Some(blocks));
}

#[test]
fn blocks_are_added_joined_chosen_and_taken_away_in_the_graph() {
    let mut desk = wide("material_edit_blocks");
    desk.click(&format!("{}  Use Blocks", icons::GRAPH), draw);
    // A right click on the empty graph: the blocks to add there.
    let output = desk.place_of("Output", draw);
    let empty = output + egui::vec2(0.0, 260.0);
    click_at(&mut desk, empty, egui::PointerButton::Secondary);
    for what in ["INPUTS", "VALUES", "MATHS", "Moving UV", "Camera Distance", "Facing Camera", "Mix"] {
        assert!(says(&mut desk, what), "{what}");
    }
    desk.click("Noise", draw);
    let graph = blocks_of(&mut desk);
    let noise = graph.blocks.iter().find(|b| b.kind.name() == "Noise").expect("added").id;
    assert_eq!(desk.state().materials.open[0].blocks.selected, Some(noise), "chosen: its settings at the side");
    assert!(says(&mut desk, "Size") && file(&desk).graph.is_some_and(|g| g.block(noise).is_some()), "written");
    assert_eq!(desk.state().materials.steps().0.as_deref(), Some("Add Block"));
    // Its output dragged to the Output's Glow: joined.
    let (from, to) = (output_pin(&mut desk, "Noise"), input_pin(&mut desk, "Glow"));
    drag(&mut desk, from, to);
    let joined = |desk: &mut Desk| blocks_of(desk).lines.iter().any(|line| line.from == noise && line.to == 0 && line.input == 1);
    assert!(joined(&mut desk), "{:?}", blocks_of(&mut desk).lines);
    assert_eq!(desk.state().materials.steps().0.as_deref(), Some("Join Blocks"));
    assert!(file(&desk).graph.is_some_and(|g| g.compile().is_usable()));
    // Alt+click on the pin: its lines gone.
    desk.modifiers = egui::Modifiers::ALT;
    let pin = input_pin(&mut desk, "Glow");
    click_at(&mut desk, pin, egui::PointerButton::Primary);
    desk.modifiers = egui::Modifiers::NONE;
    assert!(!joined(&mut desk));
    assert_eq!(desk.state().materials.steps().0.as_deref(), Some("Break Lines"));
    // A mistake: said under its block and in its settings.
    let uv = blocks_of(&mut desk).blocks.iter().find(|b| b.kind.name() == "UV").map(|b| b.id);
    let mut graph = blocks_of(&mut desk);
    let uv = uv.unwrap_or_else(|| graph.add(nos_engine::material::graph::BlockKind::Uv { tiling: [1.0; 2] }, [0.0; 2]));
    graph.join(uv, 0, 0, 2);
    desk.state().materials.open[0].now.graph = Some(graph);
    assert!(says(&mut desk, "Its See-through takes a number, not a UV (two numbers)"));
    // Chosen with a click, taken away with Delete; the Output stays.
    let title = desk.place_of("Noise", draw);
    click_at(&mut desk, title, egui::PointerButton::Primary);
    assert_eq!(desk.state().materials.open[0].blocks.selected, Some(noise));
    desk.draw(vec![egui::Event::Key { key: egui::Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: default() }], draw);
    desk.draw(vec![], draw);
    assert!(blocks_of(&mut desk).block(noise).is_none() && file(&desk).graph.is_some_and(|g| g.block(noise).is_none()));
    assert_eq!(desk.state().materials.steps().0.as_deref(), Some("Remove Block"));
    desk.state().materials.open[0].blocks.selected = Some(0);
    desk.draw(vec![egui::Event::Key { key: egui::Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: default() }], draw);
    assert!(blocks_of(&mut desk).block(0).is_some(), "the Output stays");
}

#[test]
fn a_blocks_parameter_is_its_instances_to_change() {
    use nos_engine::material::{graph::BlockKind, MaterialValue};
    let mut desk = wide("material_block_parameter");
    let mut parent = MaterialAsset::default().with_blocks();
    let graph = parent.graph.as_mut().unwrap();
    let number = graph.add(BlockKind::Number { value: 2.0 }, [0.0; 2]);
    graph.block_mut(number).unwrap().parameter = Some("Brightness".into());
    graph.join(number, 0, 0, 1);
    write_safely(&desk.root.join("Materials/Glowing.material.ron"), parent.to_text()).unwrap();
    write_safely(&desk.root.join("Materials/Dim.material.ron"), MaterialAsset::instance_of("Materials/Glowing.material.ron").to_text()).unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, "Materials/Glowing.material.ron");
    // Named on its block, and listed in Parameters.
    desk.state().materials.open[1].blocks.selected = Some(number);
    for what in ["Number  ·  Brightness", "Parameter", "Named on its blocks: Brightness", "Value"] {
        assert!(says(&mut desk, what), "{what}");
    }
    open_in(desk.app.world_mut(), &root, "Materials/Dim.material.ron");
    assert!(says(&mut desk, "Brightness"), "its parent's block's parameter, with a tick box");
    let dim = MaterialAsset::load(&root.join("Materials/Dim.material.ron")).unwrap();
    assert!(dim.values.is_empty());
    let drawn = dim.resolve("Materials/Dim.material.ron", |path| MaterialAsset::load(&root.join(path)).map_or(Found::Missing, Found::Read)).unwrap();
    assert_eq!(drawn.material.value_of("Brightness"), Some(MaterialValue::Number(2.0)), "its parent's until ticked");
    // Ticked: its own, written, and drawn with its own once changed.
    tick(&mut desk, "Brightness");
    let mut ticked = MaterialAsset::load(&root.join("Materials/Dim.material.ron")).unwrap();
    assert_eq!(ticked.values.get("Brightness"), Some(&MaterialValue::Number(2.0)));
    ticked.values.insert("Brightness".into(), MaterialValue::Number(0.5));
    let drawn = ticked.resolve("Materials/Dim.material.ron", |path| MaterialAsset::load(&root.join(path)).map_or(Found::Missing, Found::Read)).unwrap();
    assert_eq!(drawn.material.value_of("Brightness"), Some(MaterialValue::Number(0.5)));
    let compiled = drawn.material.drawn_graph().expect("its parent's blocks");
    assert!(compiled.values.contains(&[0.5, 0.0, 0.0, 0.0]) && !compiled.values.contains(&[2.0, 0.0, 0.0, 0.0]), "the value the shader is given");
}

const GROUP: &str = "Materials/Flicker.blocks.ron";

/// A block group taking a Speed and giving it on, and the brick's blocks using it, open in
/// the tab.
fn group_desk(test: &str) -> Desk {
    use nos_engine::material::graph::{BlockKind, Width};
    let mut desk = wide(test);
    let mut group = MaterialGraph::new_of(MaterialKind::BlockGroup);
    group.block_mut(0).unwrap().kind = BlockKind::GroupInput { name: "Speed".into(), takes: Width::Number };
    group.block_mut(1).unwrap().kind = BlockKind::GroupOutput { name: "Flicker".into() };
    let file = MaterialAsset { kind: MaterialKind::BlockGroup, graph: Some(group), ..default() };
    write_safely(&desk.root.join(GROUP), file.to_text()).unwrap();
    desk.click(&format!("{}  Use Blocks", icons::GRAPH), draw);
    let mut graph = blocks_of(&mut desk);
    let uses = graph.add(BlockKind::Group { file: GROUP.into() }, [0.0, 400.0]);
    graph.join(uses, 0, 0, 1);
    desk.state().materials.open[0].now.graph = Some(graph);
    desk.state().materials.open[0].blocks.selected = Some(uses);
    desk.draw(vec![], draw);
    desk
}

#[test]
fn a_block_group_is_made_in_assets_and_is_a_group_blocks_pins() {
    let desk = Desk::new("material_new_group");
    let root = desk.root.clone();
    let made = crate::content::new_block_group_asset(&root, "Materials").unwrap();
    assert_eq!(made, "Materials/New Block Group.blocks.ron");
    assert_eq!(crate::content::kind_of(&made), ContentKind::BlockGroup);
    assert_eq!(shown_name(&made, Some(ContentKind::BlockGroup)), "New Block Group");
    let file = MaterialAsset::load(&root.join(&made)).unwrap();
    assert_eq!((file.kind, file.graph.map(|graph| graph.blocks.len())), (MaterialKind::BlockGroup, Some(2)), "an input going out as it came");
    assert!(crate::content::new_block_group_asset(&root, "levels").is_err(), "a fixed folder");

    // Used by a material: a Group block with its pins, and its file to choose and open.
    let mut desk = group_desk("material_group_used");
    for what in ["Group  ·  Flicker", "Speed", "Flicker", "Group", "Open"] {
        assert!(says(&mut desk, what), "{what}");
    }
    let now = desk.state().materials.open[0].now.clone();
    let compiled = compiled_of(desk.app.world(), &desk.root, FILE, &now);
    assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
    let uses = desk.state().materials.open[0].blocks.selected.unwrap();
    let pins = &compiled.pins[&uses];
    assert_eq!((pins.inputs[0].name.as_str(), pins.outputs[0].name.as_str()), ("Speed", "Flicker"), "its group's");
    // A group that isn't there: said on its block.
    std::fs::remove_file(desk.root.join(GROUP)).unwrap();
    assert!(says(&mut desk, "can't be read"), "said under its block");
    // Opened, a group has its blocks and no Kind, Output or New Instance.
    let root = desk.root.clone();
    let made = crate::content::new_block_group_asset(&root, "Materials").unwrap();
    open_in(desk.app.world_mut(), &root, &made);
    for what in ["Group Input  ·  In", "Group Output  ·  Out"] {
        assert!(says(&mut desk, what), "{what}");
    }
    assert!(!says(&mut desk, "Kind") && !says(&mut desk, "SEE-THROUGH AND CUT-OUT"));
    let output = desk.place_of("Group Output  ·  Out", draw);
    click_at(&mut desk, output + egui::vec2(0.0, 300.0), egui::PointerButton::Secondary);
    let drawn = desk.draw(vec![], draw);
    let listed = |name: &str| drawn.iter().any(|(text, _)| text == name);
    assert!(listed("Group Input") && listed("Screen Colour") && !listed("Output"), "a group's blocks to add: {drawn:?}");
}

#[test]
fn a_materials_kind_makes_it_a_screen_effect_or_a_widget() {
    let mut desk = wide("material_kinds");
    assert!(says(&mut desk, "Kind") && says(&mut desk, "Surface"));
    desk.click("Surface", draw);
    desk.click("Screen Effect", draw);
    desk.draw(vec![], draw);
    let now = file(&desk);
    assert_eq!(now.kind, MaterialKind::ScreenEffect, "written");
    assert!(now.graph.is_some_and(|graph| graph.compile_as(MaterialKind::ScreenEffect).is_usable()), "its blocks, the screen as it is");
    assert_eq!(desk.state().materials.steps().0.as_deref(), Some("Change Kind"));
    // Previewed over the shape's picture; only blocks make it.
    let look = desk.state().materials.open[0].look;
    assert_eq!(desk.app.world().get::<ModelLook>(look).unwrap().effects, [FILE]);
    for gone in ["COLOUR AND TEXTURE", "SEE-THROUGH AND CUT-OUT", "PS2 LOOK", "Use Blocks"] {
        assert!(!says(&mut desk, gone), "{gone}");
    }
    assert!(says(&mut desk, "Screen Colour"));
    // The add menu has only what a screen effect can have.
    let output = desk.place_of("Output", draw);
    click_at(&mut desk, output + egui::vec2(0.0, 300.0), egui::PointerButton::Secondary);
    let drawn = desk.draw(vec![], draw);
    let listed = |name: &str| drawn.iter().any(|(text, _)| text == name);
    assert!(listed("Code") && listed("Group") && !listed("Vertex Colour") && !listed("Group Input"), "{drawn:?}");
    desk.draw(vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: default() }], draw);
    // A widget: no screen effect over it.
    desk.state().materials.open[0].now.kind = MaterialKind::Widget;
    desk.draw(vec![], draw);
    assert!(desk.app.world().get::<ModelLook>(look).unwrap().effects.is_empty());
    assert!(says(&mut desk, "Opacity"), "a widget's Output");
}

#[test]
fn a_code_blocks_inputs_result_and_mistakes_are_in_its_settings() {
    use nos_engine::material::graph::{BlockKind, Width};
    let mut desk = wide("material_code");
    desk.click(&format!("{}  Use Blocks", icons::GRAPH), draw);
    let mut graph = blocks_of(&mut desk);
    let code = graph.add(BlockKind::Code { code: "return a * 2.0;".into(), inputs: vec!["a".into()], gives: Width::Number }, [0.0, 400.0]);
    graph.join(code, 0, 0, 1);
    desk.state().materials.open[0].now.graph = Some(graph);
    desk.state().materials.open[0].blocks.selected = Some(code);
    for what in ["Inputs", &format!("{}  Add Input", icons::PLUS), "Gives", "Number", "Code"] {
        assert!(says(&mut desk, what), "{what}");
    }
    desk.click(&format!("{}  Add Input", icons::PLUS), draw);
    let inputs = |desk: &mut Desk| match &blocks_of(desk).block(code).unwrap().kind {
        BlockKind::Code { inputs, .. } => inputs.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(inputs(&mut desk), ["a", "b"], "a name of its own");
    assert!(says(&mut desk, "b"), "its pin");
    // Code that would break the shader: said under it, and drawn from its settings.
    let mut graph = blocks_of(&mut desk);
    graph.block_mut(code).unwrap().kind = BlockKind::Code { code: "return a; } fn evil() {".into(), inputs: vec!["a".into()], gives: Width::Number };
    desk.state().materials.open[0].now.graph = Some(graph);
    let drawn = desk.draw(vec![], draw);
    assert!(drawn.iter().any(|(text, _)| text.contains("Its code")), "{drawn:?}");
}

/// An instance is of its parent's kind: one of a screen effect is offered as a screen
/// effect, not on meshes, and previewed as one.
#[test]
fn an_instance_of_a_screen_effect_is_a_screen_effect() {
    let mut desk = wide("material_effect_instance");
    let (effect, instance) = ("Materials/Grey.material.ron", "Materials/Grey Soft.material.ron");
    let grey = MaterialAsset { kind: MaterialKind::ScreenEffect, graph: Some(MaterialGraph::new_of(MaterialKind::ScreenEffect)), ..default() };
    write_safely(&desk.root.join(effect), grey.to_text()).unwrap();
    write_safely(&desk.root.join(instance), MaterialAsset::instance_of(effect).to_text()).unwrap();
    let mut content = crate::content::Content::default();
    content.scan(&desk.root);
    let effects = content.materials_of(&[MaterialKind::ScreenEffect]);
    assert!(effects.contains(&effect.to_owned()) && effects.contains(&instance.to_owned()), "{effects:?}");
    let on_meshes = content.materials_of(&[MaterialKind::Surface, MaterialKind::Widget]);
    assert!(!on_meshes.contains(&instance.to_owned()) && on_meshes.contains(&FILE.to_owned()), "{on_meshes:?}");
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, instance);
    desk.draw(vec![], draw);
    let look = desk.state().materials.open.iter().find(|one| one.path == instance).unwrap().look;
    assert_eq!(desk.app.world().get::<ModelLook>(look).unwrap().effects, [instance], "previewed over the shape");
}

/// Its colour's picker stays open on it (the tab's), and what's picked is written.
#[test]
fn its_colour_picker_stays_open_and_what_is_picked_is_written() {
    let mut desk = desk("material_colour");
    desk.screen = egui::vec2(700.0, 1000.0);
    // The tab, then the picker's end of the frame, as the editor runs them; `change`
    // first. Gives the picker after it.
    let frame = |desk: &mut Desk, change: &dyn Fn(&egui::Context, &mut Option<crate::colour_picker::ColourPick>)| {
        let mut after = None;
        desk.draw(vec![], |ctx, world, root| {
            let mut pick = crate::colour_picker::current(ctx);
            change(ctx, &mut pick);
            crate::colour_picker::store(ctx, pick);
            draw(ctx, world, root);
            crate::colour_picker::end_now(ctx, None, false, None, [false; 2], 0);
            after = crate::colour_picker::current(ctx);
        });
        after
    };
    frame(&mut desk, &|ctx, _| crate::colour_picker::open_of(ctx, "material file colour"));
    let pick = frame(&mut desk, &|_, _| {}).expect("still open a frame later");
    assert_eq!(pick.owner, Some(crate::colour_picker::Owner::Asset(egui::Id::new((PANEL, FILE)))));
    frame(&mut desk, &|_, pick| pick.as_mut().unwrap().set_colour([0.0, 1.0, 0.0, 1.0]));
    frame(&mut desk, &|_, _| {});
    assert_eq!(file(&desk).colour[..3], [0.0, 1.0, 0.0]);
}

/// A material's Physics Material is chosen in its Physics section; an instance has its
/// parent's, greyed, until its tick box makes it its own (Unreal: a Material Instance's
/// Phys Material override), written in its file, undone as a step of its own.
#[test]
fn an_instance_has_its_parents_physics_material_until_it_ticks_its_own() {
    let mut desk = instance_desk("material_instance_physics");
    desk.screen = egui::vec2(700.0, 1100.0);
    let mut brick = MaterialAsset::load(&desk.root.join(FILE)).unwrap();
    brick.physics_material = Some("Physics/Wood.physmat.ron".into());
    write_safely(&desk.root.join(FILE), brick.to_text()).unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, FILE);
    for what in ["PHYSICS", "Physics Material", "Wood.physmat.ron"] {
        assert!(says(&mut desk, what), "a plain one: {what}");
    }
    open_in(desk.app.world_mut(), &root, INSTANCE);
    // Its parent's file is read by the time it's drawn again.
    let instance = |desk: &Desk| MaterialAsset::load(&desk.root.join(INSTANCE)).unwrap();
    for _ in 0..50 {
        if says(&mut desk, "Wood.physmat.ron") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(says(&mut desk, "PHYSICS") && says(&mut desk, "Wood.physmat.ron"), "its parent's, shown");
    assert_eq!(instance(&desk).physics_material, None);
    tick(&mut desk, "Physics Material");
    assert_eq!(instance(&desk).physics_material.as_deref(), Some("Physics/Wood.physmat.ron"), "ticked: its own now, starting as its parent's");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Physics Material"));
    tick(&mut desk, "Physics Material");
    assert_eq!(instance(&desk).physics_material, None, "unticked: its parent's again");
}
