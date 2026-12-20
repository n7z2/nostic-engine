use nos_engine::{
    anim::ClipFacts,
    import::{settings_file, ModelPoint},
    widget::look::{FileFacts, ModelPart, ModelPlace},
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
    let place = |name: &str, bone, on| ModelPlace { entity: Entity::PLACEHOLDER, name: name.into(), bone, on, place: default() };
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

// ---------------------------------------------------------------------------
// Clips and their events
// ---------------------------------------------------------------------------

const ADD_EVENT: &str = "Add Event";

/// The man, whose file has these clips (and seconds) at 10 frames a second, with these
/// events (name, clip, seconds).
fn with_clips(test: &str, clips: &[(&str, f32)], events: &[(&str, &str, f32)]) -> Desk {
    let mut desk = desk(test);
    if !events.is_empty() {
        let events = events.iter().map(|(name, clip, at)| ClipEvent { name: (*name).into(), clip: (*clip).into(), at: *at }).collect();
        let root = desk.root.clone();
        import_settings::change(desk.app.world_mut(), &root, MAN, "Events".into(), &ImportSettings::Model(ModelImport { events, ..default() }));
    }
    exported(&mut desk, clips);
    desk.state().models.focused = true;
    desk
}

/// Its file was read again, with these clips.
fn exported(desk: &mut Desk, clips: &[(&str, f32)]) {
    let clips = clips.iter().map(|(name, seconds)| ClipFacts { name: (*name).into(), seconds: *seconds, rate: 10.0 }).collect();
    let mut file = FileFacts::default();
    file.clips = clips;
    let look = desk.state().models.open[0].look;
    desk.app.world_mut().get_mut::<LookedAt>(look).unwrap().facts = Some(Arc::new(ModelFacts { file: Some(file), ..man() }));
    desk.draw(vec![], draw);
    desk.draw(vec![], draw);
}

fn events_now(desk: &mut Desk) -> Vec<(String, String, f32)> {
    desk.state().models.open[0].settings.model().events.into_iter().map(|event| (event.name, event.clip, event.at)).collect()
}

fn one(name: &str, clip: &str, at: f32) -> (String, String, f32) {
    (name.into(), clip.into(), at)
}

/// The clip as the picture is asked to show it.
fn shown_clip(desk: &mut Desk) -> Option<ClipPlay> {
    let look = desk.state().models.open[0].look;
    desk.app.world().get::<ModelLook>(look).unwrap().clip.clone()
}

/// Where an event's name is on the timeline: the last drawn, under the picture.
fn on_timeline(desk: &mut Desk, name: &str) -> egui::Pos2 {
    lowest(desk, name).center()
}

fn left_on_timeline(desk: &mut Desk, name: &str) -> f32 {
    lowest(desk, name).left()
}

fn lowest(desk: &mut Desk, name: &str) -> egui::Rect {
    let drawn = desk.draw(vec![], draw);
    let found = drawn.iter().filter(|(text, _)| text == name).max_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    found.unwrap_or_else(|| panic!("no {name}: {drawn:?}")).1
}

fn click_at(desk: &mut Desk, at: egui::Pos2) {
    for down in [true, false] {
        desk.press(at, down, draw);
    }
    desk.draw(vec![], draw);
}

fn drag(desk: &mut Desk, from: egui::Pos2, by: f32) {
    desk.press(from, true, draw);
    for share in [0.5, 1.0] {
        desk.draw(vec![egui::Event::PointerMoved(from + egui::vec2(by * share, 0.0))], draw);
    }
    desk.press(from + egui::vec2(by, 0.0), false, draw);
    desk.draw(vec![], draw);
}

#[test]
fn a_clip_is_chosen_played_stepped_and_left() {
    let mut desk = with_clips("model_clips", &[("Run", 0.8), ("Walk", 2.0)], &[]);
    assert!(says(&mut desk, "Run") && says(&mut desk, "2.00 s") && !says(&mut desk, ADD_EVENT), "no timeline without a clip");
    assert_eq!(shown_clip(&mut desk), None, "at rest");
    desk.click("Walk", draw);
    desk.draw(vec![], draw);
    assert_eq!(shown_clip(&mut desk), Some(ClipPlay::new("Walk")));
    assert!(says(&mut desk, "of 20") && says(&mut desk, ADD_EVENT));
    let at = |desk: &mut Desk| shown_clip(desk).unwrap();
    desk.click(icons::CARET_RIGHT, draw);
    desk.click(icons::CARET_RIGHT, draw);
    desk.draw(vec![], draw);
    assert_eq!(at(&mut desk).at, 0.2);
    desk.click(icons::CARET_LEFT, draw);
    desk.draw(vec![], draw);
    assert_eq!(at(&mut desk).at, 0.1);
    desk.click(icons::REWIND, draw);
    desk.draw(vec![], draw);
    assert!(at(&mut desk).playing && at(&mut desk).speed == -1.0);
    // What the engine played on is taken over, and kept as it's stopped.
    let look = desk.state().models.open[0].look;
    desk.app.world_mut().get_mut::<ModelLook>(look).unwrap().clip.as_mut().unwrap().at = 1.37;
    desk.click(icons::PAUSE, draw);
    desk.draw(vec![], draw);
    assert_eq!((at(&mut desk).at, at(&mut desk).playing), (1.37, false));
    desk.click(icons::SKIP_FORWARD, draw);
    desk.draw(vec![], draw);
    assert_eq!(at(&mut desk).at, 2.0);
    // Another one from its start; the same one clicked again: at rest.
    desk.click("Run", draw);
    desk.draw(vec![], draw);
    assert_eq!((at(&mut desk).clip, at(&mut desk).at), ("Run".into(), 0.0));
    desk.click("Run", draw);
    desk.draw(vec![], draw);
    assert_eq!(shown_clip(&mut desk), None);
    assert_eq!(file(&desk, MAN), "", "looking changes nothing");
}

#[test]
fn events_are_added_named_dragged_numbered_copied_and_deleted_and_undone() {
    let mut desk = with_clips("model_events", &[("Walk", 2.0)], &[]);
    desk.click("Walk", draw);
    for _ in 0..5 {
        desk.click(icons::CARET_RIGHT, draw);
    }
    desk.click(&format!("{}  {ADD_EVENT}", icons::DIAMOND), draw);
    desk.draw(vec![], draw);
    type_in(&mut desk, "left foot");
    assert_eq!(file(&desk, MAN), r#"(events:[(name:"leftfoot",clip:"Walk",at:0.5,),],)"#);
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Rename Event Event to left foot"));

    // Dragged: to whole frames, or anywhere.
    // A second on: as far as from the ruler's 0 to its 10 at 10 frames a second, and a
    // little less, which is that frame still.
    let place = on_timeline(&mut desk, "left foot");
    let second = left_on_timeline(&mut desk, "10") - left_on_timeline(&mut desk, "0");
    drag(&mut desk, place, second - 4.0);
    assert_eq!(events_now(&mut desk)[0].2, 1.5, "{second} points a second");
    assert_eq!(shown_clip(&mut desk).unwrap().at, 1.5, "seen where it is");
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Event left foot"), "one step");
    undo(&mut desk, false);
    assert_eq!(events_now(&mut desk), [one("left foot", "Walk", 0.5)]);
    desk.state().models.snap = false;
    let place = on_timeline(&mut desk, "left foot");
    drag(&mut desk, place, 37.0); // (Not a whole number of frames: 0.24 s.)
    let there = events_now(&mut desk)[0].2;
    assert!((there * 10.0 - (there * 10.0).round()).abs() > 1e-3, "{there}");
    // No further than the clip goes.
    desk.state().models.snap = true;
    let place = on_timeline(&mut desk, "left foot");
    drag(&mut desk, place, -500.0);
    assert_eq!(events_now(&mut desk)[0].2, 0.0);

    // Its menus' commands: the copy has the same name, and is chosen.
    press_key(&mut desk, egui::Key::D, egui::Modifiers::CTRL);
    assert_eq!(events_now(&mut desk), [one("left foot", "Walk", 0.0), one("left foot", "Walk", 0.0)]);
    assert_eq!((chosen(&mut desk), desk.state().models.point_with_keys()), (Some(Chosen::Event(1)), Some("left foot".into())));
    press_key(&mut desk, egui::Key::F2, default());
    type_in(&mut desk, "right foot");
    assert_eq!(events_now(&mut desk)[1].0, "right foot");
    press_key(&mut desk, egui::Key::Delete, default());
    assert_eq!((events_now(&mut desk).len(), chosen(&mut desk)), (1, None));
    let label = |desk: &mut Desk| desk.state().settings_steps().0.unwrap_or_default();
    assert_eq!(label(&mut desk), "Delete Event right foot");
    for (left, next) in [(2, "Rename Event left foot to right foot"), (2, "Add Event left foot"), (1, "Edit Event left foot")] {
        undo(&mut desk, false);
        assert_eq!((events_now(&mut desk).len(), label(&mut desk).as_str()), (left, next));
    }
}

#[test]
fn the_marker_is_scrubbed_and_an_event_chosen_on_the_timeline() {
    let mut desk = with_clips("model_scrub", &[("Walk", 2.0)], &[("step", "Walk", 1.0), ("same", "Walk", 1.0)]);
    desk.click("Walk", draw);
    let (step, same) = (on_timeline(&mut desk, "step"), on_timeline(&mut desk, "same"));
    assert!((step.y - same.y).abs() > 10.0, "two at one time are both seen: {step} {same}");
    click_at(&mut desk, same);
    assert_eq!((chosen(&mut desk), shown_clip(&mut desk).unwrap().at), (Some(Chosen::Event(1)), 1.0));
    // Beside them, on the timeline's numbers.
    let ruler = egui::pos2(step.x - 60.0, on_timeline(&mut desk, "0").y);
    click_at(&mut desk, ruler);
    let at = shown_clip(&mut desk).unwrap().at;
    assert!(at < 0.95 && at > 0.3 && (at * 10.0 - (at * 10.0).round()).abs() < 1e-3, "{at}");
    assert_eq!(chosen(&mut desk), None);
    assert_eq!(events_now(&mut desk), [one("step", "Walk", 1.0), one("same", "Walk", 1.0)], "only looked at");
}

/// After an export a clip has another name, and one is shorter: nothing is lost.
#[test]
fn events_of_a_clip_thats_gone_or_shorter_are_kept_and_moved() {
    let mut desk = with_clips("model_gone", &[("Walk", 2.0), ("Run", 1.0)], &[("left", "Walk", 0.5), ("right", "Walk", 1.5), ("puff", "Run", 0.3)]);
    let before = file(&desk, MAN);
    exported(&mut desk, &[("Walk.001", 2.0), ("Run", 1.0)]);
    assert!(says(&mut desk, "missing   2 events"));
    desk.click("Walk", draw);
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "it may have been renamed") && says(&mut desk, "left") && !says(&mut desk, ADD_EVENT));
    assert_eq!(file(&desk, MAN), before, "kept");
    desk.click("Move Its Events To", draw);
    desk.draw(vec![], draw);
    desk.click("Walk.001", draw);
    desk.draw(vec![], draw);
    assert_eq!(events_now(&mut desk), [one("left", "Walk.001", 0.5), one("right", "Walk.001", 1.5), one("puff", "Run", 0.3)]);
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Events"));
    assert!(!says(&mut desk, "missing") && says(&mut desk, ADD_EVENT));

    exported(&mut desk, &[("Walk.001", 1.0), ("Run", 1.0)]);
    desk.state().models.open[0].choose_event(1);
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "which is 1.00 s long: it's kept, but never told"));
    let past = on_timeline(&mut desk, "right");
    assert!(past.x > on_timeline(&mut desk, "left").x, "shown past the end");
    assert!(past.x < 700.0 - SIDE, "its name before it, at the timeline's end: {past}");
    // Taken back into the clip.
    drag(&mut desk, past, -12.0);
    assert_eq!(events_now(&mut desk)[1], one("right", "Walk.001", 1.0));
    undo(&mut desk, false);
    undo(&mut desk, false);
    assert_eq!(file(&desk, MAN), before);
}

