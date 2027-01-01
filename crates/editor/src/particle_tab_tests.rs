use super::*;
use crate::import::tests::Desk;

const FILE: &str = "Sparks.particles.ron";

/// Two emitters: sparks given off in a burst with no time to give off for (which never
/// ends), and smoke, off.
const SPARKS: &str = r#"(emitters: [
    (name: "Sparks", particles: (rate: 0.0, burst: 45, size: (0.03, 0.01))),
    (name: "Smoke", on: false, particles: (rate: 8.0)),
])"#;

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

/// The sparks' file, open in the tab.
fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    desk.screen = egui::vec2(1100.0, 1600.0);
    std::fs::write(desk.root.join(FILE), SPARKS).unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, FILE);
    desk.draw(vec![], draw);
    desk
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

fn file(desk: &Desk) -> ParticleSystem {
    ParticleSystem::from_text(&std::fs::read_to_string(desk.root.join(FILE)).unwrap()).unwrap()
}

fn names(system: &ParticleSystem) -> Vec<&str> {
    system.emitters.iter().map(|emitter| emitter.name.as_str()).collect()
}

fn undo(desk: &mut Desk, redo: bool) {
    let root = desk.root.clone();
    undo_or_redo_in(desk.app.world_mut(), &root, redo);
    desk.draw(vec![], draw);
}

/// A command of the menus or its keys (Delete, Ctrl+D, F2), as the menu runs it.
fn command(desk: &mut Desk, command: MenuCommand) {
    act_on_emitter(desk.app.world_mut(), command);
    desk.draw(vec![], draw);
}

/// Clicks a row's box, past the column of names.
fn click_beside(desk: &mut Desk, name: &str) {
    let drawn = desk.draw(vec![], draw);
    let rect = drawn.iter().find(|(text, _)| text == name).unwrap_or_else(|| panic!("no {name}: {drawn:?}")).1;
    let at = egui::pos2(rect.left() + 102.0, rect.center().y);
    desk.draw(vec![egui::Event::PointerMoved(at)], draw);
    for down in [true, false] {
        desk.press(at, down, draw);
    }
    desk.draw(vec![], draw);
}

#[test]
fn its_emitters_and_the_chosen_ones_settings_are_shown_and_its_preview_plays_it() {
    let mut desk = desk("particles_shown");
    for what in ["EMITTERS", "Sparks", "burst 45", "Smoke", "off", "EMITTER", "TIMING", "SPAWN", "MOVEMENT", "LOOK", "OVER LIFE", "Gives off for", "Size over life", "Colour over life"] {
        assert!(says(&mut desk, what), "{what}");
    }
    assert!(says(&mut desk, "The emitter \"Sparks\" gives off only its burst"), "what never ends is said");
    assert_eq!(desk.state().open_tab, Some(EditorTab::ParticleSystem));
    assert_eq!(desk.state().particle_systems.with_keys(), Some(FILE), "opened, it has the keys");
    assert_eq!(desk.state().particle_systems.emitter_with_keys(), Some(0), "the first chosen");
    // Its preview plays its file, looping, over a floor.
    let look = desk.state().particle_systems.open[0].look;
    let shown = desk.app.world().get::<ModelLook>(look).unwrap().clone();
    assert_eq!(shown.particles.as_ref().map(|p| (p.system.as_str(), p.looping, p.restarts)), Some((FILE, true, 0)));
    assert!(shown.size.min_element() > 0 && shown.grid, "seen, on its floor");
    desk.click(icons::SKIP_BACK, draw);
    desk.click(icons::REPEAT, draw);
    let shown = desk.app.world().get::<ModelLook>(look).unwrap().particles.clone().unwrap();
    assert_eq!((shown.restarts, shown.looping), (1, false), "Restart and Loop reach it");
    // A screenshot chooses one by name.
    set_up(desk.app.world_mut(), Some("Smoke"), Some("life"));
    desk.draw(vec![], draw);
    assert_eq!(desk.state().particle_systems.emitter_with_keys(), Some(1));
    assert!(says(&mut desk, "OVER LIFE") && !says(&mut desk, "MOVEMENT"), "only the sections it finds");
    // Not shown, nothing is drawn for it.
    not_drawn(desk.app.world_mut());
    assert_eq!(desk.app.world().get::<ModelLook>(look).unwrap().size, UVec2::ZERO);
}

