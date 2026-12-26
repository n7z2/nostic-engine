use super::*;
use crate::theme;
use bevy::state::app::StatesPlugin;
use nos_engine::EngineMode;

/// An editor with an assets folder of its own, and one outside with files to import.
pub(crate) struct Desk {
    pub app: App,
    pub root: PathBuf,
    pub outside: PathBuf,
    ctx: egui::Context,
    /// The keys held as it draws (Ctrl, Shift).
    pub modifiers: egui::Modifiers,
    /// How big the screen it draws on is.
    pub screen: egui::Vec2,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.root.parent().unwrap());
    }
}

impl Desk {
    pub fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nos_import_files_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (root, outside) = (folder.join("assets"), folder.join("outside"));
        for folder in [&root.join("Meshes"), &root.join("levels"), &outside] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin)).insert_state(EngineMode::Editing).init_resource::<EditorState>().init_resource::<Thumbnails>();
        app.add_event::<FileDragAndDrop>().add_event::<FileReimported>();
        app.insert_resource(ImportedFrom::load(folder.join(".editor/ImportedFrom.ron")));
        app.add_systems(Update, (take_dropped_files, take_chosen_files, finish_checks, finish_copies, say_reimported).chain());
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        Self { app, root, outside, ctx, modifiers: egui::Modifiers::NONE, screen: egui::vec2(700.0, 800.0) }
    }

    pub fn state(&mut self) -> Mut<'_, EditorState> {
        self.app.world_mut().resource_mut::<EditorState>()
    }

    /// A file outside the project.
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let file = self.outside.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        file
    }

    fn import(&mut self, files: &[&PathBuf], folder: &str) {
        let files: Vec<PathBuf> = files.iter().map(|file| (*file).clone()).collect();
        let root = self.root.clone();
        import_into(self.app.world_mut(), &root, &files, folder);
    }

    fn reimport(&mut self, path: &str) {
        let root = self.root.clone();
        reimport_in(self.app.world_mut(), &root, path);
        self.copied();
    }

    /// Frames go on until all is copied.
    fn copied(&mut self) {
        for _ in 0..2000 {
            if self.state().importing.copies.is_empty() && self.state().importing.checks.is_empty() {
                return;
            }
            self.app.update();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("not copied");
    }

    pub fn toasts(&self) -> Vec<String> {
        self.app.world().resource::<EditorState>().toasts.list().iter().map(|t| format!("{} {}", t.text, t.sub_text).trim().to_owned()).collect()
    }

    pub fn said(&self, what: &str) -> bool {
        self.toasts().iter().any(|toast| toast.contains(what))
    }

    /// All there is in the assets, with what it says.
    fn files(&self) -> Vec<(String, String)> {
        fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                match entry.path().is_dir() {
                    true => walk(root, &entry.path(), found),
                    false => {
                        let path = entry.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                        found.push((path, std::fs::read_to_string(entry.path()).unwrap()));
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.root, &self.root, &mut found);
        found.sort();
        found
    }

    /// Draws with `draw`, `events` coming in; gives what's written and where.
    pub fn draw(&mut self, events: Vec<egui::Event>, mut draw: impl FnMut(&egui::Context, &mut World, &Path)) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.screen);
        let input = egui::RawInput { events, screen_rect: Some(screen), modifiers: self.modifiers, ..default() };
        let root = self.root.clone();
        let output = self.ctx.clone().run(input, |ctx| draw(ctx, self.app.world_mut(), &root));
        let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
            _ => None,
        };
        output.shapes.iter().filter_map(text).collect()
    }

    /// The mouse goes to `at`, and its left button down or up there.
    pub fn press(&mut self, at: egui::Pos2, down: bool, draw: impl FnMut(&egui::Context, &mut World, &Path)) {
        let button = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: down, modifiers: self.modifiers };
        self.draw(vec![egui::Event::PointerMoved(at), button], draw);
    }

    /// Where the words `what` are drawn.
    pub fn place_of(&mut self, what: &str, draw: impl FnMut(&egui::Context, &mut World, &Path)) -> egui::Pos2 {
        let drawn = self.draw(vec![], draw);
        drawn.iter().find(|(text, _)| text == what).unwrap_or_else(|| panic!("no {what}: {drawn:?}")).1.center()
    }

    /// Clicks on the words `what`.
    pub fn click(&mut self, what: &str, mut draw: impl FnMut(&egui::Context, &mut World, &Path)) {
        self.draw(vec![], &mut draw);
        let drawn = self.draw(vec![], &mut draw);
        let at = drawn.iter().rev().find(|(text, _)| text == what).unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
        self.draw(vec![egui::Event::PointerMoved(at)], &mut draw);
        for pressed in [true, false] {
            let press = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
            self.draw(vec![press], &mut draw);
        }
    }
}

