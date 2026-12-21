use bevy::render::render_resource::Extent3d;
use nos_engine::import::settings_file;

use super::*;
use crate::import::tests::Desk;

const WALL: &str = "Meshes/wall.png";

fn draw(ctx: &egui::Context, world: &mut World, root: &Path) {
    egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, world, root));
}

/// A picture of 8 × 4 with its copies, the left half see-through.
fn picture() -> Image {
    let pixels = (0..32).flat_map(|nth| [200, 100, 50, if nth % 8 < 4 { 0 } else { 255 }]).collect();
    let size = Extent3d { width: 8, height: 4, depth_or_array_layers: 1 };
    let mut image = Image::new(size, TextureDimension::D2, pixels, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    let copies: Vec<u8> = [[200, 100, 50, 128]; 8 + 2 + 1].concat();
    image.data.as_mut().unwrap().extend(copies);
    image.texture_descriptor.mip_level_count = 4;
    image
}

/// The wall's texture open in the tab, as the engine has it.
fn desk(test: &str) -> Desk {
    let mut desk = Desk::new(test);
    std::fs::write(desk.root.join(WALL), "x").unwrap();
    desk.app.init_resource::<Assets<Image>>().init_resource::<EguiUserTextures>().init_resource::<TextureFiles>().init_resource::<nos_engine::render::NosEnvironment>();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, WALL);
    let handle = desk.app.world_mut().resource_mut::<Assets<Image>>().add(picture());
    desk.state().textures.open[0].texture = Some(handle);
    made(&mut desk);
    desk
}

/// Frames go on until its picture is made (on another thread).
fn made(desk: &mut Desk) {
    for _ in 0..500 {
        desk.draw(vec![], draw);
        if shown(desk).making.is_none() && shown(desk).picture.is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("never made");
}

fn says(desk: &mut Desk, what: &str) -> bool {
    desk.draw(vec![], draw).iter().any(|(text, _)| text.contains(what))
}

fn shown(desk: &mut Desk) -> &OpenTexture {
    let textures = &desk.app.world().resource::<EditorState>().textures;
    &textures.open[textures.shown]
}

/// The pixels of the picture egui draws, once it's made.
fn drawn(desk: &mut Desk) -> (UVec2, Vec<u8>) {
    made(desk);
    let picture = shown(desk).picture.as_ref().unwrap().image.clone();
    let image = desk.app.world().resource::<Assets<Image>>().get(&picture).unwrap();
    assert!(matches!(&image.sampler, ImageSampler::Descriptor(sampler) if matches!(sampler.mag_filter, bevy::image::ImageFilterMode::Nearest)), "blocky");
    (image.size(), image.data.clone().unwrap())
}

#[test]
fn it_shows_each_copy_and_what_it_is() {
    let mut desk = desk("texture_copies");
    for (what, row) in [("As Used", "8 × 4"), ("Mipmaps", "3, down to 1 × 1"), ("Memory", "172 bytes"), ("See-Through", "Yes"), ("Kind", "Colours, 8 bits a channel")] {
        assert!(says(&mut desk, what) && says(&mut desk, row), "{what}: {row}");
    }
    assert!(says(&mut desk, "Nothing uses it"));
    // A level that uses it, when it's opened again.
    std::fs::write(desk.root.join("levels/Hall.level.ron"), format!("(texture: \"{WALL}\")")).unwrap();
    close(desk.app.world_mut(), WALL);
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, WALL);
    let handle = desk.app.world_mut().resource_mut::<Assets<Image>>().add(picture());
    desk.state().textures.open[0].texture = Some(handle);
    made(&mut desk);
    assert!(says(&mut desk, "Hall.level.ron"));
    let (size, pixels) = drawn(&mut desk);
    assert_eq!((size, &pixels[..4]), (UVec2::new(8, 4), &[200, 100, 50, 0][..]));
    // Another copy, chosen in the dropdown.
    desk.click("Full Size  8 × 4", draw);
    desk.click("Mipmap 2  2 × 1", draw);
    // Shown as it was until the other is made.
    assert_eq!(shown(&mut desk).picture.as_ref().unwrap().of.1, 0);
    let (size, pixels) = drawn(&mut desk);
    assert_eq!((size, pixels.len()), (UVec2::new(2, 1), 8));
    assert!(says(&mut desk, "Mipmap 2  2 × 1"));
    // Only red, in grey; then red and green without opacity.
    for letter in ["G", "B", "A"] {
        desk.click(letter, draw);
    }
    assert_eq!(&drawn(&mut desk).1[..4], &[200, 200, 200, 255]);
    desk.click("G", draw);
    assert_eq!(&drawn(&mut desk).1[..4], &[200, 100, 0, 255]);
}