#[test]
fn emitters_are_added_turned_off_moved_copied_renamed_and_deleted_each_an_undo_step() {
    let mut desk = desk("particles_change");
    desk.click(&format!("{}  Emitter", icons::PLUS), draw);
    desk.click("Fire", draw);
    assert_eq!(names(&file(&desk)), ["Sparks", "Smoke", "Fire"], "written once let go of");
    assert_eq!(file(&desk).emitters[2].particles, Particles::fire());
    assert_eq!(desk.state().tab_steps(), (Some("Add Emitter".into()), None));
    assert_eq!(desk.state().particle_systems.emitter_with_keys(), Some(2), "the new one chosen");
    let look = desk.state().particle_systems.open[0].look;
    assert_eq!(desk.app.world().get::<ModelLook>(look).unwrap().particles.as_ref().map(|p| p.restarts), Some(1), "its preview from the start again");

    click_beside(&mut desk, "On");
    assert!(!file(&desk).emitters[2].on);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Turn Emitter On or Off"));
    desk.click(icons::ARROW_UP, draw);
    assert_eq!(names(&file(&desk)), ["Sparks", "Fire", "Smoke"]);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Move Emitter"));
    assert_eq!(desk.state().particle_systems.emitter_with_keys(), Some(1), "still chosen");

    command(&mut desk, MenuCommand::Duplicate);
    assert_eq!(names(&file(&desk)), ["Sparks", "Fire", "Fire 2", "Smoke"]);
    command(&mut desk, MenuCommand::Rename);
    assert_eq!(desk.state().particle_systems.open[0].renaming, Some((2, "Fire 2".into())));
    desk.state().particle_systems.open[0].renaming = Some((2, "Embers".into()));
    desk.draw(vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }], draw);
    desk.draw(vec![], draw);
    assert_eq!(names(&file(&desk)), ["Sparks", "Fire", "Embers", "Smoke"]);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Rename Emitter"));
    command(&mut desk, MenuCommand::Delete);
    assert_eq!(names(&file(&desk)), ["Sparks", "Fire", "Smoke"]);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Delete Emitter"));

    undo(&mut desk, false);
    assert_eq!(names(&file(&desk)), ["Sparks", "Fire", "Embers", "Smoke"]);
    undo(&mut desk, true);
    assert_eq!(names(&file(&desk)), ["Sparks", "Fire", "Smoke"]);
    // Not the level's Undo while the tab has the keys; the level's once it's clicked.
    desk.state().level_has_keys();
    assert_eq!(desk.state().tab_steps(), (None, None));
    assert_eq!(desk.state().particle_systems.emitter_with_keys(), None, "Delete is the level's again");
}

#[test]
fn keys_over_life_are_added_where_its_value_was_and_take_over_from_its_settings() {
    let mut desk = desk("particles_keys");
    // Size over life's + Key, the first of the three.
    let key = format!("{}  Key", icons::PLUS);
    for _ in 0..2 {
        let drawn = desk.draw(vec![], draw);
        let at = drawn.iter().find(|(text, _)| *text == key).unwrap_or_else(|| panic!("{drawn:?}")).1.center();
        desk.press(at, true, draw);
        desk.press(at, false, draw);
        desk.draw(vec![], draw);
    }
    let keys = file(&desk).emitters[0].particles.size_over_life.clone();
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert_eq!((keys[0].at, keys[0].value), (0.0, 0.03), "at its start, the size it had there");
    assert_eq!(keys[1].at, 0.5);
    assert!((keys[1].value - 0.03).abs() < 1e-6, "the first key's, as it holds on after it: {keys:?}");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Emitter Settings"));
    assert_eq!(next_at([0.0, 0.5, 0.75].into_iter()), 0.88);
    assert_eq!(next_at([1.0].into_iter()), 1.0);
    let p = Particles { color: [1.0, 1.0, 1.0, 1.0], end_color: [1.0, 0.0, 0.0, 0.0], ..default() };
    assert_eq!(colour_at(&p, 0.5), [1.0, 0.5, 0.5, 0.5]);
}

/// Clicks the button that says `text`.
fn click_button(desk: &mut Desk, text: &str) {
    let drawn = desk.draw(vec![], draw);
    let at = drawn.iter().find(|(said, _)| said == text).unwrap_or_else(|| panic!("no {text}: {drawn:?}")).1.center();
    desk.press(at, true, draw);
    desk.press(at, false, draw);
    desk.draw(vec![], draw);
}

