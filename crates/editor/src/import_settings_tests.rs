use super::*;
use crate::import::tests::Desk;

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    for file in ["Meshes/sofa.glb", "Meshes/wood.png", "Meshes/hum.ogg", "levels/A.level.ron"] {
        std::fs::write(desk.root.join(file), "x").unwrap();
    }
    show_settings(&mut desk, "Meshes/sofa.glb");
    desk
}

fn show_settings(desk: &mut Desk, path: &str) {
    open(desk.app.world_mut(), path);
    desk.draw(vec![], draw);
}

fn file(desk: &Desk, path: &str) -> Option<String> {
    let text = std::fs::read_to_string(settings_file(&desk.root.join(path))).ok()?;
    Some(text.split_whitespace().collect())
}

/// Chooses `choice` in the dropdown that shows `now`.
fn choose(desk: &mut Desk, now: &str, choice: &str) {
    desk.click(now, draw);
    desk.click(choice, draw);
    desk.draw(vec![], draw);
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

#[test]
fn a_change_is_written_at_once_and_undo_takes_it_back() {
    let mut desk = desk("settings_undo");
    assert!(says(&mut desk, "Sofa") && says(&mut desk, "What's drawn") && says(&mut desk, "Project Setting (Blocky)"));
    assert_eq!(file(&desk, "Meshes/sofa.glb"), None, "as usual: no file");
    choose(&mut desk, "What's drawn", "Box");
    assert_eq!(file(&desk, "Meshes/sofa.glb").as_deref(), Some("(collision:Box,)"));
    choose(&mut desk, "As it is", "256 px");
    assert_eq!(file(&desk, "Meshes/sofa.glb").as_deref(), Some("(collision:Box,textures:(largest:256,),)"));
    assert_eq!(desk.state().settings_steps(), (Some("Edit Largest Side".into()), None));

    let root = desk.root.clone();
    let undo = |desk: &mut Desk, redo: bool| undo_or_redo_in(desk.app.world_mut(), &root, redo);
    undo(&mut desk, false);
    assert_eq!(file(&desk, "Meshes/sofa.glb").as_deref(), Some("(collision:Box,)"));
    undo(&mut desk, false);
    assert_eq!(file(&desk, "Meshes/sofa.glb"), None);
    undo(&mut desk, false); // nothing left
    assert_eq!(desk.state().settings_steps(), (None, Some("Edit Solid As".into())));
    undo(&mut desk, true);
    assert!(says(&mut desk, "Box"));
    // Its steps follow it when it's renamed.
    std::fs::rename(root.join("Meshes/sofa.glb"), root.join("Meshes/couch.glb")).unwrap();
    std::fs::rename(root.join("Meshes/sofa.glb.import.ron"), root.join("Meshes/couch.glb.import.ron")).unwrap();
    follow_move(desk.app.world_mut(), "Meshes/sofa.glb", "Meshes/couch.glb");
    undo(&mut desk, false);
    assert_eq!(file(&desk, "Meshes/couch.glb"), None);
}

#[test]
fn it_shows_the_asset_chosen_and_keeps_to_its_own() {
    let mut desk = desk("settings_follow");
    show_settings(&mut desk, "Meshes/wood.png");
    assert!(says(&mut desk, "Wood") && says(&mut desk, "Automatic") && !says(&mut desk, "What's drawn"));
    choose(&mut desk, "Automatic", "Data");
    assert_eq!(file(&desk, "Meshes/wood.png").as_deref(), Some("(holds:Data,)"));
    desk.state().content.select("Meshes/hum.ogg");
    assert!(says(&mut desk, "When Loaded"));
    // A level has none: the one before stays, its name says so.
    desk.state().content.select("levels/A.level.ron");
    assert!(says(&mut desk, "When Loaded"));
    assert_eq!((file(&desk, "Meshes/sofa.glb"), file(&desk, "Meshes/hum.ogg")), (None, None));

    // Chosen while a setting is still being changed: that's the first one's.
    desk.state().content.select("Meshes/wood.png");
    says(&mut desk, "Data");
    let tab = &mut desk.state().into_inner().import_settings;
    tab.busy = true;
    tab.shown.as_mut().unwrap().now = ImportSettings::Texture(TextureImport { largest: 64, ..default() });
    desk.state().content.select("Meshes/sofa.glb");
    desk.draw(vec![], draw);
    assert_eq!(file(&desk, "Meshes/wood.png").as_deref(), Some("(largest:64,)"));
    assert!(says(&mut desk, "What's drawn"), "then the other");
    assert_eq!(file(&desk, "Meshes/sofa.glb"), None);

    // Deleted: nothing to show.
    std::fs::remove_file(desk.root.join("Meshes/sofa.glb")).unwrap();
    desk.state().import_settings.shown.as_mut().unwrap().looked = -10.0;
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "Choose a model, a texture or a sound"));
}

