use nos_engine::{
    import::{settings_file, ModelPoint},
    widget::look::{ModelPart, ModelPlace},
};

use super::*;
use crate::import::tests::Desk;

const MAN: &str = "Meshes/Man.glb";

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

/// A man with a hand and a hat's place, open in the tab, and a chair.
fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    for file in [MAN, "Meshes/Chair.glb", "Meshes/wood.png"] {
        std::fs::write(desk.root.join(file), "x").unwrap();
    }
    show(&mut desk, MAN);
    desk
}

fn show(desk: &mut Desk, path: &str) {
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, path);
    let look = desk.state().models.shown().map(|one| one.look);
    desk.app.world_mut().entity_mut(look.unwrap()).insert(LookedAt { facts: Some(Arc::new(man())), ..default() });
    desk.draw(vec![], draw);
}

fn man() -> ModelFacts {
    let place = |name: &str, bone, on| ModelPlace { name: name.into(), bone, on, place: default() };
    let body = ModelPart { entity: Entity::PLACEHOLDER, name: "Body".into(), material: "Skin".into(), textures: vec![], triangles: 1234, vertices: 800 };
    ModelFacts { high: Vec3::new(0.5, 1.8, 0.3), triangles: 1234, parts: vec![body], places: vec![place("Body", false, None), place("Arm", true, None), place("Hand", true, Some(1))], ..default() }
}

fn file(desk: &Desk, path: &str) -> String {
    let text = std::fs::read_to_string(settings_file(&desk.root.join(path))).unwrap_or_default();
    text.split_whitespace().collect()
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

fn undo(desk: &mut Desk, redo: bool) {
    let root = desk.root.clone();
    import_settings::undo_or_redo_in(desk.app.world_mut(), &root, redo);
    desk.draw(vec![], draw);
}

fn type_in(desk: &mut Desk, text: &str) {
    desk.draw(vec![egui::Event::Text(text.into())], draw);
    let enter = |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: default() };
    desk.draw(vec![enter(true), enter(false)], draw);
    desk.draw(vec![], draw);
}

fn chosen(desk: &mut Desk) -> Option<Chosen> {
    desk.state().models.shown().unwrap().chosen.clone()
}