/// Starts: + Start has another emitter give off a particle where each of this one's dies,
/// shown in its row and in the list's note of what it starts; renamed (in the list or
/// its Name row), what starts it follows; one naming no emitter is said; deleted.
#[test]
fn starts_are_added_shown_follow_a_rename_and_are_deleted() {
    let mut desk = desk("particles_starts");
    set_up(desk.app.world_mut(), None, Some("starts"));
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "STARTS") && says(&mut desk, "None: nothing else gives off"), "found by its search");
    click_button(&mut desk, &format!("{}  Start", icons::PLUS));
    assert_eq!(file(&desk).emitters[0].starts, [EmitterStart { on: ParticleEvent::Death, emitter: "Smoke".into(), count: 1, chance: 1.0, system: None }], "the other emitter, on death");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Emitter Settings"));
    for what in ["On", "Emitter", "Count", "Chance", "Death", "100 %"] {
        assert!(says(&mut desk, what), "{what}");
    }
    // Smoke gives off by itself too; with nothing of its own, it says what starts it.
    desk.state().particle_systems.open[0].now.emitters[1].particles.rate = 0.0;
    desk.draw(vec![], draw);
    let now = desk.state().particle_systems.open[0].now.clone();
    assert_eq!(emitter_note(&now.emitters[1], &now), "off");
    desk.state().particle_systems.open[0].now.emitters[1].on = true;
    assert!(says(&mut desk, "started by Sparks"));

    // Renamed in the list: the start follows.
    desk.state().particle_systems.open[0].renaming = Some((1, "Smoke".into()));
    desk.draw(vec![], draw);
    desk.state().particle_systems.open[0].renaming = Some((1, "Wisps".into()));
    desk.draw(vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }], draw);
    desk.draw(vec![], draw);
    assert_eq!(names(&file(&desk)), ["Sparks", "Wisps"]);
    assert_eq!(file(&desk).emitters[0].starts[0].emitter, "Wisps");
    // Moved, nothing is renamed; one naming another that's gone is said.
    desk.state().particle_systems.open[0].emitter = Some(1);
    desk.click(icons::ARROW_UP, draw);
    assert_eq!(names(&file(&desk)), ["Wisps", "Sparks"]);
    assert_eq!(file(&desk).emitters[1].starts[0].emitter, "Wisps", "a move isn't a rename");
    desk.state().particle_systems.open[0].emitter = Some(1);
    desk.state().particle_systems.open[0].now.emitters[1].starts[0].emitter = "Gone".into();
    assert!(says(&mut desk, "The emitter \"Sparks\" starts \"Gone\", which isn't an emitter of this system"));
    let bin = icons::TRASH.to_owned();
    let drawn = desk.draw(vec![], draw);
    let bins: Vec<egui::Rect> = drawn.iter().filter(|(text, _)| *text == bin).map(|(_, rect)| *rect).collect();
    // The start's bin is the lowest (the list's own is beside the others under it, on the left).
    let lowest = bins.iter().filter(|rect| rect.left() > 400.0).max_by(|a, b| a.top().total_cmp(&b.top())).copied().unwrap_or_else(|| panic!("{bins:?}"));
    desk.press(lowest.center(), true, draw);
    desk.press(lowest.center(), false, draw);
    desk.draw(vec![], draw);
    assert!(file(&desk).emitters[1].starts.is_empty(), "deleted");
}