/// The game has the keys while it plays and has the mouse, however the tab was clicked
/// before; with the mouse free, or the view detached, they're the tab's.
#[test]
fn the_tabs_keys_wait_while_the_game_has_the_mouse() {
    use nos_engine::{
        detached_view::{detach_view, return_to_player},
        player::{set_input_mode, InputMode, MouseCaptured},
        testing::{player_camera, test_app_with},
        widget::WidgetPlugin,
    };
    let mut app = test_app_with(60.0, WidgetPlugin);
    app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow));
    app.world_mut().spawn(player_camera());
    app.update();
    app.insert_resource(MouseCaptured(true));
    let has = |app: &mut App, mode| {
        set_input_mode(app.world_mut(), mode);
        app.insert_resource(MouseCaptured(mode == InputMode::Game));
        game_has_keys(app.world())
    };
    assert!(has(&mut app, InputMode::Game));
    assert!(!has(&mut app, InputMode::GameAndWidgets));
    assert!(has(&mut app, InputMode::Game));
    assert!(detach_view(app.world_mut()).is_some());
    app.insert_resource(MouseCaptured(true));
    assert!(!game_has_keys(app.world()), "the view is the editor's");
    return_to_player(app.world_mut());
    app.world_mut().resource_mut::<NextState<nos_engine::EngineMode>>().set(nos_engine::EngineMode::Editing);
    app.update();
    assert!(!game_has_keys(app.world()));
}