#[test]
fn a_settings_file_that_cant_be_read_is_said_and_not_written_over() {
    let mut desk = desk("settings_broken");
    let settings = settings_file(&desk.root.join("Meshes/wood.png"));
    std::fs::write(&settings, "(filter: Blury)").unwrap();
    show_settings(&mut desk, "Meshes/wood.png");
    assert!(says(&mut desk, "wood.png.import.ron can't be read"));
    desk.click("As it is", draw); // greyed out
    desk.draw(vec![], draw);
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), "(filter: Blury)");
    desk.click("Start Over", draw);
    assert!(!settings.exists() && !says(&mut desk, "can't be read"));

    // Written by someone else: shown, and Undo goes back to what was there.
    std::fs::write(&settings, "(filter: Smooth)").unwrap();
    desk.state().import_settings.shown.as_mut().unwrap().looked = -10.0;
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "Smooth"));
    let root = desk.root.clone();
    undo_or_redo_in(desk.app.world_mut(), &root, false);
    assert!(!settings.exists());
}

/// Its keys: Undo is the tab's own, the level's selection waits, Save Level's stay.
#[test]
fn with_the_keys_undo_is_the_tabs_and_saving_the_levels() {
    use crate::{history::EditorHistory, menu::{MenuCommand, MenuContext}};
    let mut desk = desk("settings_keys");
    choose(&mut desk, "What's drawn", "Not solid");
    let now = |desk: &mut Desk| MenuContext::new(false, &desk.state(), &EditorHistory::default(), &default());
    let tabs = now(&mut desk);
    assert!(tabs.import_keys && !tabs.data.keys);
    assert_eq!(tabs.undo.as_deref(), Some("Edit Solid As"));
    assert!(MenuCommand::Undo.why_not(&tabs).is_none() && MenuCommand::Redo.why_not(&tabs).is_some());
    assert_eq!(MenuCommand::SaveLevel.why_not(&tabs), None);
    desk.state().level_has_keys();
    let levels = now(&mut desk);
    assert!(!levels.import_keys && levels.undo.is_none());
}

/// What's typed counts also when the click that ends the typing hides the tab, or goes
/// into another panel's text box; a number still being dragged doesn't.
#[test]
fn whats_typed_is_kept_when_the_tab_goes() {
    let mut desk = desk("settings_typed");
    let root = desk.root.clone();
    let gone = |desk: &mut Desk| {
        let root = root.clone();
        desk.press(egui::pos2(690.0, 790.0), false, |_, world, _| not_drawn_in(world, &root));
    };
    desk.click("1.0", draw);
    desk.draw(vec![egui::Event::Text("2".into())], draw);
    desk.press(egui::pos2(690.0, 790.0), true, draw);
    gone(&mut desk);
    assert_eq!(file(&desk, "Meshes/sofa.glb").as_deref(), Some("(scale:2.0,)"));
    show_settings(&mut desk, "Meshes/sofa.glb");
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Scale"));

    let at = desk.place_of("2.0", draw);
    desk.press(at, true, draw);
    desk.draw(vec![egui::Event::PointerMoved(at + egui::vec2(60.0, 0.0))], draw);
    desk.draw(vec![egui::Event::PointerMoved(at + egui::vec2(120.0, 0.0))], draw);
    let shown = desk.state().import_settings.shown.as_ref().unwrap().now.clone();
    assert!(!matches!(&shown, ImportSettings::Model(model) if model.scale == 2.0), "dragged: {shown:?}");
    gone(&mut desk);
    assert_eq!(file(&desk, "Meshes/sofa.glb").as_deref(), Some("(scale:2.0,)"));

    show_settings(&mut desk, "Meshes/sofa.glb");
    let mut search = String::new();
    let mut beside = |ctx: &egui::Context, world: &mut World, root: &Path| {
        egui::SidePanel::left("other").exact_width(150.0).show(ctx, |ui| ui.add(egui::TextEdit::singleline(&mut search).hint_text("Elsewhere")));
        draw(ctx, world, root);
    };
    desk.click("2.0", &mut beside);
    desk.draw(vec![egui::Event::Text("3".into())], &mut beside);
    desk.click("Elsewhere", &mut beside);
    desk.draw(vec![egui::Event::Text("lamp".into())], &mut beside);
    assert_eq!(file(&desk, "Meshes/sofa.glb").as_deref(), Some("(scale:3.0,)"), "while it's typed elsewhere");
}