/// The Name row: typing passes through a name another emitter has without a change; the
/// name is the emitter's own once typing ends (a number after it if it's taken), and
/// what starts it follows from the name it had as typing began; Esc gives it up.
#[test]
fn a_name_typed_in_its_row_is_its_own_and_starts_follow_it() {
    let mut desk = desk("particles_name_row");
    // Sparks, Smoke, Smoke 2; Sparks starts Smoke 2.
    let mut system = file(&desk);
    system.emitters.push(Emitter { name: "Smoke 2".into(), ..default() });
    system.emitters[0].starts.push(EmitterStart { emitter: "Smoke 2".into(), ..default() });
    std::fs::write(desk.root.join(FILE), system.to_text()).unwrap();
    desk.state().particle_systems.open[0].looked = f64::NEG_INFINITY;
    desk.state().particle_systems.open[0].stamp = None;
    desk.draw(vec![], draw);
    assert_eq!(names(&desk.state().particle_systems.open[0].now), ["Sparks", "Smoke", "Smoke 2"], "read again");
    set_up(desk.app.world_mut(), Some("Smoke 2"), Some("name"));
    let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    let type_in = |desk: &mut Desk, events: Vec<egui::Event>| {
        let drawn = desk.draw(vec![], draw);
        let label = drawn.iter().find(|(text, rect)| text == "Name" && rect.left() > 600.0).expect("the Name row").1;
        let beside = |rect: &egui::Rect| rect.left() > label.right() && (rect.center().y - label.center().y).abs() < 6.0;
        let at = drawn.iter().find(|(_, rect)| beside(rect)).unwrap_or_else(|| panic!("no Name box: {drawn:?}")).1.center();
        desk.press(at, true, draw);
        desk.press(at, false, draw);
        desk.draw(vec![], draw);
        desk.draw(vec![key(egui::Key::A, egui::Modifiers::COMMAND)], draw);
        for event in events {
            desk.draw(vec![event], draw);
        }
        desk.draw(vec![], draw);
        desk.draw(vec![], draw);
    };
    let enter = key(egui::Key::Enter, egui::Modifiers::NONE);
    // Through "Smoke" (taken) to "Smokey": only the end counts.
    type_in(&mut desk, vec![egui::Event::Text("Smoke".into())]);
    let one = &desk.state().particle_systems.open[0];
    assert_eq!(names(&one.now), ["Sparks", "Smoke", "Smoke 2"], "nothing while typing");
    assert_eq!(one.now.emitters[0].starts[0].emitter, "Smoke 2");
    desk.draw(vec![egui::Event::Text("y".into())], draw);
    desk.draw(vec![enter.clone()], draw);
    desk.draw(vec![], draw);
    desk.draw(vec![], draw);
    assert_eq!(names(&file(&desk)), ["Sparks", "Smoke", "Smokey"]);
    assert_eq!(file(&desk).emitters[0].starts[0].emitter, "Smokey", "the start follows from the name it had");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Rename Emitter"));
    // A name that's taken, ended there: given a number.
    type_in(&mut desk, vec![egui::Event::Text("Sparks".into()), enter]);
    assert_eq!(names(&file(&desk)), ["Sparks", "Smoke", "Sparks 2"]);
    assert_eq!(file(&desk).emitters[0].starts[0].emitter, "Sparks 2");
    // Typed, then another emitter clicked in the list: kept, the start following it.
    type_in(&mut desk, vec![egui::Event::Text("Embers".into())]);
    assert_eq!(names(&file(&desk)), ["Sparks", "Smoke", "Sparks 2"], "nothing while typing");
    let drawn = desk.draw(vec![], draw);
    let row = drawn.iter().find(|(text, rect)| text == "Smoke" && rect.left() < 300.0).expect("Smoke in the list").1.center();
    desk.press(row, true, draw);
    desk.press(row, false, draw);
    desk.draw(vec![], draw);
    desk.draw(vec![], draw);
    assert_eq!(desk.state().particle_systems.emitter_with_keys(), Some(1), "Smoke chosen");
    assert_eq!(names(&file(&desk)), ["Sparks", "Smoke", "Embers"]);
    assert_eq!(file(&desk).emitters[0].starts[0].emitter, "Embers");
    // Typed, then the box not drawn as another is chosen (its keys never said lost): kept.
    type_in(&mut desk, vec![egui::Event::Text("Steam".into())]);
    desk.state().particle_systems.open[0].emitter = Some(0);
    desk.draw(vec![], draw);
    desk.draw(vec![], draw);
    assert_eq!(names(&file(&desk)), ["Sparks", "Steam", "Embers"]);
    assert!(desk.state().particle_systems.open[0].naming.is_none(), "nothing left typed");
    // Typed, then the list changed under it (the typed one deleted): it lands on no other.
    desk.state().particle_systems.open[0].emitter = Some(1);
    desk.state().particle_systems.open[0].naming = Some(("Steam".into(), "Lost".into()));
    command(&mut desk, MenuCommand::Delete);
    assert_eq!(names(&file(&desk)), ["Sparks", "Embers"], "deleted; Embers not renamed");
    assert!(desk.state().particle_systems.open[0].naming.is_none());
    // Esc gives it up.
    type_in(&mut desk, vec![egui::Event::Text("Gone".into()), key(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert_eq!(names(&file(&desk)), ["Sparks", "Embers"]);
    let problems = desk.state().particle_systems.open[0].now.problems();
    assert!(!problems.iter().any(|problem| problem.contains("two emitters") || problem.contains("isn't an emitter")), "names unique, starts found: {problems:?}");
}

#[test]
fn a_new_one_has_an_emitter_and_a_name_of_its_own() {
    let desk = Desk::new("particles_new");
    let first = new_asset(&desk.root, "Effects").unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(first, "Effects/New Particle System.particles.ron");
    let system = ParticleSystem::from_text(&std::fs::read_to_string(desk.root.join(&first)).unwrap()).unwrap();
    assert_eq!(names(&system), ["Smoke"]);
    let second = new_asset(&desk.root, "Effects").unwrap();
    assert_ne!(second, first);
    assert!(new_asset(&desk.root, "levels").is_err(), "not where levels go");
}

#[test]
fn undo_says_what_it_takes_back() {
    let one = ParticleSystem::from_text(SPARKS).unwrap();
    let mut other = one.clone();
    other.emitters.swap(0, 1);
    assert_eq!(what_changed(&one, &other), "Move Emitter");
    other = one.clone();
    other.emitters[1].name = "Steam".into();
    assert_eq!(what_changed(&one, &other), "Rename Emitter");
    other = one.clone();
    other.emitters[0].particles.burst = 10;
    assert_eq!(what_changed(&one, &other), "Change Emitter Settings");
    assert_eq!(what_changed(&one, &ParticleSystem::default()), "Delete Emitter");
}

/// The tab, then the colour picker's end of the frame, as the editor runs them.
fn picking(ctx: &egui::Context, world: &mut World, root: &Path) {
    draw(ctx, world, root);
    colour_picker::end_now(ctx, None, false, None, [false; 2], 0);
}

/// A frame with the picker changed first by `change`; gives the picker after it.
fn pick_frame(desk: &mut Desk, change: impl FnOnce(&egui::Context, &mut Option<colour_picker::ColourPick>)) -> Option<colour_picker::ColourPick> {
    let (mut change, mut after) = (Some(change), None);
    desk.draw(vec![], |ctx, world, root| {
        let mut pick = colour_picker::current(ctx);
        if let Some(change) = change.take() {
            change(ctx, &mut pick);
        }
        colour_picker::store(ctx, pick);
        picking(ctx, world, root);
        after = colour_picker::current(ctx);
    });
    after
}

fn colours(desk: &Desk) -> Vec<[f32; 4]> {
    file(desk).emitters.iter().map(|emitter| emitter.particles.color).collect()
}

#[test]
fn a_colour_picker_stays_open_on_its_emitter_and_ends_on_another() {
    let mut desk = desk("particles_colour");
    let was = colours(&desk);
    pick_frame(&mut desk, |ctx, _| colour_picker::open_of(ctx, "emitter_first"));
    let pick = pick_frame(&mut desk, |_, _| {}).expect("still open a frame later");
    let listing = desk.state().particle_systems.open[0].listing.0;
    assert_eq!(pick.owner, Some(Owner::Asset(colour_owner(FILE, listing, 0))), "the tab's, for its file and emitter");
    // What's picked reaches the emitter, written as a change of the tab.
    pick_frame(&mut desk, |_, pick| pick.as_mut().unwrap().set_colour([1.0, 0.0, 0.0, 1.0]));
    for _ in 0..2 {
        assert!(pick_frame(&mut desk, |_, _| {}).is_some());
    }
    assert_eq!(colours(&desk), [[1.0, 0.0, 0.0, 1.0], was[1]]);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Emitter Settings"));
    // Another emitter shown: it ends, keeping the colour, and copies it to nothing.
    desk.state().particle_systems.open[0].emitter = Some(1);
    for _ in 0..2 {
        assert!(pick_frame(&mut desk, |_, _| {}).is_none(), "ended");
    }
    assert_eq!(colours(&desk), [[1.0, 0.0, 0.0, 1.0], was[1]], "Smoke's as it was");
    // Cancel puts the colour from before back.
    pick_frame(&mut desk, |ctx, _| colour_picker::open_of(ctx, "emitter_first"));
    pick_frame(&mut desk, |_, pick| pick.as_mut().unwrap().set_colour([0.0, 0.0, 1.0, 1.0]));
    pick_frame(&mut desk, |_, _| {});
    assert_eq!(colours(&desk)[1], [0.0, 0.0, 1.0, 1.0]);
    pick_frame(&mut desk, |_, pick| pick.as_mut().unwrap().end = Some(colour_picker::End::Cancel));
    for _ in 0..2 {
        assert!(pick_frame(&mut desk, |_, _| {}).is_none());
    }
    assert_eq!(colours(&desk), [[1.0, 0.0, 0.0, 1.0], was[1]], "cancelled");
    // Cancelled with its row gone (another emitter shown): its colour isn't kept for later.
    pick_frame(&mut desk, |ctx, _| colour_picker::open_of(ctx, "emitter_first"));
    pick_frame(&mut desk, |_, pick| pick.as_mut().unwrap().set_colour([0.0, 0.0, 1.0, 1.0]));
    pick_frame(&mut desk, |_, _| {});
    pick_frame(&mut desk, |_, pick| pick.as_mut().unwrap().end = Some(colour_picker::End::Cancel));
    desk.state().particle_systems.open[0].emitter = Some(0);
    pick_frame(&mut desk, |_, _| {});
    desk.state().particle_systems.open[0].emitter = Some(1);
    pick_frame(&mut desk, |_, _| {});
    assert_eq!(colours(&desk)[1], [0.0, 0.0, 1.0, 1.0], "nothing put back later");

    // A delete while it's open: it ends, and the emitter now in that place keeps its colour.
    desk.click(&format!("{}  Emitter", icons::PLUS), picking);
    desk.click("Dust", picking);
    let was = colours(&desk);
    assert_eq!(names(&file(&desk)), ["Sparks", "Smoke", "Dust"]);
    assert_ne!(was[0], was[2]);
    desk.state().particle_systems.open[0].emitter = Some(1);
    pick_frame(&mut desk, |ctx, _| colour_picker::open_of(ctx, "emitter_first"));
    pick_frame(&mut desk, |_, pick| pick.as_mut().unwrap().set_colour([0.0, 1.0, 0.0, 1.0]));
    assert!(pick_frame(&mut desk, |_, _| {}).is_some());
    assert_eq!(colours(&desk)[1], [0.0, 1.0, 0.0, 1.0], "Smoke's picked");
    command(&mut desk, MenuCommand::Delete);
    for _ in 0..2 {
        assert!(pick_frame(&mut desk, |_, _| {}).is_none(), "ended by the delete");
    }
    assert_eq!(names(&file(&desk)), ["Sparks", "Dust"]);
    assert_eq!(colours(&desk), [was[0], was[2]], "Dust, now in its place, as it was");

    // An undo of a move while it's open (Cancel first, then the undo, as the menu runs
    // them) puts no colour into the one now in its place, and leaves Redo.
    desk.state().particle_systems.open[0].emitter = Some(0);
    desk.click(icons::ARROW_DOWN, picking);
    assert_eq!(names(&file(&desk)), ["Dust", "Sparks"]);
    pick_frame(&mut desk, |ctx, _| colour_picker::open_of(ctx, "emitter_first"));
    assert!(pick_frame(&mut desk, |_, _| {}).is_some(), "open on Sparks");
    pick_frame(&mut desk, |_, pick| pick.as_mut().unwrap().end = Some(colour_picker::End::Cancel));
    undo(&mut desk, false);
    for _ in 0..2 {
        assert!(pick_frame(&mut desk, |_, _| {}).is_none());
    }
    assert_eq!(names(&file(&desk)), ["Sparks", "Dust"], "the move undone");
    assert_eq!(colours(&desk), [was[0], was[2]], "no colour put into Dust");
    assert_eq!(desk.state().tab_steps().1.as_deref(), Some("Move Emitter"), "Redo kept");
}

/// Its file looked at again now (it's looked at once a second).
fn look_again(desk: &mut Desk) {
    std::thread::sleep(std::time::Duration::from_millis(30));
    desk.state().particle_systems.open[0].looked = f64::MIN;
    desk.draw(vec![], draw);
}

#[test]
fn its_file_changed_outside_is_read_again_unless_it_cant_be_or_a_change_is_held() {
    let mut desk = desk("particles_follow");
    let write = |desk: &Desk, text: &str| std::fs::write(desk.root.join(FILE), text).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    write(&desk, &SPARKS.replace("burst: 45", "burst: 12"));
    look_again(&mut desk);
    assert_eq!(desk.state().particle_systems.open[0].now.emitters[0].particles.burst, 12);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Read Again"));
    assert!(says(&mut desk, "burst 12"));
    undo(&mut desk, false);
    assert_eq!(file(&desk).emitters[0].particles.burst, 45, "an undo step as any");

    // One that can't be read is said, and not written over.
    let broken = "(emitters: [ (name: ";
    write(&desk, broken);
    look_again(&mut desk);
    assert!(says(&mut desk, "Its file can't be read now"));
    for _ in 0..3 {
        desk.draw(vec![], draw);
    }
    assert_eq!(std::fs::read_to_string(desk.root.join(FILE)).unwrap(), broken);
    assert_eq!(desk.state().particle_systems.open[0].now.emitters[0].particles.burst, 45, "shown as it was");

    // Nothing is read while a change is held (being dragged or typed).
    write(&desk, &SPARKS.replace("burst: 45", "burst: 30"));
    let one = &mut desk.state().into_inner().particle_systems.open[0];
    one.held = Some(one.now.clone());
    look_again(&mut desk);
    assert_eq!(desk.state().particle_systems.open[0].now.emitters[0].particles.burst, 45, "held");
    look_again(&mut desk);
    assert_eq!(desk.state().particle_systems.open[0].now.emitters[0].particles.burst, 30, "let go of");
    assert!(!says(&mut desk, "Its file can't be read now"));
}

#[test]
fn a_name_has_the_room_before_its_note() {
    let mut desk = desk("particles_names");
    let (name, note) = ("Sparks From the Tube", "5.0 /s + burst 10");
    let mut shown = Vec::new();
    desk.draw(vec![], |ctx, _, _| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let width = ui.fonts(|f| f.layout_no_wrap(name.to_owned(), egui::FontId::proportional(13.0), egui::Color32::WHITE).size().x);
            // Room for the name and a little more, as the row lays it out; then plenty.
            for room in [width + 10.0, width + 400.0] {
                let wide = 42.0 + 6.0 + theme::SWITCH_WIDTH + 6.0 + room;
                shown.push(ui.allocate_ui(egui::vec2(wide, 24.0), |ui| note_beside(ui, name, note)).inner);
            }
        });
    });
    assert_eq!(shown, ["", note], "the note left out where the name needs the room");
}

