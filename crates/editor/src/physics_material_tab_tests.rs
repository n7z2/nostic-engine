use std::path::PathBuf;

use bevy::window::WindowFocused;
use nos_engine::{
    actor::DataAssets,
    physics::material::PhysicsMaterials,
    prelude::*,
    testing::test_app_with,
};

use super::*;
use crate::{history::EditorHistory, menu};

const PATH: &str = "Physics/Oak.physmat.ron";

const OAK: &str = "(friction: 0.8, bounciness: 0.1, surface: \"Wood\")";

/// An editor with assets of its own, their physics material, and the surface types Wood and
/// Carpet.
struct Editor {
    app: App,
    root: PathBuf,
    ctx: egui::Context,
    time: f64,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Editor {
    fn new(test: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nos_physics_material_tab_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut app = test_app_with(60.0, |_: &mut App| {});
        app.insert_state(EngineMode::Editing).init_resource::<EditorState>().init_resource::<EditorHistory>();
        app.init_resource::<CurrentLevel>().init_resource::<Events<WindowFocused>>();
        app.insert_resource(SurfaceTypes { names: vec!["Wood".into(), "Carpet".into()] });
        crate::data_assets::build(&mut app);
        app.world_mut().resource_mut::<DataAssets>().read_from(&root);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let editor = Self { app, root, ctx, time: 0.0 };
        editor.write(OAK);
        editor
    }

    fn write(&self, text: &str) {
        write_safely(&self.root.join(PATH), text).unwrap();
    }

    /// The physics material as its file says.
    fn file(&self) -> PhysicsMaterial {
        PhysicsMaterial::load(&self.root.join(PATH)).unwrap()
    }

    fn open_ones(&mut self) -> Mut<'_, OpenPhysicsMaterials> {
        self.app.world_mut().resource_mut::<EditorState>().map_unchanged(|state| &mut state.data.physics_materials)
    }

    fn now(&mut self) -> PhysicsMaterial {
        self.open_ones().open[0].now.clone()
    }

    /// Opened as a double click in Assets opens it.
    fn open(&mut self) {
        crate::content::open_asset(self.app.world_mut(), PATH);
        assert_eq!(self.open_ones().open.len(), 1);
        self.draw(vec![]);
    }

    fn undo_label(&mut self) -> Option<String> {
        self.app.world().resource::<EditorState>().data.now().undo
    }

    fn toasts(&self) -> Vec<String> {
        self.app.world().resource::<EditorState>().toasts.list().iter().map(|t| format!("{} {}", t.text, t.sub_text)).collect()
    }

    /// Draws the tab, `events` coming in; gives what's written in it and where.
    fn draw(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        self.time += 0.02;
        let input = egui::RawInput { events, screen_rect: Some(screen), time: Some(self.time), ..default() };
        let (ctx, root) = (self.ctx.clone(), self.root.clone());
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, self.app.world_mut(), &root));
        });
        written(&output)
    }

    fn says(&mut self, what: &str) -> bool {
        self.draw(vec![]).iter().any(|(text, _)| text.contains(what))
    }

    fn press(&mut self, at: egui::Pos2, pressed: bool) {
        self.draw(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
    }

    /// A click on the last text `what` drawn.
    fn click(&mut self, what: &str) {
        let drawn = self.draw(vec![]);
        let at = drawn.iter().rev().find(|(text, _)| text == what).unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
        self.time += 0.5;
        self.draw(vec![egui::Event::PointerMoved(at)]);
        self.press(at, true);
        self.press(at, false);
        self.draw(vec![]);
    }

    /// A command of the menus or its keys, as the menu runs it.
    fn command(&mut self, command: MenuCommand) {
        menu::run(self.app.world_mut(), command);
        self.draw(vec![]);
    }
}

fn written(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
        egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
        _ => None,
    };
    output.shapes.iter().filter_map(text).collect()
}

