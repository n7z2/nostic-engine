use super::*;
use crate::import::tests::Desk;

const FILE: &str = "Walker.states.ron";

const WALKER: &str = r#"(
    start: "Idle",
    preview_model: "Meshes/Man.glb",
    values: [(name: "Speed", default: Number(0.0)), (name: "Hurt", default: Flag(false))],
    states: [
        (name: "Idle", plays: Clip("Idle")),
        (name: "Moving", plays: Blend(by: "Speed", clips: [(clip: "Walk", at: 1.6), (clip: "Run", at: 4.0)])),
    ],
    transitions: [
        (from: "Idle", to: "Moving", when: [(value: "Speed", test: Above(0.1))], blend: 0.3),
        (from: "Moving", to: "Idle", when: [(value: "Speed", test: AtMost(0.1))], blend: 0.3),
    ],
)"#;

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

/// The walker's file, open in the tab.
fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    std::fs::write(desk.root.join(FILE), WALKER).unwrap();
    std::fs::write(desk.root.join("Meshes/Man.glb"), "x").unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, FILE);
    desk.draw(vec![], draw);
    desk
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

fn file(desk: &Desk) -> AnimationStates {
    AnimationStates::from_text(&std::fs::read_to_string(desk.root.join(FILE)).unwrap()).unwrap()
}

fn undo(desk: &mut Desk, redo: bool) {
    let root = desk.root.clone();
    undo_or_redo_in(desk.app.world_mut(), &root, redo);
    desk.draw(vec![], draw);
}

/// Clicks to the right of a row's name: its box.
fn click_beside(desk: &mut Desk, name: &str) {
    let drawn = desk.draw(vec![], draw);
    let rect = drawn.iter().find(|(text, _)| text == name).unwrap_or_else(|| panic!("no {name}: {drawn:?}")).1;
    let at = egui::pos2(rect.right() + 16.0, rect.center().y);
    desk.draw(vec![egui::Event::PointerMoved(at)], draw);
    for down in [true, false] {
        desk.press(at, down, draw);
    }
    desk.draw(vec![], draw);
}

#[test]
fn its_values_states_and_transitions_are_shown_and_what_doesnt_fit_said() {
    let mut desk = desk("states_shown");
    for what in ["PREVIEW", "VALUES", "STATES", "TRANSITIONS", "Idle", "Moving", "start · Idle", "blend by Speed", "1 test · 0.30 s"] {
        assert!(says(&mut desk, what), "{what}");
    }
    assert_eq!(desk.state().open_tab, Some(EditorTab::AnimationStates));
    assert_eq!(desk.state().anim_states.with_keys(), Some(FILE), "opened, it has the keys");
    // Its preview: on its Preview Model, with its values as they start.
    let look = desk.state().anim_states.open[0].look;
    assert_eq!(desk.app.world().get::<ModelView>(look).unwrap().model, "Meshes/Man.glb");
    let shown = desk.app.world().get::<ModelLook>(look).unwrap().states.clone().unwrap();
    assert_eq!((shown.values, shown.playing, *shown.states == file(&desk)), (vec![("Speed".to_owned(), 0.0), ("Hurt".to_owned(), 0.0)], true, true));
    // A screenshot's values reach it.
    set_up(desk.app.world_mut(), Some("Speed=2.5"), Some("Idle > Moving"));
    desk.draw(vec![], draw);
    let shown = desk.app.world().get::<ModelLook>(look).unwrap().states.clone().unwrap();
    assert_eq!(shown.values[0], ("Speed".to_owned(), 2.5));
    assert_eq!(desk.state().anim_states.open[0].way, Some(0));
    assert!(says(&mut desk, "Tests, which must all hold") && says(&mut desk, "Blend Time"));

    std::fs::write(desk.root.join(FILE), WALKER.replace("from: \"Moving\"", "from: \"Running\"")).unwrap();
    desk.state().anim_states.open[0].looked = f64::NEG_INFINITY;
    // (The file's time may be the same second as before.)
    desk.state().anim_states.open[0].stamp = None;
    assert!(says(&mut desk, "A transition is from \"Running\", which isn't one of its states"), "read again, and said");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Read Again"));
}

#[test]
fn a_change_is_written_once_let_go_of_and_undo_takes_it_back() {
    let mut desk = desk("states_change");
    desk.click(&format!("{}  Add State", icons::PLUS), draw);
    assert_eq!(file(&desk).states.iter().map(|state| state.name.as_str()).collect::<Vec<_>>(), ["Idle", "Moving", "State"]);
    assert_eq!(desk.state().tab_steps(), (Some("Change States".into()), None));
    // The new one is chosen: its settings, Start Again On Entry among them.
    assert_eq!(desk.state().anim_states.open[0].state, Some(2));
    click_beside(&mut desk, "Start Again On Entry");
    assert!(file(&desk).states[2].start_again, "{:?}", file(&desk).states[2]);
    assert!(std::fs::read_to_string(desk.root.join(FILE)).unwrap().contains("start_again: true"));

    undo(&mut desk, false);
    assert!(!file(&desk).states[2].start_again);
    undo(&mut desk, false);
    assert_eq!(file(&desk).states.len(), 2);
    assert_eq!(desk.state().tab_steps(), (None, Some("Change States".into())));
    undo(&mut desk, true);
    assert_eq!(file(&desk).states.len(), 3);

    desk.click(&format!("{}  Add Value", icons::PLUS), draw);
    assert_eq!(file(&desk).values.last().map(|value| value.name.clone()), Some("Value".into()));
    assert_eq!(desk.state().anim_states.open[0].values.last(), Some(&("Value".to_owned(), 0.0)), "the preview has it too");
    // Not the level's Undo while the tab has the keys; the level's once it's clicked.
    desk.state().level_has_keys();
    assert_eq!(desk.state().tab_steps(), (None, None));
}