/// Collision has a section of its own, Collides switched on there; a start goes off on a
/// Hit, and plays another particle system (chosen under its row, its Count not used),
/// one that plays this one again through its starts said, as one that plays none.
#[test]
fn collision_and_a_start_playing_another_particle_system() {
    let mut desk = desk("particles_collision");
    set_up(desk.app.world_mut(), None, Some("collision"));
    desk.draw(vec![], draw);
    for what in ["COLLISION", "Collides", "On Hit", "Bounce", "Bounciness", "Friction"] {
        assert!(says(&mut desk, what), "{what}");
    }
    click_beside(&mut desk, "Collides");
    assert!(file(&desk).emitters[0].particles.collision.on, "on, written");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Emitter Settings"));
    assert!(file(&desk).to_text().contains("collision: ("), "kept in its file once it's not as by default");
    assert!(!file(&desk).emitters[1].particles.collision.on, "the other's own");

    set_up(desk.app.world_mut(), None, Some("starts"));
    desk.draw(vec![], draw);
    click_button(&mut desk, &format!("{}  Start", icons::PLUS));
    desk.click("Death", draw);
    desk.click("Hit", draw);
    assert_eq!(file(&desk).emitters[0].starts[0].on, ParticleEvent::Hit, "chosen in its dropdown");
    desk.state().particle_systems.open[0].now.emitters[0].starts[0].system = Some(String::new());
    assert!(says(&mut desk, "Particle System") && says(&mut desk, "A start of the emitter \"Sparks\" plays no particle system"));
    // Another that plays this one again: a loop through two files.
    std::fs::write(desk.root.join("Splash.particles.ron"), format!(r#"(emitters: [(name: "Bits", starts: [(on: Death, system: Some({FILE:?}))])])"#)).unwrap();
    desk.state().particle_systems.open[0].now.emitters[0].starts[0].system = Some("Splash.particles.ron".into());
    assert!(says(&mut desk, "It plays itself again through the particle systems its starts play"));
    desk.state().particle_systems.open[0].now.emitters[0].starts[0].system = Some("Gone.particles.ron".into());
    assert!(says(&mut desk, "It plays \"Gone.particles.ron\", which can't be read"));
    assert!(!says(&mut desk, "plays itself again"));
    // Its Emitter dropdown: the system's emitters, and Particle System.
    desk.click("Particle System", draw);
    desk.click("Smoke", draw);
    assert_eq!(desk.state().particle_systems.open[0].now.emitters[0].starts[0], EmitterStart { on: ParticleEvent::Hit, emitter: "Smoke".into(), ..default() }, "an emitter chosen in its place");
}

/// Parameters under the emitters: + Parameter adds a Number or a Colour with a name of its
/// own, each an undo step; a name typed in its row becomes its name once typing ends, what's
/// bound to it following; deleted, what's bound to it goes too, Undo bringing both back.
#[test]
fn parameters_are_added_renamed_with_their_bindings_and_deleted() {
    let mut desk = desk("particles_parameters");
    assert!(says(&mut desk, "PARAMETERS") && says(&mut desk, "None yet: + Parameter adds"), "an empty list says how to add one");
    for kind in ["Number", "Number", "Colour"] {
        click_button(&mut desk, &format!("{}  Parameter", icons::PLUS));
        // The menu's, over the left (the Bindings section has a Colour row too).
        let drawn = desk.draw(vec![], draw);
        let at = drawn.iter().find(|(text, rect)| text == kind && rect.left() < 400.0).unwrap_or_else(|| panic!("no {kind}: {drawn:?}")).1.center();
        desk.press(at, true, draw);
        desk.press(at, false, draw);
        desk.draw(vec![], draw);
    }
    let parameters = file(&desk).parameters;
    let named: Vec<(&str, ParameterValue)> = parameters.iter().map(|parameter| (parameter.name.as_str(), parameter.value)).collect();
    assert_eq!(named, [("New Number", ParameterValue::Number(1.0)), ("New Number 2", ParameterValue::Number(1.0)), ("New Colour", ParameterValue::Colour([1.0; 4]))]);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Add Parameter"));
    // Sparks' Burst bound to the first, as the Bindings row would.
    let one = &mut desk.state().particle_systems.open[0];
    one.now.emitters[0].bindings.push(ParameterBinding { setting: EmitterSetting::Burst, parameter: "New Number".into() });
    desk.draw(vec![], draw);
    // Its name typed in its row: nothing while typing, then its own and its binding's.
    let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let drawn = desk.draw(vec![], draw);
    let at = drawn.iter().find(|(text, rect)| text == "New Number" && rect.left() < 300.0).expect("its name box").1.center();
    desk.press(at, true, draw);
    desk.press(at, false, draw);
    desk.draw(vec![egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND }], draw);
    desk.draw(vec![egui::Event::Text("Amount".into())], draw);
    assert_eq!(file(&desk).parameters[0].name, "New Number", "nothing while typing");
    desk.draw(vec![key(egui::Key::Enter)], draw);
    desk.draw(vec![], draw);
    desk.draw(vec![], draw);
    let now = file(&desk);
    assert_eq!(now.parameters[0].name, "Amount");
    assert_eq!(now.emitters[0].bindings, [ParameterBinding { setting: EmitterSetting::Burst, parameter: "Amount".into() }], "its binding follows");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Rename Parameter"));
    // A name taken: given a number; an empty one: nothing.
    let one = &mut desk.state().particle_systems.open[0];
    let before = one.now.clone();
    one.rename_parameter(1, "Amount");
    assert_eq!(one.now.parameters[1].name, "Amount 2");
    one.rename_parameter(1, "  ");
    assert_eq!(one.now.parameters[1].name, "Amount 2");
    // Deleted with its binding; Undo brings both back.
    let one = &mut desk.state().particle_systems.open[0];
    one.delete_parameter(0);
    assert!(one.now.emitters[0].bindings.is_empty(), "what's bound to it goes with it");
    // A change made here, as the tab's buttons make one.
    one.held = Some(before);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk).parameters.len(), 2);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Delete Parameter"));
    undo(&mut desk, false);
    let back = file(&desk);
    assert_eq!((back.parameters.len(), back.emitters[0].bindings.len()), (3, 1));
    assert!(!back.problems().iter().any(|problem| problem.contains("parameter")), "names unique, bindings found: {:?}", back.problems());
}