fn said(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files.iter().map(|(path, text)| (path.to_string(), text.to_string())).collect()
}

#[test]
fn what_can_be_read_is_copied_and_the_rest_refused_with_what_to_do() {
    let mut desk = Desk::new("kinds");
    let files = ["chair.glb", "wood's grain.png", "Hum.OGG", "house.blend", "old.FBX", "photo.psd", "notes", "Hall.level.ron", "a.xyz"].map(|name| desk.file(name, name));
    desk.import(&files.each_ref(), "Meshes");
    desk.copied();
    assert_eq!(desk.files(), said(&[("Meshes/Hum.OGG", "Hum.OGG"), ("Meshes/chair.glb", "chair.glb"), ("Meshes/wood_s grain.png", "wood's grain.png")]));
    for why in ["6 files not imported", "house.blend: export it from Blender as a .glb", "old.FBX: open or import it in Blender", "photo.psd: save it as a .png", "notes: it has no ending", "Hall.level.ron: ", "a.xyz: the engine doesn't read .xyz files", "Imported 3 files"] {
        assert!(desk.said(why), "{why} in {:?}", desk.toasts());
    }
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), "chair.glb", "the original stays");
    assert_eq!(desk.state().content.selected(), Some("Meshes/chair.glb"), "shown in Assets");

    let folder = desk.outside.clone();
    desk.import(&[&folder], "Meshes");
    assert!(desk.said("a folder isn't imported"));
    // Not where the engine keeps its own, nor while playing.
    desk.import(&[&files[0]], "levels");
    assert!(desk.said("have folders of their own"));
    desk.app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    desk.app.update();
    desk.import(&[&files[0]], "");
    assert!(desk.said("Stop playing first"));
    assert_eq!((desk.files().len(), desk.state().importing.copies.len()), (3, 0));
}

#[test]
fn a_taken_name_is_asked_about() {
    let mut desk = Desk::new("taken");
    std::fs::write(desk.root.join("Meshes/chair.glb"), "old").unwrap();
    std::fs::write(desk.root.join("Meshes/chair.glb.import.ron"), "(scale: 2.0)").unwrap();
    let (chair, lamp) = (desk.file("chair.glb", "new"), desk.file("lamp.glb", "lamp"));
    let again = desk.file("more/lamp.glb", "another lamp");

    desk.import(&[&chair, &lamp], "Meshes");
    assert_eq!(desk.files().len(), 2, "nothing before it's answered");
    let drawn = desk.draw(vec![], show);
    let drawn = [drawn, desk.draw(vec![], show)].concat();
    let says = |what: &str| drawn.iter().any(|(text, _)| text.contains(what));
    assert!(says("There's an asset with this name already:") && says("Meshes/chair.glb") && says("1 more with names that are free is imported too."), "{drawn:?}");
    desk.click("Leave It Out", show);
    desk.copied();
    let (old, settings) = (("Meshes/chair.glb", "old"), ("Meshes/chair.glb.import.ron", "(scale: 2.0)"));
    assert_eq!(desk.files(), said(&[old, settings, ("Meshes/lamp.glb", "lamp")]));

    desk.import(&[&chair], "Meshes");
    desk.click("Cancel", show);
    assert!(desk.state().importing.questions.is_empty() && desk.state().importing.copies.is_empty());

    desk.import(&[&chair], "Meshes");
    desk.click("Keep Both", show);
    desk.copied();
    assert_eq!(desk.files()[2..], said(&[("Meshes/chair2.glb", "new"), ("Meshes/lamp.glb", "lamp")]));

    desk.import(&[&chair], "Meshes");
    desk.click("Replace", show);
    desk.copied();
    assert_eq!(desk.files()[..2], said(&[("Meshes/chair.glb", "new"), settings]), "its settings stay");

    // Two of one name in one go: both, also where it says Replace.
    desk.import(&[&lamp, &again], "Meshes");
    desk.click("Replace", show);
    desk.copied();
    assert_eq!(desk.files()[3..], said(&[("Meshes/lamp.glb", "lamp"), ("Meshes/lamp2.glb", "another lamp")]));
}