/// The editor closes while a name is half typed, in either tab: it's kept.
#[test]
fn whats_typed_is_kept_as_the_editor_closes() {
    let mut desk = with_points("model_closing", &["A"], 0);
    press_key(&mut desk, egui::Key::F2, default());
    desk.draw(vec![egui::Event::Text("Half".into())], draw);
    assert_eq!(file(&desk, MAN), r#"(points:[(name:"A",),],)"#, "not yet");
    let root = desk.root.clone();
    let_go(desk.app.world_mut(), &root);
    assert_eq!(file(&desk, MAN), r#"(points:[(name:"Half",),],)"#);
    let_go(desk.app.world_mut(), &root);
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Rename Point A to Half"), "once");
}

/// The level's view is behind the tab: its draw modes don't change while the tab has the
/// keys.
#[test]
fn the_viewports_keys_wait_for_the_viewport() {
    use crate::shortcuts::Command;
    use bevy::ecs::system::RunSystemOnce;
    use nos_engine::prelude::DrawMode;
    let mut desk = with_points("model_draw_modes", &["A"], 0);
    let app = &mut desk.app;
    app.init_resource::<crate::preferences::Preferences>().init_resource::<ViewportSettings>().init_resource::<EguiUserTextures>().init_resource::<ButtonInput<MouseButton>>();
    app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow, bevy_egui::EguiContext::default()));
    let mode = |app: &App| app.world().resource::<ViewportSettings>().draw_mode;
    let before = mode(app);
    let other = DrawMode::ALL.iter().copied().find(|other| *other != before && !Command::DrawMode(*other).defaults().is_empty()).unwrap();
    let chord = Command::DrawMode(other).defaults()[0];
    let press = |desk: &mut Desk| {
        let mut keys = ButtonInput::<KeyCode>::default();
        if chord.alt {
            keys.press(KeyCode::AltLeft);
        }
        keys.press(chord.key);
        desk.app.insert_resource(keys);
        desk.app.world_mut().run_system_once(crate::viewport::viewport_shortcuts).unwrap();
        mode(&desk.app)
    };
    assert_eq!(press(&mut desk), before);
    desk.state().level_has_keys();
    assert_eq!(press(&mut desk), other, "the level's");
}