#[test]
fn opened_from_assets_its_settings_are_rows_and_dropdowns_each_change_a_step_then_saved() {
    let mut e = Editor::new("open");
    e.open();
    assert!(e.says("Physics material  ·  Wood  ·  Physics/Oak.physmat.ron"));
    for row in ["PHYSICS", "Friction", "Friction Combine", "Bounciness", "Bounciness Combine", "SURFACE", "Surface Type", "Wood"] {
        assert!(e.says(row), "{row}");
    }
    assert!(!e.says("isn't one of the game's surface types"), "Wood is one");
    // Bounciness Combine's dropdown (the last Average drawn), then Max in it.
    e.click("Average");
    e.click("Max");
    assert_eq!(e.now().bounciness_combine, Combine::Max);
    assert_eq!(e.undo_label().as_deref(), Some("Change Bounciness Combine"));
    assert!(e.says("Oak*"), "unsaved");
    // The Surface Type dropdown: Default and the game's.
    e.click("Wood");
    assert!(e.says("Default") && e.says("Carpet"));
    e.click("Carpet");
    assert_eq!(e.now().surface, "Carpet");
    assert_eq!(e.undo_label().as_deref(), Some("Change Surface Type"));
    e.click("Carpet");
    e.click("Default");
    assert_eq!(e.now().surface, "", "Default is written as none");
    e.command(MenuCommand::Undo);
    assert_eq!(e.now().surface, "Carpet");
    e.command(MenuCommand::SaveData);
    assert_eq!(e.file(), PhysicsMaterial { friction: 0.8, bounciness: 0.1, bounciness_combine: Combine::Max, surface: "Carpet".into(), ..default() });
    assert!(!e.says("Oak*"));
    e.command(MenuCommand::Undo);
    e.command(MenuCommand::Undo);
    assert_eq!(e.now(), PhysicsMaterial::from_text(OAK).unwrap(), "back to as it was opened");
}

#[test]
fn a_surface_type_not_of_the_games_is_shown_as_written_with_a_warning() {
    let mut e = Editor::new("unlisted");
    e.write("(surface: \"Wod\")");
    e.open();
    assert!(e.says("Wod"));
    assert!(e.says("\"Wod\" isn't one of the game's surface types (Project Settings > Physics)"));
    assert_eq!(e.now().surface, "Wod", "drawing changes nothing");
    let mut near = Editor::new("capitals");
    near.write("(surface: \"wood\")");
    near.open();
    assert!(near.says("\"wood\" differs from Wood only in capitals"), "game code is told it as written");
    e.app.world_mut().insert_resource(SurfaceTypes::default());
    e.click("Wod");
    assert!(e.says("The game's own are made in\nProject Settings > Physics"), "none of the game's yet");
}

#[test]
fn a_file_changed_outside_is_read_again_or_asked_about_and_closing_asks() {
    let mut e = Editor::new("outside");
    e.open();
    let changed = OAK.replace("0.8", "0.6");
    e.write(&changed);
    e.open_ones().open[0].stamp = None;
    let root = e.root.clone();
    assert!(e.open_ones().open[0].look_now(&root), "taken over, nothing being unsaved");
    assert_eq!(e.now().friction, 0.6);
    assert_eq!(e.undo_label().as_deref(), Some("Change of the File"));
    // With unsaved changes here, the person chooses.
    e.click("Average");
    e.click("Min");
    e.write(OAK);
    e.open_ones().open[0].stamp = None;
    assert!(!e.open_ones().open[0].look_now(&root));
    assert!(e.says("Its file was changed outside the editor"));
    e.command(MenuCommand::SaveData);
    assert!(e.toasts().iter().any(|toast| toast.contains("choose which to keep in the Physics Material tab")), "not written over");
    e.click("Use the File's");
    assert_eq!(e.now(), PhysicsMaterial::from_text(OAK).unwrap());
    // Closed with unsaved changes, it asks.
    e.click("Average");
    e.click("Min");
    e.click(icons::X);
    assert_eq!(e.open_ones().closing.as_deref(), Some(PATH));
    assert!(e.says("Save the changes to Oak?"));
    e.click("Don't save");
    assert!(e.open_ones().open.is_empty() && e.open_ones().closing.is_none());
    assert_eq!(e.file(), PhysicsMaterial::from_text(OAK).unwrap());
}

#[test]
fn play_reads_it_as_it_is_here_and_each_change_while_playing() {
    let mut e = Editor::new("play");
    e.open();
    e.click("Average");
    e.click("Max");
    e.app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    nos_engine::testing::run(&mut e.app, 0.05);
    let played = |e: &Editor| {
        let materials = e.app.world().resource::<PhysicsMaterials>();
        materials.number_of(PATH).and_then(|number| materials.get(number)).map(|(_, material)| material.clone())
    };
    assert_eq!(played(&e).map(|m| m.bounciness_combine), Some(Combine::Max), "unsaved, as it is here");
    assert!(e.says("The game sees changes here as they're made"));
    e.click("Wood");
    e.click("Carpet");
    nos_engine::testing::run(&mut e.app, 0.05);
    assert_eq!(played(&e).map(|m| m.surface), Some("Carpet".into()), "read again at once");
    // Closed without saving, the game has what's saved again.
    e.click(icons::X);
    e.click("Don't save");
    nos_engine::testing::run(&mut e.app, 0.05);
    assert_eq!(played(&e), Some(PhysicsMaterial::from_text(OAK).unwrap()), "as saved");
    nos_engine::testing::stop(&mut e.app);
}