#[test]
fn an_asset_isnt_imported_onto_itself_and_a_failed_copy_changes_nothing() {
    let mut desk = Desk::new("itself");
    let chair = desk.root.join("Meshes/chair.glb");
    std::fs::write(&chair, "chair").unwrap();
    desk.import(&[&chair], "Meshes");
    assert!(desk.said("it's this very file"));
    // Into another folder it's a copy.
    desk.import(&[&chair], "");
    desk.copied();
    assert_eq!(desk.files(), said(&[("Meshes/chair.glb", "chair"), ("chair.glb", "chair")]));

    let (gone, root) = (desk.outside.join("gone.glb"), desk.root.clone());
    let item = Item { from: gone, to: "chair.glb".into(), with: Vec::new() };
    begin(desk.app.world_mut(), &root, vec![item], Taken::Replace, false);
    desk.copied();
    assert!(desk.said("Nothing imported"), "{:?}", desk.toasts());
    assert_eq!(desk.files(), said(&[("Meshes/chair.glb", "chair"), ("chair.glb", "chair")]), "and no half files");
}

#[test]
fn a_gltf_comes_with_its_files_in_a_folder_of_its_own() {
    let mut desk = Desk::new("gltf");
    let text = r#"{"buffers": [{"uri": "sofa.bin"}], "images": [{"uri": "Textures/red%20cloth.png"}]}"#;
    let sofa = desk.file("sofa.gltf", text);
    desk.import(&[&sofa], "Meshes");
    assert!(desk.said("sofa.bin, which it uses, isn't beside it"));
    desk.file("sofa.bin", "data");
    desk.file("Textures/red cloth.png", "red");
    desk.import(&[&sofa], "Meshes");
    desk.copied();
    let one = [("Meshes/sofa/Textures/red cloth.png", "red"), ("Meshes/sofa/sofa.bin", "data"), ("Meshes/sofa/sofa.gltf", text)];
    assert_eq!(desk.files(), said(&one));
    desk.import(&[&sofa], "Meshes");
    desk.click("Keep Both", show);
    desk.copied();
    let two = [("Meshes/sofa2/Textures/red cloth.png", "red"), ("Meshes/sofa2/sofa.bin", "data"), ("Meshes/sofa2/sofa.gltf", text)];
    assert_eq!(desk.files(), said(&[one, two].concat()));
    // Reimport takes what changed of its files too.
    desk.file("Textures/red cloth.png", "green");
    desk.reimport("Meshes/sofa/sofa.gltf");
    assert_eq!(desk.files()[0].1, "green");
}

#[test]
fn reimport_reads_the_original_again_and_asks_before_losing_changes() {
    let mut desk = Desk::new("again");
    let chair = desk.file("chair.glb", "one");
    desk.import(&[&chair], "Meshes");
    desk.copied();
    desk.file("chair.glb", "two");
    desk.reimport("Meshes/chair.glb");
    assert_eq!(desk.files(), said(&[("Meshes/chair.glb", "two")]));
    assert!(desk.said("Reimported Meshes/chair.glb"));
    desk.reimport("Meshes/chair.glb");
    assert!(desk.said("hasn't changed"), "{:?}", desk.toasts());

    // Known after a rename, for a copy too, and as the editor is opened again.
    std::fs::rename(desk.root.join("Meshes/chair.glb"), desk.root.join("Meshes/stool.glb")).unwrap();
    std::fs::copy(desk.root.join("Meshes/stool.glb"), desk.root.join("stool.glb")).unwrap();
    let world = desk.app.world_mut();
    follow_move(world, "Meshes/chair.glb", "Meshes/stool.glb", &[]);
    follow_copy(world, "Meshes/stool.glb", "stool.glb");
    let file = world.resource::<ImportedFrom>().file.clone();
    world.insert_resource(ImportedFrom::load(file));
    assert_eq!(world.resource::<ImportedFrom>().of("Meshes/stool.glb"), Some(chair.as_path()));
    assert_eq!(world.resource::<ImportedFrom>().of("stool.glb"), Some(chair.as_path()));

    // Changed in Assets since: asked first.
    std::fs::write(desk.root.join("stool.glb"), "mine").unwrap();
    desk.file("chair.glb", "three");
    desk.reimport("stool.glb");
    assert_eq!(desk.files().last().unwrap().1, "mine");
    desk.click("Keep This One", show);
    desk.copied();
    assert_eq!(desk.files().last().unwrap().1, "mine");
    desk.reimport("stool.glb");
    desk.click("Replace", show);
    desk.copied();
    assert_eq!(desk.files().last().unwrap().1, "three");

    // Renamed while it's being asked: not made again under its old name.
    std::fs::write(desk.root.join("stool.glb"), "mine").unwrap();
    desk.file("chair.glb", "four");
    desk.reimport("stool.glb");
    std::fs::rename(desk.root.join("stool.glb"), desk.root.join("seat.glb")).unwrap();
    follow_move(desk.app.world_mut(), "stool.glb", "seat.glb", &[]);
    desk.click("Replace", show);
    desk.copied();
    assert!(desk.said("stool.glb isn't there any more") && !desk.root.join("stool.glb").exists(), "{:?}", desk.toasts());

    // The original is gone: the asset stays, and it's said.
    std::fs::remove_file(&chair).unwrap();
    desk.reimport("Meshes/stool.glb");
    assert!(desk.said("can't be read"), "{:?}", desk.toasts());
    assert_eq!(desk.files()[0].1, "two");
    follow_delete(desk.app.world_mut(), "Meshes", &[]);
    assert!(desk.app.world().resource::<ImportedFrom>().of("Meshes/stool.glb").is_none());
    assert!(desk.app.world().resource::<ImportedFrom>().of("seat.glb").is_some());
}

