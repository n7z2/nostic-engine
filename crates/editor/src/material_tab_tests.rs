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
    for what in ["COLOUR AND TEXTURE", "TILING AND MOVEMENT", "GLOW", "SEE-THROUGH AND CUT-OUT", "PS2 LOOK", "LIT PER PIXEL", "TEXTURE MEMORY", "USED BY"] {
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
    set_up(desk.app.world_mut(), Some("cube"), Some("pixel"));
    desk.draw(vec![], draw);
    let shown = desk.app.world().get::<ModelLook>(look).unwrap().clone();
    assert_eq!((shown.shape, shown.lighting), (Some(Shape::Cuboid { size: [0.8; 3] }), Some(LightingMethod::PerPixel)));
    assert!(says(&mut desk, "Per-pixel") && says(&mut desk, "Cube"));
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