#[test]
fn points_are_added_named_copied_and_deleted_and_undo_takes_each_back() {
    let mut desk = desk("model_points");
    assert!(says(&mut desk, "1,234") && says(&mut desk, "0.50 × 1.80 × 0.30 m"));
    desk.click("Hand", draw);
    assert_eq!(chosen(&mut desk), Some(Chosen::Place("Hand".into())));
    desk.click(&format!("{}  Add Point", icons::PLUS), draw);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk, MAN), r#"(points:[(name:"Point",on:"Hand",),],)"#);
    // Its name is typed at once.
    type_in(&mut desk, "Torch");
    assert_eq!(file(&desk, MAN), r#"(points:[(name:"Torch",on:"Hand",),],)"#);
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Rename Point Point to Torch"));

    let act = |desk: &mut Desk, act: &dyn Fn(&mut OpenModel)| {
        act(&mut desk.state().models.open[0]);
        desk.draw(vec![], draw);
    };
    act(&mut desk, &|one| one.change_points(|points| points::duplicate(points, 0)));
    assert_eq!(chosen(&mut desk), Some(Chosen::Point(1)));
    assert!(file(&desk, MAN).contains(r#"(name:"Torch2",on:"Hand",)"#));
    act(&mut desk, &|one| one.change_points(|points| points::delete(points, 0)));
    assert_eq!(chosen(&mut desk), None);
    assert_eq!(file(&desk, MAN), r#"(points:[(name:"Torch2",on:"Hand",),],)"#);
    for left in [2, 1, 1, 0] {
        undo(&mut desk, false);
        assert_eq!(file(&desk, MAN).matches("name").count(), left);
    }
    undo(&mut desk, false); // nothing left
    undo(&mut desk, true);
    undo(&mut desk, true);
    assert_eq!(file(&desk, MAN), r#"(points:[(name:"Torch",on:"Hand",),],)"#);
    assert_eq!(desk.state().settings_steps(), (Some("Rename Point Point to Torch".into()), Some("Add Point Torch 2".into())));
}

#[test]
fn a_point_whose_bone_is_gone_stays_and_is_said() {
    let mut desk = Desk::new("model_missing");
    let text = r#"(points: [(name: "Torch", on: "Tail"), (name: "Hand", on: "Arm"), (name: "Hand")])"#;
    std::fs::write(desk.root.join(MAN), "x").unwrap();
    std::fs::write(settings_file(&desk.root.join(MAN)), text).unwrap();
    show(&mut desk, MAN);
    desk.state().models.open[0].chosen = Some(Chosen::Point(0));
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "Tail (missing)") && says(&mut desk, "it's kept, but nothing can be attached to it"));
    desk.state().models.open[0].chosen = Some(Chosen::Point(1));
    assert!(says(&mut desk, "has the name of a part of the file"));
    desk.state().models.open[0].chosen = Some(Chosen::Point(2));
    assert!(says(&mut desk, "two points named \"Hand\""));
    assert_eq!(std::fs::read_to_string(settings_file(&desk.root.join(MAN))).unwrap(), text, "only looked at");
}

#[test]
fn its_settings_are_those_of_the_import_settings_tab() {
    let mut desk = desk("model_settings");
    let root = desk.root.clone();
    desk.click("What's drawn", draw);
    desk.click("Box", draw);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk, MAN), "(collision:Box,)");
    // The same one, shown in both; the keys are the last clicked one's, the steps theirs.
    desk.draw(vec![], |ctx, world, root| {
        crate::import_settings::open(world, MAN);
        egui::CentralPanel::default().show(ctx, |ui| crate::import_settings::tab_in(ui, world, root));
    });
    assert_eq!(desk.state().models.with_keys(), None);
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Solid As"));
    undo(&mut desk, false);
    assert!(says(&mut desk, "What's drawn"));
    undo(&mut desk, true);
    assert!(says(&mut desk, "Box"));
    // Changed by another program, seen by both tabs: one step.
    std::fs::write(settings_file(&root.join(MAN)), "(scale: 2.0)").unwrap();
    for _ in 0..2 {
        desk.state().models.open[0].settings.look_soon();
        desk.draw(vec![], draw);
        desk.draw(vec![], |ctx, world, root| {
            world.resource_mut::<EditorState>().import_settings.look_soon();
            egui::CentralPanel::default().show(ctx, |ui| crate::import_settings::tab_in(ui, world, root));
        });
    }
    assert_eq!(desk.state().models.open[0].settings.model().scale, 2.0);
    undo(&mut desk, false);
    assert_eq!(file(&desk, MAN), "(collision:Box,)");
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Solid As"));
}

#[test]
fn several_are_open_and_follow_their_files() {
    let mut desk = desk("model_several");
    show(&mut desk, "Meshes/Chair.glb");
    show(&mut desk, MAN);
    show(&mut desk, "Meshes/Chair.glb");
    assert_eq!(desk.state().models.open.len(), 2);
    assert!(says(&mut desk, "Man") && says(&mut desk, "Chair"));
    let sizes = |desk: &mut Desk| {
        let looks: Vec<Entity> = desk.state().models.open.iter().map(|one| one.look).collect();
        looks.into_iter().map(|look| desk.app.world().get::<ModelLook>(look).unwrap().size != UVec2::ZERO).collect::<Vec<_>>()
    };
    assert_eq!(sizes(&mut desk), [false, true], "only the one shown is drawn");
    not_drawn(desk.app.world_mut());
    assert_eq!(sizes(&mut desk), [false, false]);
    assert_eq!(desk.state().models.with_keys(), None);

    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, "Meshes/wood.png");
    assert!(desk.said("Meshes/wood.png isn't a model") && desk.state().models.open.len() == 2);
    std::fs::rename(root.join("Meshes"), root.join("People")).unwrap();
    desk.state().models.open[1].tried = Some(MAN.into());
    follow_move(desk.app.world_mut(), "Meshes", "People");
    let look = desk.state().models.open[0].look;
    assert_eq!(desk.app.world().get::<ModelView>(look).unwrap().model, "People/Man.glb");
    close_deleted(desk.app.world_mut(), "People/Man.glb");
    assert!(desk.app.world().get_entity(look).is_err());
    assert_eq!(desk.state().models.shown().map(|one| (one.settings.path.clone(), one.tried.clone())), Some(("People/Chair.glb".into(), None)));
    close(desk.app.world_mut(), "People/Chair.glb");
    assert!(says(&mut desk, "No model is open"));
}