/// Bindings: a row for each setting that can be bound, a dropdown each of None and the
/// parameters of its kind; chosen, it's written; one naming a parameter that's gone is
/// said. The preview plays the defaults (nothing set on it).
#[test]
fn an_emitters_settings_are_bound_to_parameters_in_its_bindings() {
    let mut desk = desk("particles_bindings");
    set_up(desk.app.world_mut(), None, Some("bindings"));
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "BINDINGS") && says(&mut desk, "The system has no parameters"), "found by its search, saying how to add one");
    let one = &mut desk.state().particle_systems.open[0];
    one.now.parameters = vec![
        UserParameter { name: "Amount".into(), value: ParameterValue::Number(2.0) },
        UserParameter { name: "Tint".into(), value: ParameterValue::Colour([1.0, 0.5, 0.0, 1.0]) },
    ];
    desk.draw(vec![], draw);
    for row in ["Rate", "Burst", "Life", "Size", "Speed", "Colour"] {
        assert!(says(&mut desk, row), "{row}");
    }
    // Burst's dropdown: None and the number parameter, not the colour.
    let drawn = desk.draw(vec![], draw);
    let label = drawn.iter().find(|(text, rect)| text == "Burst" && rect.left() > 600.0).expect("the Burst row").1;
    let beside = |rect: &egui::Rect| rect.left() > label.right() + 20.0 && (rect.center().y - label.center().y).abs() < 6.0;
    let at = drawn.iter().find(|(text, rect)| text == "None" && beside(rect)).unwrap_or_else(|| panic!("no dropdown: {drawn:?}")).1.center();
    desk.press(at, true, draw);
    desk.press(at, false, draw);
    let open = desk.draw(vec![], draw);
    let in_list = |rect: &egui::Rect| rect.left() > label.right() + 20.0;
    assert!(open.iter().any(|(text, rect)| text == "Amount" && in_list(rect)) && !open.iter().any(|(text, rect)| text == "Tint" && in_list(rect)), "{open:?}");
    let at = open.iter().find(|(text, rect)| text == "Amount" && in_list(rect)).unwrap().1.center();
    desk.press(at, true, draw);
    desk.press(at, false, draw);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk).emitters[0].bindings, [ParameterBinding { setting: EmitterSetting::Burst, parameter: "Amount".into() }]);
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Binding"));
    // The preview plays it with its default: twice the burst.
    let look = desk.state().particle_systems.open[0].look;
    assert!(desk.app.world().get::<ModelLook>(look).unwrap().particles.is_some());
    let played = &desk.state().particle_systems.open[0].played;
    let emitter = &played.emitters[0];
    assert_eq!(emitter.bound_settings(&|name| played.value_of(name, &[])).burst, 90);
    // A binding to what isn't there: in the warning colour, and said at the top.
    desk.state().particle_systems.open[0].now.emitters[0].bindings[0].parameter = "Gone".into();
    assert!(says(&mut desk, "Gone") && says(&mut desk, "which this system doesn't have"));
}