#[test]
fn its_settings_count_at_once_and_undo_takes_them_back() {
    let mut desk = desk("texture_settings");
    desk.click("As it is", draw);
    desk.click("64 px", draw);
    desk.draw(vec![], draw);
    let file = |desk: &Desk| std::fs::read_to_string(settings_file(&desk.root.join(WALL))).unwrap_or_default().split_whitespace().collect::<String>();
    assert_eq!(file(&desk), "(largest:64,)");
    assert_eq!(desk.state().settings_with_keys(), Some(WALL));
    assert_eq!(desk.state().settings_steps().0.as_deref(), Some("Edit Largest Side"));
    import_settings::undo_or_redo_in(desk.app.world_mut(), &desk.root.clone(), false);
    desk.draw(vec![], draw);
    assert_eq!(file(&desk), "");
    assert!(says(&mut desk, "As it is"));
}

/// Read again with other settings (Largest Side, Mipmaps Off): what it is and its picture
/// follow, at the copy that's still there.
#[test]
fn the_picture_follows_its_file_read_again() {
    let mut desk = desk("texture_again");
    desk.click("Full Size  8 × 4", draw);
    desk.click("Mipmap 3  1 × 1", draw);
    made(&mut desk);
    let texture = shown(&mut desk).texture.clone().unwrap();
    let small = Image::new(Extent3d { width: 4, height: 2, depth_or_array_layers: 1 }, TextureDimension::D2, [9, 9, 9, 255].repeat(8), TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    desk.app.world_mut().resource_mut::<Assets<Image>>().insert(&texture, small);
    desk.app.world_mut().resource_mut::<TextureFiles>().prepared(texture.id(), UVec2::new(8, 4));
    let (size, pixels) = drawn(&mut desk);
    assert_eq!((size, &pixels[..4]), (UVec2::new(4, 2), &[9, 9, 9, 255][..]));
    assert!(says(&mut desk, "Full Size  4 × 2") && says(&mut desk, "As Imported") && says(&mut desk, "8 × 4") && says(&mut desk, "None"));
}

/// Another copy chosen while one is being made: the one made is shown as what it is, and
/// the chosen one is made next.
#[test]
fn a_copy_chosen_while_another_is_made_is_made_next() {
    let mut desk = desk("texture_meanwhile");
    fn choose(desk: &mut Desk, level: usize) {
        let textures = &mut desk.state().textures;
        let at = textures.shown;
        textures.open[at].level = level;
    }
    choose(&mut desk, 1);
    desk.draw(vec![], draw);
    assert!(shown(&mut desk).making.is_some(), "Mipmap 1 is being made");
    choose(&mut desk, 2);
    for _ in 0..500 {
        if shown(&mut desk).making.as_ref().is_some_and(|making| making.task.is_finished()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // Mipmap 1 is taken over: as itself, not as Mipmap 2.
    desk.draw(vec![], draw);
    assert_eq!(shown(&mut desk).picture.as_ref().map(|picture| picture.of.1), Some(1));
    let (size, _) = drawn(&mut desk);
    assert_eq!((size, shown(&mut desk).picture.as_ref().unwrap().of.1), (UVec2::new(2, 1), 2), "then Mipmap 2");
}

#[test]
fn the_wheel_zooms_where_the_mouse_is_and_f_fits_it_again() {
    let mut desk = desk("texture_zoom");
    desk.app.init_resource::<crate::preferences::Preferences>();
    let fit = shown(&mut desk).view;
    assert!(fit.fit && fit.zoom > 10.0, "{fit:?}");
    let at = egui::pos2(150.0, 400.0);
    desk.draw(vec![egui::Event::PointerMoved(at)], draw);
    desk.draw(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 100.0), modifiers: default() }], draw);
    for _ in 0..30 {
        desk.draw(vec![], draw); // (egui's wheel goes smoothly)
    }
    let zoomed = shown(&mut desk).view;
    assert!(!zoomed.fit && zoomed.zoom > fit.zoom * 1.2, "{zoomed:?}");
    assert_ne!(zoomed.offset, egui::Vec2::ZERO, "towards the mouse");
    // F while the tab has the keys: all of it again.
    let event = |pressed| egui::Event::Key { key: egui::Key::F, physical_key: Some(egui::Key::F), pressed, repeat: false, modifiers: default() };
    desk.draw(vec![event(true), event(false)], draw);
    desk.draw(vec![], draw);
    assert!(shown(&mut desk).view.fit);
}