/// `name` typed into `held` a frame at a time, each of `typed`, as the tab follows it.
fn typed(held: &AnimationStates, name: fn(&mut AnimationStates) -> &mut String, typed: &[&str]) -> AnimationStates {
    let mut now = held.clone();
    for text in typed {
        let before = now.clone();
        *name(&mut now) = (*text).to_owned();
        follow_names(held, &before, &mut now);
    }
    now
}

fn ends(states: &AnimationStates) -> Vec<(&str, &str)> {
    states.transitions.iter().map(|way| (way.from.as_str(), way.to.as_str())).collect()
}

#[test]
fn a_name_changed_is_changed_where_its_used() {
    let held = AnimationStates::from_text(WALKER).unwrap();
    let mut now = typed(&held, |states| &mut states.values[0].name, &["Pace"]);
    now = typed(&now, |states| &mut states.states[0].name, &["Rest"]);
    assert_eq!(now.start, "Rest");
    assert!(matches!(&now.states[1].plays, AnimPlays::Blend { by, .. } if by == "Pace"));
    assert_eq!((now.transitions[0].from.as_str(), now.transitions[1].to.as_str(), now.transitions[0].when[0].value.as_str()), ("Rest", "Rest", "Pace"));
    assert!(now.problems().is_empty(), "{:?}", now.problems());
    // One taken out isn't one renamed.
    let mut fewer = held.clone();
    fewer.states.remove(0);
    follow_names(&held, &held, &mut fewer);
    assert_eq!(fewer.transitions[0].from, "Idle");
}

#[test]
fn a_name_emptied_and_typed_again_keeps_its_uses() {
    let held = AnimationStates::from_text(WALKER).unwrap();
    fn idle(states: &mut AnimationStates) -> &mut String {
        &mut states.states[0].name
    }
    // Emptied, its transitions aren't from Any State: they're its still.
    let now = typed(&held, idle, &["Idl", "Id", "I", ""]);
    assert_eq!((now.start.as_str(), ends(&now)), ("Idle", vec![("Idle", "Moving"), ("Moving", "Idle")]));
    let now = typed(&held, idle, &["Idl", "Id", "I", "", "W", "Wa", "Walk"]);
    assert_eq!((now.start.as_str(), ends(&now)), ("Walk", vec![("Walk", "Moving"), ("Moving", "Walk")]));
    let now = typed(&held, idle, &["Idl", "", "I", "Idle"]);
    assert_eq!(now, held, "typed as it was, it's as it was");

    // A value's tests and blends likewise.
    fn speed(states: &mut AnimationStates) -> &mut String {
        &mut states.values[0].name
    }
    let now = typed(&held, speed, &["Spee", "", "P", "Pace"]);
    assert!(matches!(&now.states[1].plays, AnimPlays::Blend { by, .. } if by == "Pace"));
    assert!(now.transitions.iter().all(|way| way.when[0].value == "Pace"));
    let now = typed(&held, speed, &["Spee", ""]);
    assert!(now.transitions.iter().all(|way| way.when[0].value == "Speed"));

    // Through another's name on the way, the other's uses stay its own.
    let now = typed(&held, idle, &["", "M", "Movin", "Moving", "Moving2"]);
    assert_eq!(ends(&now), vec![("Moving2", "Moving"), ("Moving", "Moving2")]);
}

#[test]
fn one_that_cant_be_read_isnt_opened_and_new_ones_are_made_in_assets() {
    let mut desk = Desk::new("states_unreadable");
    std::fs::write(desk.root.join("Broken.states.ron"), "(states: [").unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, "Broken.states.ron");
    assert!(desk.said("Broken.states.ron can't be read"));
    assert!(desk.state().anim_states.open.is_empty());

    assert_eq!(crate::content::kind_of("Walker.states.ron"), ContentKind::AnimationStates, "not a sequence");
    assert_eq!(shown_name("Characters/Walker.states.ron", Some(ContentKind::AnimationStates)), "Walker");
    assert_eq!(crate::content::split_ending("Walker.states.ron"), ("Walker", ".states.ron"));
    // As Unreal's new Animation Blueprint: nothing in it yet, and it says so.
    let empty = AnimationStates::default();
    std::fs::write(desk.root.join("New.states.ron"), empty.to_text()).unwrap();
    open_in(desk.app.world_mut(), &root, "New.states.ron");
    assert!(says(&mut desk, "It has no states") && says(&mut desk, "Choose a Preview Model to see it played"));
}