/// Put somewhere, a point is there, whatever it's on and the model's size; put on
/// another part it stays.
#[test]
fn a_point_goes_where_its_put() {
    let mut world = World::new();
    let root = world.spawn(Transform::default()).id();
    let arm = Transform::from_xyz(0.2, 1.4, 0.0).with_rotation(Quat::from_rotation_z(1.0)).with_scale(Vec3::splat(0.01));
    let arm = world.spawn((arm, Name::new("Arm"), ChildOf(root))).id();
    world.spawn((Transform::from_xyz(30.0, 0.0, 5.0).with_rotation(Quat::from_rotation_x(0.5)), Name::new("Hand"), ChildOf(arm)));
    let model = ModelImport { scale: 0.5, ..default() };
    let to = Transform::from_xyz(0.4, 1.1, -0.2).with_rotation(Quat::from_euler(EulerRot::YXZ, 0.3, -0.7, 0.2));
    let near = |a: Transform, b: Transform| a.translation.distance(b.translation) < 1e-4 && a.rotation.angle_between(b.rotation) < 1e-3;
    let mut point = ModelPoint { name: "Torch".into(), ..default() };
    for on in ["", "Arm", "Hand"] {
        point.on = on.into();
        assert!(points::put(&world, root, &mut point, to, &model));
        let at = points::place(&world, root, &point, &model).unwrap();
        assert!(near(at, to), "{on}: {at:?}");
    }
    point.on = "Tail".into();
    assert!(!points::put(&world, root, &mut point, to, &model));
}

fn press_key(desk: &mut Desk, key: egui::Key, modifiers: egui::Modifiers) {
    let event = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
    desk.draw(vec![event(true), event(false)], draw);
    desk.draw(vec![], draw);
}

/// Nothing is there.
const ASIDE: egui::Pos2 = egui::pos2(5.0, 795.0);

/// The release of the click that ended the typing: the Viewport is in front from then on.
fn goes(desk: &mut Desk) {
    desk.press(ASIDE, false, |_, world, root| not_drawn_in(world, root));
}