/// Delete and the like are never for the level behind it while it has the keys.
#[test]
fn the_level_behind_it_keeps_its_objects() {
    use crate::{history::EditorHistory, menu::{self, MenuCommand, MenuContext}};
    let mut desk = desk("texture_menu");
    desk.app.world_mut().init_resource::<EditorHistory>();
    let lamp = desk.app.world_mut().spawn((nos_engine::level::LevelObject(nos_engine::level::ObjectKind::Empty), Transform::default(), Name::new("Lamp"))).id();
    desk.state().selected.set([lamp]);
    let now = |desk: &Desk| MenuContext::new(false, desk.app.world().resource(), desk.app.world().resource(), &default());
    assert!(desk.state().asset_tab_has_keys());
    assert!(MenuCommand::Delete.why_not(&now(&desk)).is_some());
    menu::run(desk.app.world_mut(), MenuCommand::Delete);
    assert!(desk.app.world().get_entity(lamp).is_ok());
    desk.state().level_has_keys();
    assert!(!desk.state().asset_tab_has_keys() && MenuCommand::Delete.why_not(&now(&desk)).is_none());
}

#[test]
fn several_are_open_and_follow_their_files() {
    let mut desk = desk("texture_files");
    std::fs::write(desk.root.join("Meshes/floor.png"), "x").unwrap();
    let root = desk.root.clone();
    open_in(desk.app.world_mut(), &root, "Meshes/floor.png");
    desk.draw(vec![], draw);
    assert!(says(&mut desk, "Wall") && says(&mut desk, "Floor"));
    follow_move(desk.app.world_mut(), "Meshes/wall.png", "Meshes/old wall.png");
    assert!(desk.state().textures.settings_of("Meshes/old wall.png").is_some());
    close_deleted(desk.app.world_mut(), "Meshes");
    assert!(desk.state().textures.open.is_empty());
    assert!(says(&mut desk, "No texture is open"));
    // Not one that isn't a texture.
    open_in(desk.app.world_mut(), &root, "Meshes/floor.glb");
    assert!(desk.state().textures.open.is_empty() && desk.said("isn't a texture"));
}

#[test]
fn channels_are_shown_alone_in_grey() {
    let mut pixels = vec![10, 20, 30, 40];
    show_channels(&mut pixels, [true; 4]);
    assert_eq!(pixels, [10, 20, 30, 40]);
    show_channels(&mut pixels, [false, false, false, true]);
    assert_eq!(pixels, [40, 40, 40, 255]);
    let mut pixels = vec![10, 20, 30, 40];
    show_channels(&mut pixels, [true, false, true, true]);
    assert_eq!(pixels, [10, 0, 30, 40]);
}

/// Clicked while playing, with the mouse free, its F isn't the game's too.
#[test]
fn while_playing_its_keys_dont_reach_the_game() {
    use bevy::input::{keyboard::{Key as Logical, KeyboardInput}, ButtonState};
    use nos_engine::{input_actions::InputActions, player::{set_input_mode, InputMode}, testing::test_app_with, widget::WidgetPlugin};
    let desk = desk("texture_game_keys");
    let mut app = test_app_with(60.0, (WidgetPlugin, crate::camera::play_in_editor_keys));
    app.init_resource::<EditorState>();
    let window = app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow)).id();
    let mut actions = app.world_mut().resource_mut::<InputActions>();
    let keys = [KeyCode::KeyF, KeyCode::KeyX];
    for key in keys {
        actions.bind_key("Game", &format!("{key:?}"), key, Vec3::X);
    }
    actions.add_context("Game", 0, true);
    app.update();
    set_input_mode(app.world_mut(), InputMode::GameAndWidgets);
    open_in(app.world_mut(), &desk.root, WALL);
    let seen = |app: &mut App| {
        keys.map(|key| {
            app.world_mut().send_event(KeyboardInput { key_code: key, logical_key: Logical::Dead(None), state: ButtonState::Pressed, text: None, repeat: false, window });
            app.update();
            let action = app.world().resource::<InputActions>().state(&format!("{key:?}"));
            let seen = action.down || action.started;
            app.world_mut().send_event(KeyboardInput { key_code: key, logical_key: Logical::Dead(None), state: ButtonState::Released, text: None, repeat: false, window });
            app.update();
            seen
        })
    };
    assert_eq!(seen(&mut app), [false, true]);
    app.world_mut().resource_mut::<EditorState>().level_has_keys();
    assert_eq!(seen(&mut app), [true; 2], "the game's again");
}
