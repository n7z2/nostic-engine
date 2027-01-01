use std::path::PathBuf;

use bevy::window::WindowFocused;
use nos_engine::{
    actor::{DataAssets, DataTables},
    prelude::*,
    testing::test_app_with,
};

use super::*;
use crate::{
    history::EditorHistory,
    menu::{self, MenuContext},
};

/// What an enemy is, as a game would declare a table's rows.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, ClassFields)]
#[serde(default)]
struct Enemy {
    /// How much it takes.
    health: i32,
    speed: f32,
    flies: bool,
    says: Vec<String>,
}

impl Default for Enemy {
    fn default() -> Self {
        Self { health: 10, speed: 1.5, flies: false, says: Vec::new() }
    }
}

impl GameData for Enemy {}

const PATH: &str = "Tables/Enemies.table.ron";

/// Rat gives its health and what it says, Bat that it flies and what Enemy hasn't.
const ENEMIES: &str = r#"(kind: "Enemy", rows: [
    (name: "Rat", fields: {"health": 3, "says": ["squeak", "hiss"]}),
    (name: "Bat", fields: {"flies": true, "wings": 2}),
])"#;

/// An editor with a game that has Enemies, and assets of its own with their table.
struct Editor {
    app: App,
    root: PathBuf,
    ctx: egui::Context,
    time: f64,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_dir_all(self.root.with_extension("editor"));
    }
}

impl Editor {
    fn new(test: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nos_table_tab_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut app = test_app_with(60.0, |_: &mut App| {});
        app.insert_state(EngineMode::Editing).init_resource::<EditorState>().init_resource::<EditorHistory>();
        app.init_resource::<CurrentLevel>().init_resource::<Events<WindowFocused>>().add_data::<Enemy>();
        crate::data_assets::build(&mut app);
        app.world_mut().resource_mut::<DataAssets>().read_from(&root);
        // Its own `.editor/`, beside it.
        let _ = std::fs::remove_dir_all(root.with_extension("editor"));
        app.insert_resource(crate::import::ImportedFrom::load(root.with_extension("editor").join("ImportedFrom.ron")));
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let editor = Self { app, root, ctx, time: 0.0 };
        editor.write(ENEMIES);
        editor
    }

    fn write(&self, text: &str) {
        nos_engine::level::write_safely(&self.root.join(PATH), text).unwrap();
    }

    /// The table as its file says.
    fn file(&self) -> DataTable {
        DataTable::load(&self.root.join(PATH)).unwrap()
    }

    fn tables(&mut self) -> Mut<'_, OpenTables> {
        self.app.world_mut().resource_mut::<EditorState>().map_unchanged(|state| &mut state.data.tables)
    }

    /// Opened as a double click in Assets opens it.
    fn open(&mut self) {
        crate::content::open_asset(self.app.world_mut(), PATH);
        assert_eq!(self.tables().open.len(), 1);
        self.draw(vec![]);
    }

    fn names(&mut self) -> Vec<String> {
        self.tables().open[0].now.rows.iter().map(|row| row.name.clone()).collect()
    }

    fn undo_label(&mut self) -> Option<String> {
        self.app.world().resource::<EditorState>().data.now().undo
    }

    fn toasts(&self) -> Vec<String> {
        self.app.world().resource::<EditorState>().toasts.list().iter().map(|t| format!("{} {}", t.text, t.sub_text)).collect()
    }

    /// Draws the tab, `events` coming in; gives what's written in it and where.
    fn draw(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 900.0));
        self.time += 0.02;
        let input = egui::RawInput { events, screen_rect: Some(screen), time: Some(self.time), ..default() };
        let (ctx, root) = (self.ctx.clone(), self.root.clone());
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, self.app.world_mut(), &root));
            crate::table_import::dialog(ctx, self.app.world_mut(), &root);
        });
        written(&output)
    }

    fn says(&mut self, what: &str) -> bool {
        self.draw(vec![]).iter().any(|(text, _)| text.contains(what))
    }

    fn click(&mut self, what: &str) {
        let drawn = self.draw(vec![]);
        let at = drawn.iter().rev().find(|(text, _)| text == what).unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
        self.draw(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.draw(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
        }
        self.draw(vec![]);
    }

    fn key(&mut self, key: egui::Key) {
        self.draw(vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        self.draw(vec![]);
    }

    /// Clicks into the lowest box showing `what` (the chosen row's settings are under the
    /// grid) and types `more` at its end, the box keeping the keys.
    fn type_after(&mut self, what: &str, more: &str) {
        let drawn = self.draw(vec![]);
        let lowest = drawn.iter().filter(|(text, _)| text == what).max_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y));
        let at = lowest.unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
        self.draw(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.draw(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
        }
        self.key(egui::Key::End);
        self.draw(vec![egui::Event::Text(more.to_owned())]);
    }

    /// A command of the menus or its keys, as the menu runs it.
    fn command(&mut self, command: MenuCommand) {
        menu::run(self.app.world_mut(), command);
        self.draw(vec![]);
    }

    fn menu_now(&self) -> MenuContext {
        let world = self.app.world();
        MenuContext::new(false, world.resource::<EditorState>(), world.resource::<EditorHistory>(), &default())
    }
}