#[test]
fn a_new_physics_material_is_made_in_assets_as_a_physics_objects_own() {
    let e = Editor::new("new");
    let path = new_asset(&e.root, "Physics").unwrap();
    assert_eq!(path, "Physics/New Physics Material.physmat.ron");
    assert_eq!(PhysicsMaterial::load(&e.root.join(&path)).unwrap(), PhysicsMaterial::default());
    let again = new_asset(&e.root, "Physics").unwrap();
    assert_eq!(again, "Physics/New Physics Material2.physmat.ron", "a name of its own, its ending kept");
    assert_eq!(crate::content::kind_of(&again), ContentKind::PhysicsMaterial);
    assert_eq!(shown_name(PATH, Some(ContentKind::PhysicsMaterial)), "Oak");
    assert_eq!(crate::content::split_ending("Oak.physmat.ron"), ("Oak", ".physmat.ron"), "renamed, it stays a physics material");
    assert!(new_asset(&e.root, "levels").is_err(), "not where levels go");
}

#[test]
fn an_undo_step_is_named_for_the_setting_changed() {
    let oak = PhysicsMaterial::from_text(OAK).unwrap();
    assert_eq!(change_label(&oak, &PhysicsMaterial { friction: 0.2, ..oak.clone() }), "Change Friction");
    assert_eq!(change_label(&oak, &PhysicsMaterial { bounciness: 0.5, ..oak.clone() }), "Change Bounciness");
    assert_eq!(change_label(&oak, &PhysicsMaterial { friction_combine: Combine::Min, ..oak.clone() }), "Change Friction Combine");
    assert_eq!(change_label(&oak, &PhysicsMaterial::default()), "Change Physics Material", "several at once (Paste All)");
}

/// A surface type renamed in Project Settings > Physics: the physics materials of it are
/// renamed with it, their files and the open ones (as saved and as shown, unsaved changes
/// kept, undo steps too), and it's said; another's left as it was.
#[test]
fn a_surface_type_renamed_is_renamed_in_its_physics_materials_open_or_not() {
    let mut e = Editor::new("rename");
    write_safely(&e.root.join("Physics/Pine.physmat.ron"), "(surface: \"wood\")").unwrap();
    write_safely(&e.root.join("Physics/Rug.physmat.ron"), "(surface: \"Carpet\")").unwrap();
    e.open();
    // An unsaved change of its own, which stays.
    e.click("Average");
    e.click("Max");
    e.app.world_mut().resource_mut::<SurfaceTypes>().names[0] = "Timber".into();
    follow_surface_rename(e.app.world_mut(), "Wood", "Timber");
    let one = &e.open_ones().open[0];
    assert_eq!((one.now.surface.as_str(), one.saved.surface.as_str(), one.now.bounciness_combine), ("Timber", "Timber", Combine::Max));
    assert!(one.undo.iter().all(|step| step.was.surface == "Timber"), "undo doesn't bring the old name back");
    assert_eq!(e.file().surface, "Timber");
    assert_eq!(PhysicsMaterial::load(&e.root.join("Physics/Pine.physmat.ron")).unwrap().surface, "Timber", "capitals not counting");
    assert_eq!(std::fs::read_to_string(e.root.join("Physics/Rug.physmat.ron")).unwrap(), "(surface: \"Carpet\")", "another's");
    assert!(e.toasts().iter().any(|toast| toast.contains("Surface type Wood renamed Timber in 2 physics materials")), "{:?}", e.toasts());
    assert!(!e.says("isn't one of the game's surface types"), "one of them still");
    let root = e.root.clone();
    assert!(!e.open_ones().open[0].look_now(&root) && e.open_ones().open[0].outside.is_none(), "not a change from outside");
    e.command(MenuCommand::SaveData);
    assert_eq!(e.file(), PhysicsMaterial { friction: 0.8, bounciness: 0.1, bounciness_combine: Combine::Max, surface: "Timber".into(), ..default() });
}

/// Default written in the game's list by hand isn't offered twice.
#[test]
fn default_in_the_list_by_hand_is_offered_once() {
    let mut e = Editor::new("default_twice");
    e.app.world_mut().insert_resource(SurfaceTypes { names: vec!["Wood".into(), "default".into()] });
    e.open();
    e.click("Wood");
    let drawn = e.draw(vec![]);
    let defaults = drawn.iter().filter(|(text, _)| text.eq_ignore_ascii_case("default")).count();
    assert_eq!(defaults, 1, "{drawn:?}");
}