/// `path` shown, as a sound of `seconds` read from its file.
fn sound_of(desk: &mut Desk, path: &str, seconds: f64) {
    let samples = (seconds * 1000.0) as u32 * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(1000u32.to_le_bytes());
    wav.extend(2000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(samples.to_le_bytes());
    wav.extend(vec![0; samples as usize]);
    // (Its length from its header: then it's read again, as it's another file.)
    std::fs::write(desk.root.join(path), wav).unwrap();
    show_settings(desk, path);
}

/// A sound's loop region: turned on once its length is known, its end typed, kept in its
/// file and undone; Unpacked changed beside it is a step of its own.
#[test]
fn a_sounds_loop_region_is_set_by_numbers() {
    let mut desk = desk("settings_loop");
    show_settings(&mut desk, "Meshes/hum.ogg");
    let drawn = desk.draw(vec![], draw);
    let rect = |what: &str| drawn.iter().find(|(text, _)| text == what).unwrap_or_else(|| panic!("no {what}")).1;
    assert!(drawn.iter().any(|(text, _)| text == "Loop Start") && drawn.iter().any(|(text, _)| text == "Loop End"));
    // Its box, at the start of the row's other half: not while its length isn't known.
    let on = egui::pos2(rect("When Loaded").min.x, rect("Loop Region").center().y);
    let tick = |desk: &mut Desk| {
        desk.press(on, true, draw);
        desk.press(on, false, draw);
        desk.draw(vec![], draw);
    };
    tick(&mut desk);
    assert_eq!(file(&desk, "Meshes/hum.ogg"), None, "its length isn't known");
    sound_of(&mut desk, "Meshes/hum.ogg", 2.0);
    tick(&mut desk);
    assert_eq!(file(&desk, "Meshes/hum.ogg").as_deref(), Some("(loop_region:Some((start:0.0,end:2.0,)),)"));
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Loop Region"));
    desk.click("2.0 s", draw);
    desk.draw(vec![egui::Event::Text("0.5".into())], draw);
    desk.press(egui::pos2(690.0, 790.0), true, draw);
    desk.press(egui::pos2(690.0, 790.0), false, draw);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk, "Meshes/hum.ogg").as_deref(), Some("(loop_region:Some((start:0.0,end:0.5,)),)"));
    choose(&mut desk, "When Loaded", "While It Plays");
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Unpacked"));
    let root = desk.root.clone();
    for _ in 0..2 {
        undo_or_redo_in(desk.app.world_mut(), &root, false);
    }
    assert_eq!(file(&desk, "Meshes/hum.ogg").as_deref(), Some("(loop_region:Some((start:0.0,end:2.0,)),)"));
    undo_or_redo_in(desk.app.world_mut(), &root, false);
    assert_eq!(file(&desk, "Meshes/hum.ogg"), None);
}

/// A region in its file that its boxes' ranges wouldn't allow (past its end, shorter than
/// they go, starting after its end) is shown as it is: looking at it changes nothing.
#[test]
fn a_region_out_of_range_is_left_as_it_is() {
    let mut desk = desk("settings_loop_range");
    for (nth, region) in ["(start: 0.0, end: 99.0)", "(start: 0.5, end: 0.5005)", "(start: 5.0, end: 6.0)"].into_iter().enumerate() {
        let path = format!("Meshes/hum {nth}.ogg");
        std::fs::write(desk.root.join(&path), "x").unwrap();
        let text = format!("(loop_region: Some({region}))");
        std::fs::write(settings_file(&desk.root.join(&path)), &text).unwrap();
        sound_of(&mut desk, &path, 2.0);
        for _ in 0..3 {
            desk.draw(vec![], draw);
        }
        assert!(says(&mut desk, "Loop End"), "{region}: shown");
        assert_eq!(std::fs::read_to_string(settings_file(&desk.root.join(&path))).unwrap(), text, "{region}: not written");
        assert_eq!(desk.state().settings_steps(), (None, None), "{region}: no step");
    }
}

/// A sound's subtitle lines: one from a file written before lines had seconds shown as it
/// is (looking changes nothing), with its Time and Seconds; + adds one after it, written at
/// once as a step of its own.
#[test]
fn a_sounds_subtitle_lines_are_shown_and_added() {
    let mut desk = desk("settings_subtitles");
    let path = "Meshes/hum.ogg";
    let older = r#"(subtitles: [(time: 1.0, text: "Hello.")])"#;
    std::fs::write(settings_file(&desk.root.join(path)), older).unwrap();
    sound_of(&mut desk, path, 3.0);
    let drawn = desk.draw(vec![], draw);
    for row in ["SUBTITLES", "Lines", "1 item", "[0]", "Hello.", "Time", "1.0 s", "Seconds", "0.0 s"] {
        assert!(drawn.iter().any(|(text, _)| text == row), "{row}: {drawn:?}");
    }
    assert_eq!(std::fs::read_to_string(settings_file(&desk.root.join(path))).unwrap(), older, "not written");
    desk.click(icons::PLUS, draw);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk, path).as_deref(), Some(r#"(subtitles:[(time:1.0,text:"Hello.",),(time:2.0,text:"",),],)"#));
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Subtitles"));
    assert!(says(&mut desk, "2 items"));
}