fn written(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
        egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
        _ => None,
    };
    output.shapes.iter().filter_map(text).collect()
}

fn pressed(keys: &[KeyCode]) -> ButtonInput<KeyCode> {
    let mut input = ButtonInput::default();
    keys.iter().for_each(|key| input.press(*key));
    input
}

#[test]
fn opened_from_assets_its_rows_are_a_grid_with_the_chosen_rows_settings_under_it() {
    let mut e = Editor::new("shown");
    assert!(e.says("No data table is open"));
    e.open();
    assert_eq!(e.app.world().resource::<EditorState>().open_tab, Some(EditorTab::DataTable));
    assert!(e.app.world().resource::<EditorState>().data.has_keys(), "opened, it has the keys");
    assert_eq!(e.tables().row_with_keys(), Some(0), "the first row chosen");
    let drawn = e.draw(vec![]);
    let all: Vec<&str> = drawn.iter().map(|(text, _)| text.as_str()).collect();
    // The grid: its columns by the names Properties shows, the values a row gives, the
    // kind's defaults where it gives none, and the chosen row's settings.
    for text in ["ROWS", "#", "Row Name", "Health", "Speed", "Flies", "Says", "Rat", "Bat", "3", "squeak, hiss", "True", "False", "10", "1.5", "None", "ROW 1", "ENEMY"] {
        assert!(all.contains(&text), "{text} in {all:?}");
    }
    assert!(e.says("Enemy  ·  2 rows  ·  Tables/Enemies.table.ron"));
    assert!(!e.says("NOT USED"), "Rat gives nothing Enemy hasn't");
    // What Bat gives that Enemy hasn't is kept, and shown under its settings.
    set_up(e.app.world_mut(), Some("bat"), None);
    assert!(e.says("ROW 2") && e.says("NOT USED") && e.says("wings"));
    // Search rows finds a row by a cell.
    set_up(e.app.world_mut(), Some("rat"), Some("HISS"));
    let drawn = e.draw(vec![]);
    assert!(drawn.iter().any(|(text, _)| text == "Rat") && !drawn.iter().any(|(text, _)| text == "Bat"), "{drawn:?}");
    // One that can't be read isn't opened, and says why.
    nos_engine::level::write_safely(&e.root.join("Broken.table.ron"), "(kind: ").unwrap();
    crate::content::open_asset(e.app.world_mut(), "Broken.table.ron");
    assert_eq!(e.tables().open.len(), 1);
    assert!(e.toasts().iter().any(|toast| toast.starts_with("Couldn't open Broken.table.ron")), "{:?}", e.toasts());
    // The level isn't changed by any of it.
    assert!(!e.app.world().resource::<EditorHistory>().unsaved());
}