/// Reimport pressed again while the asset is being copied in is the same one, not a
/// second asset beside it.
#[test]
fn reimport_pressed_twice_makes_no_second_one() {
    let mut desk = Desk::new("twice");
    let chair = desk.file("chair.glb", "one");
    desk.import(&[&chair], "Meshes");
    desk.copied();
    desk.file("chair.glb", "two");
    let root = desk.root.clone();
    let press = |desk: &mut Desk| reimport_in(desk.app.world_mut(), &root, "Meshes/chair.glb");
    press(&mut desk);
    until_copying(&mut desk);
    press(&mut desk);
    assert!(desk.state().importing.checks.is_empty());
    // Asked about before the copy began, and answered during it.
    let item = Item { from: chair.clone(), to: "Meshes/Chair.glb".into(), with: vec![] };
    desk.app.world_mut().resource_mut::<ImportedFrom>().origins.insert(item.to.clone(), Origin { from: chair, print: String::new() });
    begin(desk.app.world_mut(), &root, vec![item], Taken::Replace, true);
    assert_eq!(desk.state().importing.copies.len(), 1);
    desk.copied();
    assert_eq!(desk.files(), said(&[("Meshes/chair.glb", "two")]));
}

fn until_copying(desk: &mut Desk) {
    for _ in 0..2000 {
        if !desk.state().importing.copies.is_empty() {
            return;
        }
        desk.app.world_mut().run_system_cached(finish_checks).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("not copying");
}

/// Renamed, moved with its folder or deleted while its new file is being copied in: that
/// goes where the asset is now, and nothing comes back where it was.
#[test]
fn a_reimport_goes_where_its_asset_went_meanwhile() {
    const ASSET: &str = "Meshes/chair.glb";
    // What's renamed and to what, and where the asset is then.
    let renamed = (ASSET, Some("Meshes/stool.glb"), Some("Meshes/stool.glb"));
    let folder = ("Meshes", Some("Seats"), Some("Seats/chair.glb"));
    for (nth, (from, to, now)) in [renamed, folder, (ASSET, None, None)].into_iter().enumerate() {
        for lands_after in [true, false] {
            let mut desk = Desk::new(&format!("meanwhile{nth}{lands_after}"));
            let chair = desk.file("chair.glb", "old");
            desk.import(&[&chair], "Meshes");
            desk.copied();
            desk.file("chair.glb", "new");
            let root = desk.root.clone();
            reimport_in(desk.app.world_mut(), &root, ASSET);
            until_copying(&mut desk);
            let landed = || std::fs::read_to_string(root.join(ASSET)).is_ok_and(|there| there == "new");
            (0..2000).any(|_| landed() || (std::thread::sleep(std::time::Duration::from_millis(1)), false).1);
            assert!(landed());
            match to {
                Some(to) => std::fs::rename(root.join(from), root.join(to)).unwrap(),
                None => std::fs::remove_file(root.join(from)).unwrap(),
            }
            if lands_after {
                // As if it had landed only now.
                now.into_iter().for_each(|now| std::fs::write(root.join(now), "old").unwrap());
                std::fs::create_dir_all(root.join("Meshes")).unwrap();
                std::fs::write(root.join(ASSET), "new").unwrap();
            }
            match to {
                Some(to) => follow_move(desk.app.world_mut(), from, to, &[]),
                None => follow_delete(desk.app.world_mut(), from, &[]),
            }
            desk.copied();
            let there: Vec<_> = now.into_iter().map(|now| (now, "new")).collect();
            assert_eq!(desk.files(), said(&there), "{from} {lands_after}");
            assert_eq!(root.join("Meshes").exists(), from != "Meshes", "only a folder made again for it goes");
            let origins = desk.app.world().resource::<ImportedFrom>();
            assert_eq!(origins.origins.keys().map(String::as_str).collect::<Vec<_>>(), now.into_iter().collect::<Vec<_>>());
            let words = now.map_or(format!("{ASSET} was deleted meanwhile"), |now| format!("Reimported {now}"));
            assert!(desk.said(&words), "{:?}", desk.toasts());
        }
    }
}

#[test]
fn dropped_files_go_into_the_open_folder_together() {
    let mut desk = Desk::new("dropped");
    let window = desk.app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
    // (One nothing can be imported into, so this test writes nowhere.)
    desk.state().content.show("levels");
    let path = desk.file("chair.glb", "chair");
    desk.app.world_mut().send_event(FileDragAndDrop::HoveredFile { window, path_buf: path.clone() });
    desk.app.update();
    let drawn = [desk.draw(vec![], show), desk.draw(vec![], show)].concat();
    assert!(drawn.iter().any(|(text, _)| text.contains("open another one to import into")), "{drawn:?}");
    desk.state().content.show("Meshes");
    let drawn = desk.draw(vec![], show);
    assert!(drawn.iter().any(|(text, _)| text.contains("Import into Assets/Meshes")), "{drawn:?}");
    desk.state().content.show("levels");
    for _ in 0..2 {
        desk.app.world_mut().send_event(FileDragAndDrop::DroppedFile { window, path_buf: path.clone() });
        desk.app.update();
        assert!(desk.toasts().is_empty(), "until no more come");
    }
    assert!(!desk.state().importing.over);
    desk.app.update();
    assert_eq!(desk.toasts().len(), 1, "once for both");
    assert!(desk.state().importing.dropped.is_empty());
}

#[test]
fn files_read_again_are_said_together_but_not_those_for_a_setting() {
    let mut desk = Desk::new("said");
    let tell = |desk: &mut Desk, path: &str, outcome: Reimported, asked: bool| {
        desk.app.world_mut().send_event(FileReimported { path: path.into(), outcome, asked });
        desk.app.update();
    };
    desk.state().importing.for_settings.insert("set.png".into());
    tell(&mut desk, "set.png", Reimported::Read, true);
    for name in ["a.png", "b.png", "a.png"] {
        tell(&mut desk, name, Reimported::Read, false);
    }
    assert!(desk.toasts().is_empty());
    std::thread::sleep(std::time::Duration::from_secs_f32(TOGETHER));
    desk.app.update();
    desk.app.update();
    assert_eq!(desk.toasts(), ["2 files were read again a.png, b.png"]);
    tell(&mut desk, "a.png", Reimported::Failed("it's empty".into()), false);
    tell(&mut desk, "b.png", Reimported::Deleted, false);
    tell(&mut desk, "Meshes/c.glb", Reimported::AfterStop, true);
    assert!(desk.said("the one from before stays it's empty") && desk.said("b.png was deleted") && desk.said("c.glb will be read again after Stop"));
}

/// An asset named as another but for big and small letters is the same file to Windows:
/// it keeps the spelling it has, which levels name it by.
#[test]
fn replacing_keeps_the_spelling_thats_there() {
    let mut desk = Desk::new("spelling");
    std::fs::write(desk.root.join("Meshes/Sofa.glb"), "old").unwrap();
    let sofa = desk.file("sofa.glb", "new");
    desk.import(&[&sofa], "Meshes");
    desk.click("Replace", show);
    desk.copied();
    assert_eq!(desk.files(), said(&[("Meshes/Sofa.glb", "new")]));
    let origins = desk.app.world().resource::<ImportedFrom>();
    assert_eq!((origins.of("Meshes/Sofa.glb"), origins.of("Meshes/sofa.glb")), (Some(sofa.as_path()), None));
    assert_eq!(desk.state().content.selected(), Some("Meshes/Sofa.glb"));

    // A .gltf's folder and its files.
    std::fs::create_dir_all(desk.root.join("Bed/Textures")).unwrap();
    for name in ["Bed/BED.gltf", "Bed/Bed.bin", "Bed/Textures/Red.png"] {
        std::fs::write(desk.root.join(name), "old").unwrap();
    }
    let text = r#"{"buffers": [{"uri": "bed.bin"}], "images": [{"uri": "textures/red.png"}]}"#;
    let bed = desk.file("bed.gltf", text);
    desk.file("bed.bin", "data");
    desk.file("textures/red.png", "red");
    desk.import(&[&bed], "");
    desk.click("Replace", show);
    desk.copied();
    assert_eq!(desk.files()[..3], said(&[("Bed/BED.gltf", text), ("Bed/Bed.bin", "data"), ("Bed/Textures/Red.png", "red")]));
}

/// One of a .gltf's files can't be replaced, as another program has it open: those
/// before it are put back.
#[cfg(windows)]
#[test]
fn a_gltf_is_replaced_whole_or_not_at_all() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut desk = Desk::new("whole");
    let text = r#"{"buffers": [{"uri": "sofa.bin"}]}"#;
    let sofa = desk.file("sofa.gltf", text);
    desk.file("sofa.bin", "one");
    desk.import(&[&sofa], "Meshes");
    desk.copied();
    let before = desk.files();
    assert_eq!(before.len(), 2);
    desk.file("sofa.gltf", &format!("{text} "));
    desk.file("sofa.bin", "two");
    const READ: u32 = 1; // others may only read it
    let open = std::fs::OpenOptions::new().read(true).share_mode(READ).open(desk.root.join("Meshes/sofa/sofa.gltf")).unwrap();
    desk.import(&[&sofa], "Meshes");
    desk.click("Replace", show);
    desk.copied();
    assert!(desk.said("Nothing imported"), "{:?}", desk.toasts());
    assert_eq!(desk.files(), before, "as it was, and nothing left beside it");
    drop(open);
    desk.import(&[&sofa], "Meshes");
    desk.click("Replace", show);
    desk.copied();
    let after = format!("{text} ");
    assert_eq!(desk.files(), said(&[("Meshes/sofa/sofa.bin", "two"), ("Meshes/sofa/sofa.gltf", &after)]));
}

