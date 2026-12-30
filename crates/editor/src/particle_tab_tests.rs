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