#[test]
fn rows_are_added_duplicated_renamed_moved_and_deleted_each_a_step_then_saved() {
    let mut e = Editor::new("rows");
    e.open();
    e.click(&format!("{}  Row", icons::PLUS));
    assert_eq!(e.names(), ["Rat", "New Row", "Bat"], "after the chosen one");
    assert_eq!((e.tables().row_with_keys(), e.undo_label().as_deref()), (Some(1), Some("Add Row")));
    assert!(e.says("Enemies*"), "marked unsaved");
    assert_eq!(e.app.world().resource::<EditorState>().data.now().unsaved, ["Enemies"]);
    assert_eq!(e.file(), DataTable::from_text(ENEMIES).unwrap(), "not saved yet");

    e.command(MenuCommand::Duplicate);
    assert_eq!(e.names(), ["Rat", "New Row", "New Row 2", "Bat"]);
    assert_eq!((e.tables().row_with_keys(), e.undo_label().as_deref()), (Some(2), Some("Duplicate Row")));
    // F2: renamed in its cell; a name another row has in any case gets a number.
    e.command(MenuCommand::Rename);
    assert_eq!(e.tables().open[0].renaming, Some((2, "New Row 2".into())));
    e.tables().open[0].renaming = Some((2, "rat".into()));
    e.key(egui::Key::Enter);
    assert_eq!(e.names(), ["Rat", "New Row", "rat 2", "Bat"]);
    assert_eq!(e.undo_label().as_deref(), Some("Rename Row"));
    e.click(icons::ARROW_UP);
    assert_eq!(e.names(), ["Rat", "rat 2", "New Row", "Bat"]);
    assert_eq!((e.tables().row_with_keys(), e.undo_label().as_deref()), (Some(1), Some("Move Row")));
    e.command(MenuCommand::Delete);
    assert_eq!(e.names(), ["Rat", "New Row", "Bat"]);
    assert_eq!(e.undo_label().as_deref(), Some("Delete Row"));

    e.command(MenuCommand::Undo);
    assert_eq!(e.names(), ["Rat", "rat 2", "New Row", "Bat"]);
    e.command(MenuCommand::Redo);
    assert_eq!(e.names(), ["Rat", "New Row", "Bat"]);
    // A double click renames too; Esc gives it up. (Well after the last click, so it
    // isn't a third.)
    e.time += 1.0;
    let drawn = e.draw(vec![]);
    let at = drawn.iter().find(|(text, _)| text == "Bat").unwrap().1.center();
    e.draw(vec![egui::Event::PointerMoved(at)]);
    for (nth, pressed) in [true, false, true, false].into_iter().enumerate() {
        e.draw(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
        if nth == 1 {
            assert_eq!(e.tables().row_with_keys(), Some(2), "a click chooses it");
        }
    }
    assert_eq!(e.tables().open[0].renaming, Some((2, "Bat".into())));
    e.key(egui::Key::Escape);
    assert_eq!((e.tables().open[0].renaming.clone(), e.names()), (None, vec!["Rat".to_owned(), "New Row".into(), "Bat".into()]));

    e.command(MenuCommand::SaveData);
    assert_eq!(e.file(), e.tables().open[0].now.clone(), "saved");
    assert!(e.toasts().iter().any(|toast| toast.contains("Saved Enemies")), "{:?}", e.toasts());
    assert!(!e.says("Enemies*") && e.app.world().resource::<EditorState>().data.now().unsaved.is_empty());
    // What Bat gave that Enemy hasn't is still in its file.
    assert_eq!(e.file().row("Bat").unwrap().fields["wings"], Value::Number(2.into()));
    e.command(MenuCommand::Undo);
    assert!(e.says("Enemies*"), "undone after the save: unsaved again");
}

#[test]
fn a_name_or_field_still_being_typed_is_its_own_step_before_a_change_to_the_rows() {
    let mut e = Editor::new("typing");
    e.open();
    e.click("Bat");
    assert_eq!(e.tables().row_with_keys(), Some(1));
    // A name typed in Row Name, not yet Enter, then Move Up: two steps, each undone.
    e.type_after("Bat", "s");
    assert_eq!(e.tables().open[0].naming, Some(("Bat".into(), "Bats".into())));
    e.click(icons::ARROW_UP);
    assert_eq!(e.names(), ["Bats", "Rat"]);
    assert_eq!(e.undo_label().as_deref(), Some("Move Row"));
    e.command(MenuCommand::Undo);
    assert_eq!((e.names(), e.undo_label()), (vec!["Rat".to_owned(), "Bats".into()], Some("Rename Row".into())));
    e.command(MenuCommand::Undo);
    assert_eq!(e.names(), ["Rat", "Bat"]);
    assert_eq!(e.tables().open[0].now, DataTable::from_text(ENEMIES).unwrap(), "as it was");

    // A field being typed in, then + Row: the same.
    e.click("Rat");
    e.type_after("squeak", "s");
    let says = |e: &mut Editor| e.tables().open[0].now.rows[0].fields["says"].clone();
    // (A text box gives what's typed as it loses the keys: here to + Row's press.)
    e.click(&format!("{}  Row", icons::PLUS));
    assert_eq!(e.names(), ["Rat", "New Row", "Bat"]);
    assert_eq!(e.undo_label().as_deref(), Some("Add Row"));
    e.command(MenuCommand::Undo);
    assert_eq!(e.names(), ["Rat", "Bat"]);
    assert_eq!(says(&mut e), Value::Seq(vec![Value::String("squeaks".into()), Value::String("hiss".into())]), "only the row undone");
    e.command(MenuCommand::Undo);
    assert_eq!(e.tables().open[0].now, DataTable::from_text(ENEMIES).unwrap(), "the typing undone too");
}

#[test]
fn a_rows_fields_are_edited_with_properties_rows() {
    let mut e = Editor::new("fields");
    e.open();
    for row in ["Health", "Speed", "Flies", "Says", "2 items"] {
        assert!(e.draw(vec![]).iter().any(|(text, _)| text == row), "{row}");
    }
    // Its right-click menu's Reset to Default: the row's own value goes.
    property_menu::open_menu_of(&e.ctx, "Health");
    e.draw(vec![]);
    e.click("Reset to Default");
    assert!(!e.tables().open[0].now.rows[0].fields.contains_key("health"), "the kind's default");
    assert_eq!(e.undo_label().as_deref(), Some("Edit Health"));
    assert!(e.tables().open[0].now.rows[0].fields.contains_key("says"), "only its own");
    // A cell shows what its row says now; another row isn't changed.
    let one = &mut e.tables().open[0];
    one.edit(1, &[("says".into(), Some(Value::Seq(vec![Value::String("flap".into())])))], "Edit Says");
    one.finish();
    let drawn = e.draw(vec![]);
    assert!(drawn.iter().any(|(text, _)| text == "flap") && drawn.iter().filter(|(text, _)| text == "10").count() >= 2, "{drawn:?}");
    e.command(MenuCommand::Undo);
    assert!(!e.says("flap"));
}

#[test]
fn its_keys_save_undo_and_act_on_the_chosen_row_not_the_level() {
    let mut e = Editor::new("keys");
    let lamp = spawn_object(e.app.world_mut(), &LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty));
    e.app.world_mut().resource_mut::<EditorState>().selected.set([lamp]);
    e.open();
    use MenuCommand as C;
    let now = e.menu_now();
    assert_eq!(menu::shortcut_command(&pressed(&[KeyCode::ControlLeft, KeyCode::KeyS]), &now), Some(C::SaveData));
    assert_eq!(menu::shortcut_command(&pressed(&[KeyCode::ControlLeft, KeyCode::KeyD]), &now), Some(C::Duplicate));
    assert_eq!(menu::shortcut_command(&pressed(&[KeyCode::Delete]), &now), Some(C::Delete));
    assert_eq!(menu::shortcut_command(&pressed(&[KeyCode::F2]), &now), Some(C::Rename));
    assert!(C::SaveData.why_not(&now).is_some(), "nothing to save yet");
    e.command(C::Delete);
    assert_eq!(e.names(), ["Bat"]);
    assert!(e.app.world().get_entity(lamp).is_ok(), "the level's object stays");
    assert!(C::SaveData.why_not(&e.menu_now()).is_none());
    assert_eq!(e.menu_now().undo.as_deref(), Some("Delete Row"));
    // A click elsewhere gives them back to the level.
    e.app.world_mut().resource_mut::<EditorState>().level_has_keys();
    let now = e.menu_now();
    assert_eq!(menu::shortcut_command(&pressed(&[KeyCode::ControlLeft, KeyCode::KeyS]), &now), Some(C::SaveLevel));
    assert_eq!((e.tables().row_with_keys(), now.undo), (None, None));
    // Save All saves it all the same.
    e.command(C::SaveAll);
    assert_eq!(e.file().rows.len(), 1);
}