/// What's typed counts also when the click that ends the typing hides the tab; what's
/// still being dragged doesn't.
#[test]
fn whats_typed_is_kept_when_the_tab_goes() {
    let mut desk = desk("model_typed");
    let typed = |desk: &mut Desk, text: &str| {
        desk.draw(vec![egui::Event::Text(text.into())], draw);
        desk.press(ASIDE, true, draw);
        goes(desk);
        desk.draw(vec![], draw);
    };
    desk.click(&format!("{}  Add Point", icons::PLUS), draw);
    desk.draw(vec![], draw);
    typed(&mut desk, "Torch");
    assert_eq!(file(&desk, MAN), r#"(points:[(name:"Torch",),],)"#);
    assert!(says(&mut desk, "Torch"));
    // Hidden by a key while its name is being typed: as far as it got, and never none.
    for (text, name) in [("Lamp", "Lamp"), (" ", "Lamp")] {
        desk.state().models.focused = true;
        press_key(&mut desk, egui::Key::F2, default());
        desk.draw(vec![egui::Event::Text(text.into())], draw);
        not_drawn_in(desk.app.world_mut(), &desk.root.clone());
        desk.app.world_mut().resource_mut::<EditorState>().models.focused = true;
        desk.press(ASIDE, true, draw);
        desk.press(ASIDE, false, draw);
        assert_eq!(file(&desk, MAN), format!(r#"(points:[(name:"{name}",),],)"#));
    }
    desk.click("1.0", draw);
    typed(&mut desk, "2");
    assert_eq!(desk.state().models.open[0].settings.model().scale, 2.0);
    assert!(file(&desk, MAN).contains("scale:2.0"));

    let kept = file(&desk, MAN);
    let at = desk.place_of("2.0", draw);
    desk.press(at, true, draw);
    for right in [60.0, 120.0] {
        desk.draw(vec![egui::Event::PointerMoved(at + egui::vec2(right, 0.0))], draw);
    }
    assert_ne!(desk.state().models.open[0].settings.model().scale, 2.0, "dragged");
    goes(&mut desk);
    assert_eq!((desk.state().models.open[0].settings.model().scale, file(&desk, MAN)), (2.0, kept));
    // Another model opened meanwhile hides it too.
    desk.click("2.0", draw);
    desk.draw(vec![egui::Event::Text("3".into())], draw);
    desk.press(ASIDE, true, draw);
    show(&mut desk, "Meshes/Chair.glb");
    assert!(file(&desk, MAN).contains("scale:3.0"));
}

/// The points as they're now, and the chosen one's name.
fn points_now(desk: &mut Desk) -> (Vec<String>, Option<String>) {
    let one = &desk.state().models.open[0];
    let names: Vec<String> = one.settings.model().points.iter().map(|point| point.name.clone()).collect();
    let chosen = if let Some(Chosen::Point(nth)) = one.chosen { names.get(nth).cloned() } else { None };
    (names, chosen)
}

/// A man with points called `names`, the `nth` chosen.
fn with_points(test: &str, names: &[&str], nth: usize) -> Desk {
    let mut desk = desk(test);
    let points = names.iter().map(|name| ModelPoint { name: (*name).into(), ..default() }).collect();
    let root = desk.root.clone();
    import_settings::change(desk.app.world_mut(), &root, MAN, "Points".into(), &ImportSettings::Model(ModelImport { points, ..default() }));
    desk.draw(vec![], draw);
    desk.state().models.focused = true;
    desk.state().models.open[0].chosen = Some(Chosen::Point(nth));
    desk.draw(vec![], draw);
    desk
}

/// After Undo, Redo or a change from outside the same point is chosen, or none: never the
/// one that's in its place now.
#[test]
fn undo_keeps_the_chosen_point_or_none() {
    let ctrl = egui::Modifiers::CTRL;
    let mut desk = with_points("model_chosen_copy", &["A", "B"], 0);
    press_key(&mut desk, egui::Key::D, ctrl);
    assert_eq!(points_now(&mut desk), (vec!["A".into(), "A 2".into(), "B".into()], Some("A 2".into())));
    undo(&mut desk, false);
    press_key(&mut desk, egui::Key::Delete, default());
    assert_eq!(points_now(&mut desk), (vec!["A".into(), "B".into()], None));

    let mut desk = with_points("model_chosen_back", &["A", "B", "C"], 0);
    press_key(&mut desk, egui::Key::Delete, default());
    desk.click("B", draw);
    assert_eq!(points_now(&mut desk).1.as_deref(), Some("B"));
    undo(&mut desk, false);
    assert_eq!(points_now(&mut desk), (vec!["A".into(), "B".into(), "C".into()], Some("B".into())));
    undo(&mut desk, true);
    assert_eq!(points_now(&mut desk).1.as_deref(), Some("B"));
    // Another program put one before it, and gave it another place.
    let text = r#"(points: [(name: "New"), (name: "B", at: (0.0, 1.0, 0.0)), (name: "C")])"#;
    std::fs::write(settings_file(&desk.root.join(MAN)), text).unwrap();
    desk.state().models.open[0].settings.look_soon();
    desk.draw(vec![], draw);
    assert_eq!(points_now(&mut desk), (vec!["New".into(), "B".into(), "C".into()], Some("B".into())));
    // Its name taken back, it's still that one.
    press_key(&mut desk, egui::Key::F2, default());
    type_in(&mut desk, "Belt");
    undo(&mut desk, false);
    assert_eq!(points_now(&mut desk).1.as_deref(), Some("B"));
}

/// Edit > Delete and Duplicate are for the point while the tab has the keys, never for
/// what's selected in the level behind it.
#[test]
fn the_menu_acts_on_the_point_not_on_the_level() {
    use crate::{history::EditorHistory, menu::{self, MenuCommand, MenuContext}};
    let mut desk = with_points("model_menu", &["A", "B"], 1);
    let world = desk.app.world_mut();
    world.init_resource::<EditorHistory>();
    let lamp = world.spawn((nos_engine::level::LevelObject(nos_engine::level::ObjectKind::Empty), Transform::default(), Name::new("Lamp"))).id();
    let now = |desk: &Desk| MenuContext::new(false, desk.app.world().resource(), desk.app.world().resource(), &default());
    assert_eq!(MenuCommand::Delete.why_not(&now(&desk)), None, "with nothing selected in the level too");
    desk.state().selected.set([lamp]);
    for (command, names) in [(MenuCommand::Duplicate, vec!["A", "B", "B 2"]), (MenuCommand::Delete, vec!["A", "B"])] {
        menu::run(desk.app.world_mut(), command);
        desk.draw(vec![], draw);
        assert_eq!(points_now(&mut desk).0, names);
    }
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Delete Point B 2"));
    // None chosen: nothing to act on.
    assert_eq!(points_now(&mut desk).1, None);
    assert!(MenuCommand::Delete.why_not(&now(&desk)).is_some() && MenuCommand::HideSelected.why_not(&now(&desk)).is_some());
    menu::run(desk.app.world_mut(), MenuCommand::Delete);
    assert!(desk.app.world().get_entity(lamp).is_ok());
    let objects = desk.app.world_mut().query::<&nos_engine::level::LevelObject>().iter(desk.app.world()).count();
    assert_eq!(objects, 1);
    // The level clicked, it's the level's again.
    desk.state().level_has_keys();
    assert_eq!(MenuCommand::Delete.why_not(&now(&desk)), None);
}

/// Its tools' keys are read here, also while playing; the level's shapes don't hear G.
#[test]
fn the_tools_keys_are_its_own() {
    use bevy::ecs::system::RunSystemOnce;
    let mut desk = with_points("model_keys", &["A"], 0);
    desk.app.init_resource::<GizmoSettings>().init_resource::<crate::preferences::Preferences>().init_resource::<EguiUserTextures>();
    desk.app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow, bevy_egui::EguiContext::default()));
    let tool = |desk: &Desk| *desk.app.world().resource::<GizmoSettings>();
    let before = tool(&desk);
    press_key(&mut desk, egui::Key::E, default());
    assert_eq!(tool(&desk).kind, GizmoModeKind::Rotate);
    press_key(&mut desk, egui::Key::W, default());
    assert_eq!(tool(&desk).kind, GizmoModeKind::Translate);
    press_key(&mut desk, egui::Key::Backtick, egui::Modifiers::CTRL);
    assert_ne!(tool(&desk).orientation, before.orientation);

    let level = |desk: &mut Desk, key| {
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(key);
        desk.app.insert_resource(keys).init_resource::<ButtonInput<MouseButton>>();
        desk.app.world_mut().run_system_once(crate::gizmo::gizmo_hotkeys).unwrap();
    };
    level(&mut desk, KeyCode::KeyG);
    level(&mut desk, KeyCode::KeyR);
    assert!(!desk.state().game_view && tool(&desk).kind == GizmoModeKind::Translate);
    desk.state().level_has_keys();
    level(&mut desk, KeyCode::KeyG);
    assert!(desk.state().game_view, "the level's");
}

/// Clicked while playing, with the mouse free, its keys aren't the game's too.
#[test]
fn while_playing_its_keys_dont_reach_the_game() {
    use bevy::input::{keyboard::{Key as Logical, KeyboardInput}, ButtonState};
    use nos_engine::{input_actions::InputActions, player::{set_input_mode, InputMode}, testing::test_app_with, widget::WidgetPlugin};
    let desk = with_points("model_game_keys", &["A"], 0);
    let mut app = test_app_with(60.0, (WidgetPlugin, crate::camera::play_in_editor_keys));
    app.init_resource::<EditorState>();
    let window = app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow)).id();
    let mut actions = app.world_mut().resource_mut::<InputActions>();
    let keys = [KeyCode::KeyW, KeyCode::KeyE, KeyCode::KeyF, KeyCode::Delete, KeyCode::KeyX];
    for key in keys {
        actions.bind_key("Game", &format!("{key:?}"), key, Vec3::X);
    }
    actions.add_context("Game", 0, true);
    app.update();
    set_input_mode(app.world_mut(), InputMode::GameAndWidgets);
    open_in(app.world_mut(), &desk.root, MAN);
    let seen = |app: &mut App| {
        keys.map(|key| {
            for state in [ButtonState::Pressed, ButtonState::Released] {
                app.world_mut().send_event(KeyboardInput { key_code: key, logical_key: Logical::Dead(None), state, text: None, repeat: false, window });
                app.update();
                if state == ButtonState::Pressed {
                    let action = app.world().resource::<InputActions>().state(&format!("{key:?}"));
                    if action.down || action.started {
                        app.world_mut().send_event(KeyboardInput { key_code: key, logical_key: Logical::Dead(None), state: ButtonState::Released, text: None, repeat: false, window });
                        app.update();
                        return true;
                    }
                }
            }
            false
        })
    };
    assert_eq!(seen(&mut app), [false, false, false, false, true]);
    app.world_mut().resource_mut::<EditorState>().level_has_keys();
    assert_eq!(seen(&mut app), [true; 5], "the game's again");
}