/// Where the points of a model of 200 parts with 500 bones are, which the tab asks for
/// twice a frame: how long it takes to find them, and once they were, is written out.
#[test]
fn the_places_of_points_of_a_large_model() {
    let mut world = World::new();
    let root = world.spawn(Transform::default()).id();
    let mut on = root;
    for nth in 0..500 {
        // Limbs of ten bones each.
        on = world.spawn((Name::new(format!("Bone {nth}")), Transform::from_xyz(0.0, 0.1, 0.0), ChildOf(if nth % 10 == 0 { root } else { on }))).id();
    }
    for nth in 0..200 {
        let part = world.spawn((Name::new(format!("Part {nth}")), Transform::default(), ChildOf(root))).id();
        world.spawn((Name::new(format!("Mesh {nth}")), Mesh3d::default(), Transform::default(), ChildOf(part)));
    }
    let points: Vec<_> = (0..20).map(|nth| ModelPoint { name: format!("Point {nth}"), on: format!("Bone {}", nth * 20 + 9), ..default() }).collect();
    let settings = ModelImport::default();
    let timed = |what: &str, work: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        (0..200).for_each(|_| work());
        println!("{what}: {:.4} ms", start.elapsed().as_secs_f64() * 1000.0 / 200.0);
    };
    let (mut places, mut again) = (Vec::new(), Vec::new());
    timed("20 points found among 700 parts", &mut || places = nos_engine::actor::places_of_points(&world, root, &points, &settings));
    timed("the same, once found", &mut || again = places.iter().map(|place| place.and_then(|place| PointPlace::of(&world, root, place.part, place.on_part))).collect());
    assert_eq!(places, again);
    assert!(places.iter().all(|place| place.is_some_and(|place| (place.now.translation.y - 1.0).abs() < 1e-4)));
}