#[test]
fn a_file_changed_outside_is_read_again_or_asked_about_and_closing_asks() {
    let mut e = Editor::new("outside");
    e.open();
    let changed = ENEMIES.replace("\"health\": 3", "\"health\": 5");
    e.write(&changed);
    e.tables().open[0].stamp = None;
    let root = e.root.clone();
    assert!(e.tables().open[0].look_now(&root), "taken over, nothing being unsaved");
    assert_eq!(e.tables().open[0].now, DataTable::from_text(&changed).unwrap());
    assert_eq!(e.undo_label().as_deref(), Some("Change of the File"));
    // With unsaved changes here, the person chooses.
    e.click(&format!("{}  Row", icons::PLUS));
    e.write(ENEMIES);
    e.tables().open[0].stamp = None;
    assert!(!e.tables().open[0].look_now(&root));
    assert!(e.says("Its file was changed outside the editor"));
    e.command(MenuCommand::SaveData);
    assert!(e.toasts().iter().any(|toast| toast.contains("was changed outside the editor")), "not written over");
    e.click("Use the File's");
    assert_eq!(e.names(), ["Rat", "Bat"]);
    // One that can't be read now isn't written over.
    e.click(&format!("{}  Row", icons::PLUS));
    e.write("(kind: ");
    e.tables().open[0].stamp = None;
    e.command(MenuCommand::SaveData);
    assert_eq!(std::fs::read_to_string(e.root.join(PATH)).unwrap(), "(kind: ");
    // Closed with unsaved changes, it asks.
    e.write(ENEMIES);
    e.tables().open[0].stamp = None;
    e.click(icons::X);
    assert_eq!(e.tables().closing.as_deref(), Some(PATH));
    assert!(e.says("Save the changes to Enemies?"));
    e.click("Don't save");
    assert!(e.tables().open.is_empty() && e.tables().closing.is_none());
    assert_eq!(e.file(), DataTable::from_text(ENEMIES).unwrap());
}