/// Settings left behind by an asset deleted elsewhere don't count for a new one of its
/// name without a word.
#[test]
fn settings_left_behind_are_asked_about() {
    let mut desk = Desk::new("left");
    std::fs::write(desk.root.join("Meshes/sofa.glb.import.ron"), "(scale: 0.01)").unwrap();
    let sofa = desk.file("sofa.glb", "new");
    desk.import(&[&sofa], "Meshes");
    let drawn = [desk.draw(vec![], show), desk.draw(vec![], show)].concat();
    assert!(drawn.iter().any(|(text, _)| text.contains("import settings")), "{drawn:?}");
    desk.click("Keep Both", show);
    desk.copied();
    assert_eq!(desk.files(), said(&[("Meshes/sofa.glb.import.ron", "(scale: 0.01)"), ("Meshes/sofa2.glb", "new")]));
}

/// What's asked while another question is open is asked after it.
#[test]
fn no_question_takes_the_place_of_another() {
    for reimport_first in [false, true] {
        let mut desk = Desk::new(if reimport_first { "questions2" } else { "questions" });
        let (chair, lamp) = (desk.file("chair.glb", "chair"), desk.file("lamp.glb", "lamp"));
        desk.import(&[&chair, &lamp], "Meshes");
        desk.copied();
        std::fs::write(desk.root.join("Meshes/chair.glb"), "mine").unwrap();
        desk.file("chair.glb", "chair 2");
        desk.file("lamp.glb", "lamp 2");
        for reimport in [reimport_first, !reimport_first] {
            if reimport { desk.reimport("Meshes/chair.glb") } else { desk.import(&[&lamp], "Meshes") }
        }
        for _ in 0..2 {
            desk.click("Replace", show);
            desk.copied();
        }
        assert_eq!(desk.files(), said(&[("Meshes/chair.glb", "chair 2"), ("Meshes/lamp.glb", "lamp 2")]), "reimport first: {reimport_first}");
    }
}

#[test]
fn files_dropped_on_another_window_are_said() {
    let mut desk = Desk::new("window");
    desk.app.world_mut().spawn((Window::default(), PrimaryWindow));
    let window = desk.app.world_mut().spawn(Window::default()).id();
    let path = desk.file("chair.glb", "chair");
    desk.app.world_mut().send_event(FileDragAndDrop::DroppedFile { window, path_buf: path });
    (0..3).for_each(|_| desk.app.update());
    assert!(desk.said("editor's own window"), "{:?}", desk.toasts());
    assert!(desk.files().is_empty());
}