#[test]
fn undo_says_which_parameter_change_it_takes_back() {
    let one = ParticleSystem::from_text(SPARKS).unwrap();
    let mut other = one.clone();
    other.parameters.push(UserParameter { name: "Amount".into(), value: ParameterValue::Number(1.0) });
    assert_eq!(what_changed(&one, &other), "Add Parameter");
    assert_eq!(what_changed(&other, &one), "Delete Parameter");
    let mut renamed = other.clone();
    renamed.parameters[0].name = "Count".into();
    assert_eq!(what_changed(&other, &renamed), "Rename Parameter");
    let mut changed = other.clone();
    changed.parameters[0].value = ParameterValue::Number(2.0);
    assert_eq!(what_changed(&other, &changed), "Change Parameter Default");
}

/// Simulate On in the Emitter section: Graphics Card chosen in its dropdown of radio
/// buttons, written to the file as one undo step, a note saying what's left out there.
#[test]
fn simulate_on_is_chosen_in_the_emitter_section_with_a_note() {
    let mut desk = desk("particles_simulate_on");
    set_up(desk.app.world_mut(), None, Some("simulate"));
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "Simulate On") && says(&mut desk, "Processor"));
    assert!(!says(&mut desk, "On the graphics card"), "no note on the processor");
    desk.click("Processor", draw);
    desk.click("Graphics Card", draw);
    assert_eq!(file(&desk).emitters[0].particles.simulate_on, SimulateOn::GraphicsCard, "chosen, written");
    assert_eq!(desk.state().tab_steps().0.as_deref(), Some("Change Emitter Settings"));
    assert!(says(&mut desk, "On the graphics card: up to 131072 out at once"), "what's left out there said");
    assert!(says(&mut desk, "Collision and Starts (its own, and others' of it) are left out there"));
    assert_eq!(file(&desk).emitters[1].particles.simulate_on, SimulateOn::Processor, "the other's own");
}