#[test]
fn play_reads_it_as_it_is_here_and_the_editor_closing_saves_it() {
    let mut e = Editor::new("play");
    e.open();
    e.click(&format!("{}  Row", icons::PLUS));
    e.app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    nos_engine::testing::run(&mut e.app, 0.05);
    let tables = e.app.world().resource::<DataTables>();
    assert_eq!(tables.row_names(PATH), ["Rat", "New Row", "Bat"], "unsaved, as it is here");
    assert_eq!(tables.row::<Enemy>(PATH, "new row").map(|enemy| enemy.health), Some(10));
    nos_engine::testing::stop(&mut e.app);
    // What the editor closing asks about, and saves.
    let root = e.root.clone();
    let state = &mut *e.app.world_mut().resource_mut::<EditorState>();
    assert_eq!(state.data.now().unsaved, ["Enemies"]);
    assert_eq!(state.data.save_all(&root), (vec!["Enemies".to_owned()], Vec::new()));
    assert_eq!(e.file().rows.len(), 3);
}

/// Moved in Assets, the open one follows; deleted, it's closed.
#[test]
fn moved_and_deleted_in_assets_the_open_one_follows() {
    let mut e = Editor::new("moved");
    e.open();
    e.click(&format!("{}  Row", icons::PLUS));
    std::fs::create_dir_all(e.root.join("Data")).unwrap();
    std::fs::rename(e.root.join(PATH), e.root.join("Data/Foes.table.ron")).unwrap();
    follow_move(e.app.world_mut(), "Tables/Enemies.table.ron", "Data/Foes.table.ron");
    assert_eq!(e.tables().open[0].path, "Data/Foes.table.ron");
    assert!(e.says("Foes*"), "its unsaved changes kept");
    close_deleted(e.app.world_mut(), "Data");
    assert!(e.tables().open.is_empty());
}

/// A CSV imported asks its rows' kind in its own window, showing what it makes of it and
/// what it leaves out, then makes a table beside the others that keeps where the CSV is.
#[test]
fn a_csv_imported_asks_its_rows_kind_and_becomes_a_table_that_keeps_its_source() {
    let mut e = Editor::new("import");
    let outside = e.root.with_extension("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let csv = outside.join("Foes.csv");
    std::fs::write(&csv, "Name,Health,Says,Wings\nOwl,8,\"hoot\nhoot\",2\nMoth,x,,\n").unwrap();
    let root = e.root.clone();
    crate::import::import_into(e.app.world_mut(), &root, std::slice::from_ref(&csv), "Tables");
    assert!(e.app.world().resource::<EditorState>().importing.has_window(), "the Asset Tray stays up");
    e.draw(vec![]); // (a window is sized on its first frame)
    let drawn: Vec<String> = e.draw(vec![]).into_iter().map(|(text, _)| text).collect();
    for text in ["Import Data Table", "Row Kind", "Enemy", "Made As", "2 rows: Owl, Moth", "LEFT OUT (4)", "Import", "Cancel"] {
        assert!(drawn.iter().any(|drawn| drawn.ends_with(text)), "{text} in {drawn:?}");
    }
    assert!(drawn.iter().any(|text| text.contains("Column \"Wings\" isn't a field of Enemy")), "{drawn:?}");
    assert!(drawn.iter().any(|text| text.ends_with("Assets/Tables/Foes.table.ron")), "{drawn:?}");
    e.click("Import");
    assert!(!e.app.world().resource::<EditorState>().importing.has_window());
    let made = DataTable::load(&root.join("Tables/Foes.table.ron")).unwrap();
    assert_eq!((made.kind.as_str(), made.rows.len()), ("Enemy", 2));
    assert_eq!(made.rows[0].fields["says"], ron::from_str::<Value>(r#"["hoot", "hoot"]"#).unwrap());
    // From outside assets/: where it is stays in `.editor/`, not in the game's file.
    assert_eq!(made.source, "");
    let text = std::fs::read_to_string(root.join("Tables/Foes.table.ron")).unwrap();
    assert!(!text.contains("source") && !text.contains("outside"), "{text}");
    let kept = e.app.world().resource::<crate::import::ImportedFrom>().of("Tables/Foes.table.ron").map(std::path::Path::to_path_buf);
    assert_eq!(kept.map(|file| file.canonicalize().unwrap()), Some(csv.canonicalize().unwrap()));
    assert!(e.toasts().iter().any(|toast| toast.starts_with("Imported Tables/Foes.table.ron 4 things left out:")), "{:?}", e.toasts());
    // And Reimport reads it from there.
    std::fs::write(&csv, "Name,health\nOwl,9\nBat,2\n").unwrap();
    crate::import::reimport_asset(e.app.world_mut(), "Tables/Foes.table.ron");
    e.draw(vec![]);
    let now = e.tables().open[0].now.clone();
    assert_eq!(now.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Owl", "Bat"]);
    assert_eq!((now.rows[0].fields["health"].clone(), now.source.as_str()), (Value::Number(9.into()), ""));
    assert!(e.toasts().iter().any(|toast| toast.contains(&format!("Reimported Foes from {}", csv.display()))), "{:?}", e.toasts());
    assert!(e.says(&format!("Reimported from {}: 3 things left out.", csv.display())));
    e.command(MenuCommand::SaveData);
    let text = std::fs::read_to_string(root.join("Tables/Foes.table.ron")).unwrap();
    assert!(text.contains("Bat") && !text.contains("outside"), "saved, still no path on this computer: {text}");
    // Again: beside it, under the next free name. One in Assets is kept by its path
    // there; Cancel imports nothing.
    std::fs::write(root.join("Tables/Foes.csv"), "Name\nRat\n").unwrap();
    crate::import::import_into(e.app.world_mut(), &root, &[csv.clone(), root.join("Tables/Foes.csv")], "Tables");
    assert!(e.says("Assets/Tables/Foes2.table.ron"));
    e.click("Import");
    assert!(e.says("Assets/Tables/Foes3.table.ron"), "the next one asked: {:?}", e.draw(vec![]));
    e.click("Cancel");
    assert!(!e.app.world().resource::<EditorState>().importing.has_window());
    assert_eq!(DataTable::load(&root.join("Tables/Foes2.table.ron")).unwrap().rows[0].name, "Owl");
    // Made from one in assets/, it's kept by its path there, and nothing in `.editor/`.
    crate::import::import_into(e.app.world_mut(), &root, &[root.join("Tables/Foes.csv")], "Tables");
    e.click("Import");
    assert_eq!(DataTable::load(&root.join("Tables/Foes3.table.ron")).unwrap().source, "Tables/Foes.csv");
    assert!(e.app.world().resource::<crate::import::ImportedFrom>().of("Tables/Foes3.table.ron").is_none());
    let _ = std::fs::remove_dir_all(outside);
}

/// Reimport reads its CSV again: its rows the CSV's, a step to undo, unsaved, and what it
/// left out said under the bar. Export as CSV writes what it has here.
#[test]
fn reimport_reads_its_csv_again_as_a_step_and_export_writes_one() {
    let mut e = Editor::new("reimport");
    e.write(&ENEMIES.replace(r#"(kind: "Enemy","#, r#"(kind: "Enemy", source: "Tables/Enemies.csv","#));
    std::fs::write(e.root.join("Tables/Enemies.csv"), "Name,Health,Legs\nRat,4,4\nOwl,8,2\n").unwrap();
    e.open();
    crate::import::reimport_asset(e.app.world_mut(), PATH);
    e.draw(vec![]);
    assert_eq!(e.names(), ["Rat", "Owl"]);
    assert_eq!(e.undo_label().as_deref(), Some("Reimport"));
    assert!(e.says("Enemies*") && e.says("Reimported from Tables/Enemies.csv: 4 things left out."));
    assert!(e.says("Column \"Legs\" isn't a field of Enemy: left out"));
    assert_eq!(e.file().rows.len(), 2, "the file as it was until it's saved");
    assert_eq!(e.file().rows[1].name, "Bat");
    // Exported, it's what it has here, read back the same.
    let out = e.root.join("out/Enemies.csv");
    assert!(export_to(e.app.world_mut(), PATH, &out));
    let written = std::fs::read_to_string(&out).unwrap();
    assert!(written.starts_with("Name,flies,health,says,speed\nRat,false,4,,1.5\n"), "{written}");
    e.command(MenuCommand::Undo);
    assert_eq!(e.names(), ["Rat", "Bat"]);
    e.command(MenuCommand::Redo);
    e.click(icons::X);
    assert!(!e.says("Reimported from"), "hidden");
    // One not made from a CSV says so.
    e.write(ENEMIES);
    e.tables().open.clear();
    e.open();
    crate::import::reimport_asset(e.app.world_mut(), PATH);
    assert!(e.toasts().iter().any(|toast| toast.starts_with("Couldn't reimport Enemies It wasn't made from a CSV")), "{:?}", e.toasts());
}

/// While playing, a change here is read by the game at once, its rows where they were;
/// closed without saving, the game has what's saved again.
#[test]
fn while_playing_the_game_reads_each_change_at_once() {
    let mut e = Editor::new("playing");
    e.open();
    e.app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    nos_engine::testing::run(&mut e.app, 0.05);
    assert!(e.says("The game sees changes here as they're made"));
    e.click(&format!("{}  Row", icons::PLUS));
    nos_engine::testing::run(&mut e.app, 0.05);
    let tables = e.app.world().resource::<DataTables>();
    assert_eq!(tables.row_names(PATH), ["Rat", "New Row", "Bat"], "read again");
    assert_eq!(tables.row::<Enemy>(PATH, "rat").map(|rat| rat.health), Some(3));
    run(e.app.world_mut(), Act::Close(PATH.to_owned()));
    e.draw(vec![]);
    assert!(e.says("Save the changes to Enemies?"));
    e.click("Don't save");
    nos_engine::testing::run(&mut e.app, 0.05);
    assert!(e.tables().open.is_empty());
    assert_eq!(e.app.world().resource::<DataTables>().row_names(PATH), ["Rat", "Bat"], "what's saved, again");
    nos_engine::testing::stop(&mut e.app);
}
