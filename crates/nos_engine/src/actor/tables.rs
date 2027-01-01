//! Data tables: files of `assets/` holding named rows of values, every row of one
//! *kind of data* the game declares ([`GameData`], the same kinds data assets are of):
//! an item list, enemies' stats, lines of text. As Unreal's `UDataTable` with its row
//! struct (`FTableRowBase`), Unity's `ScriptableObject` holding a list, Godot's
//! `Resource` with an array. Made from a spreadsheet's CSV
//! ([`DataTable::from_csv`], as Unreal imports one), read by game code by table and
//! row name: [`TablesGroup::row`], C++ `tables.row<T>(table, row)`.
//!
//! A file ([`DataTable`], `Name.table.ron`) has its rows' kind and its rows in order,
//! each with its name and the fields it gives; the rest are the kind's defaults. What
//! the code doesn't know (a field, the kind) stays in the file and is said in the log.
//!
//! - All are read as play starts, after the data assets (a row may name one), before
//!   any class's `on_begin`, and let go of after the last `on_end`. A table made
//!   while playing is read at the next Play. One a tool has changed and not saved yet
//!   is read as the tool has it ([`DataAssets::read_instead`]), as a data asset is.
//! - One changed while playing (in the editor, or its file where files are watched) is
//!   read again at once ([`read_table_again`]), its rows kept where they are in memory.
//! - A table keeps the CSV it was made from in `assets/` ([`DataTable::source`]), which the editor
//!   reads again for Reimport ([`DataTable::reimported`]); [`DataTable::to_csv`] writes
//!   one for a spreadsheet.
//! - The game reads them only: nothing writes a file back.
//! - Row names are found in any case, as Unreal's row names (`FName`s) are.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    sync::Arc,
};

use bevy::prelude::*;
use ron::Value;
use serde::{Deserialize, Serialize};

use super::{
    class_name, cpp,
    data::{ends_in, fill, files_under, known_fields, name_without, Data, DataFile},
    group::TablesGroup,
    ActorContext, DataAssets, DataKind, DataRegistry, GameData,
};

/// Files end in `.table.ron`.
pub const TABLE_EXTENSION: &str = "table.ron";

/// A data table's file: the kind of data every row is, and its rows in order. Unreal:
/// a `UDataTable` asset and its `RowStruct`; Unity: a `ScriptableObject` with a list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataTable {
    /// The kind of data of its rows, by name (a struct the game adds with
    /// [`add_data`](super::DataAppExt::add_data), or lists with `NOS_DATA`).
    pub kind: String,
    /// The CSV it was made from, for Reimport, where that's in the game's `assets/`: its
    /// path there ("Data/Enemies.csv"). Empty for one made in the editor, and for one made
    /// from a CSV elsewhere, as a path on one person's computer means nothing to another
    /// (the editor keeps that one for Reimport itself). Unreal: the source file a
    /// `UDataTable`'s `AssetImportData` keeps.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default)]
    pub rows: Vec<TableRow>,
}

/// One row of a table: its name, which game code finds it by, and the fields it
/// gives (the others are its kind's defaults). Unreal: a row of a `UDataTable`'s
/// `RowMap`, by its `FName`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableRow {
    pub name: String,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
}

impl DataTable {
    /// One with no rows yet, of the kind of data `kind`.
    pub fn new(kind: impl Into<String>) -> Self {
        Self { kind: kind.into(), source: String::new(), rows: Vec::new() }
    }

    /// Notes `file` as the CSV it's made from ([`source`](Self::source)) if it's in
    /// `root` (the game's `assets/`), by its path there; else notes none. Gives whether
    /// it's in there.
    pub fn set_source(&mut self, root: &Path, file: &Path) -> bool {
        let inside = match (root.canonicalize(), file.canonicalize()) {
            (Ok(root), Ok(file)) => file.strip_prefix(root).ok().map(Path::to_path_buf),
            _ => None,
        };
        self.source = inside.map_or_else(String::new, |file| file.to_string_lossy().replace('\\', "/"));
        !self.source.is_empty()
    }

    /// Where the CSV it's made from is, its [`source`](Self::source) read from `root`
    /// (the game's `assets/`); none if it names none.
    pub fn source_file(&self, root: &Path) -> Option<std::path::PathBuf> {
        let source = self.source.trim();
        (!source.is_empty()).then(|| root.join(source))
    }

    /// The table its CSV ([`source_file`](Self::source_file)) makes now: as
    /// [`reimported_from`](Self::reimported_from) that file; why not if it names none.
    /// Unreal: `UCSVImportFactory::Reimport` of a `UDataTable`.
    pub fn reimported(&self, root: &Path, data: &DataKind) -> Result<(DataTable, Vec<String>), String> {
        let Some(file) = self.source_file(root) else { return Err("It wasn't made from a CSV: nothing to reimport".into()) };
        self.reimported_from(&file, data)
    }

    /// The table the CSV `file` makes now, of its kind (`data`, as [`DataRegistry`] has
    /// it) and with its source, and what that left out ([`from_csv`](Self::from_csv));
    /// why not, if that can't be read. For the editor's Reimport, which shows it before
    /// it's saved, from the file the table names or one the editor kept.
    pub fn reimported_from(&self, file: &Path, data: &DataKind) -> Result<(DataTable, Vec<String>), String> {
        let shown = file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned());
        let bytes = std::fs::read(file).map_err(|e| format!("{shown} can't be read: {e}"))?;
        let text = String::from_utf8(bytes).map_err(|_| format!("{shown} isn't UTF-8 text: save it from the spreadsheet as \"CSV UTF-8\""))?;
        let (mut table, problems) = Self::from_csv(&text, &self.kind, data)?;
        table.source = self.source.clone();
        Ok((table, problems))
    }

    /// From a file's text. One with anything else in it than a kind and rows (each a
    /// name and fields) is refused, so that isn't lost on saving.
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// As it's saved, one row under the other, its lines ending as on every system
    /// (`\n`, the last too), so a file saved on Windows doesn't change each line.
    pub fn to_text(&self) -> Result<String, String> {
        let config = ron::ser::PrettyConfig::default().struct_names(false).new_line("\n".into());
        ron::ser::to_string_pretty(self, config).map(|text| text + "\n").map_err(|e| e.to_string())
    }

    /// The table in the file at `path`; why not, with the path, if it can't be read
    /// or isn't a table ([`Self::from_text`]).
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes it to the file at `path` as [`Self::to_text`] gives it, written beside
    /// it first and then put in its place, so a file is never left half written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::level::write_safely(path, &self.to_text()?)
    }

    /// The row called `name`, in any case (the first, if a file has two).
    pub fn row(&self, name: &str) -> Option<&TableRow> {
        let name = row_key(name);
        self.rows.iter().find(|row| row_key(&row.name) == name)
    }

    /// The texts of its rows' fields, also in arrays, such as the paths of files.
    pub fn texts_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.rows.iter_mut().flat_map(|row| super::field_list::texts_mut(&mut row.fields))
    }
}

/// Why `name` can't be a row's name, if it can't: it's empty or has a line break or
/// another control character in it.
pub(crate) fn wrong_row_name(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("has no name")
    } else if name.chars().any(char::is_control) {
        Some("has a line break or another control character in its name")
    } else {
        None
    }
}

/// A row's name as rows are found: in any case, without spaces around it.
pub(crate) fn row_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// One table read for this play.
struct Loaded {
    kind: String,
    /// Its rows in order, by name as the file says it.
    rows: Vec<(String, Data)>,
    /// Where each row is in `rows`, by [`row_key`].
    by_name: HashMap<String, usize>,
    /// Rows a change while playing took out: not found any more, but kept until play
    /// stops, so what game code holds of them (a C++ pointer) stays good.
    gone: Vec<Data>,
}

impl Loaded {
    fn row(&self, name: &str) -> Option<&Data> {
        self.by_name.get(&row_key(name)).map(|&at| &self.rows[at].1)
    }

    /// The rows of `table` (at `path`, of `kind`), each made anew or, where `before` has
    /// one of its name, that one given its values now: the same C++ object, a Rust one
    /// made again. What `before` has that `table` hasn't goes to [`gone`](Self::gone).
    fn read(path: &str, table: &DataTable, kind: &DataKind, assets: &DataAssets, mut before: Option<Loaded>) -> Self {
        let mut old: HashMap<String, Data> = before.as_mut().map_or_else(HashMap::new, |before| {
            before.by_name.clear();
            before.rows.drain(..).map(|(name, data)| (row_key(&name), data)).collect()
        });
        let gone = before.map_or_else(Vec::new, |before| before.gone);
        let mut loaded = Loaded { kind: table.kind.clone(), rows: Vec::new(), by_name: HashMap::new(), gone };
        for row in &table.rows {
            let name = row.name.trim();
            if let Some(why) = wrong_row_name(name) {
                warn!("Table {path}: a row {why}; left out");
                continue;
            }
            if loaded.by_name.contains_key(&row_key(name)) {
                warn!("Table {path}: two rows are called \"{name}\"; only the first is read");
                continue;
            }
            let what = format!("Table {path}, row \"{name}\"");
            let fields = known_fields(&what, &table.kind, &row.fields, kind);
            let data = match old.remove(&row_key(name)) {
                Some(cpp @ Data::Cpp(_)) => Ok(cpp),
                Some(Data::Rust(was)) => Data::make(kind, &fields).or_else(|why| {
                    error!("{what} stays as it was: {why}");
                    Ok(Data::Rust(was))
                }),
                None => Data::make(kind, &fields),
            };
            match data {
                Ok(data) => {
                    fill(&what, &data, kind, &fields, assets);
                    loaded.by_name.insert(row_key(name), loaded.rows.len());
                    loaded.rows.push((name.to_owned(), data));
                }
                Err(why) => error!("{what} left out: {why}"),
            }
        }
        loaded.gone.extend(old.into_values());
        loaded
    }
}

/// The data tables read for this play, by their path in `assets/` (with `/`s); none
/// while editing. Read from where the data assets are ([`DataAssets::folder`]).
#[derive(Resource, Default)]
pub struct DataTables {
    loaded: BTreeMap<String, Loaded>,
    /// Keeps Bevy telling when one of the files changes, where files are watched.
    watched: Vec<Handle<DataFile>>,
}

impl DataTables {
    /// The row `row` (in any case) of the table at `path`, if its rows are of the Rust
    /// kind `T`: for a Bevy system, which has no [`ActorContext`]; classes ask
    /// [`TablesGroup::row`].
    pub fn row<T: GameData>(&self, path: &str, row: &str) -> Option<Arc<T>> {
        self.loaded.get(path)?.row(row)?.rust::<T>()
    }

    /// The names of the rows of the table at `path`, in order; none if there's no
    /// such table.
    pub fn row_names(&self, path: &str) -> Vec<String> {
        self.loaded.get(path).map_or_else(Vec::new, |table| table.rows.iter().map(|(name, _)| name.clone()).collect())
    }
}

/// Reads every table, as play starts, after the data assets: from its file, or from
/// the text a tool gave instead ([`DataAssets::read_instead`]).
pub(crate) fn read_all(world: &mut World) {
    world.resource_scope(|world, mut tables: Mut<DataTables>| {
        tables.loaded.clear();
        let (Some(assets), Some(registry)) = (world.get_resource::<DataAssets>(), world.get_resource::<DataRegistry>()) else { return };
        let folder = assets.folder();
        let instead = assets.read_instead_of_files();
        let given = instead.keys().filter(|path| ends_in(path, TABLE_EXTENSION)).cloned();
        let paths: BTreeSet<String> = files_under(&folder, TABLE_EXTENSION).into_iter().chain(given).collect();
        for path in paths {
            let read = match instead.get(&path) {
                Some(text) => DataTable::from_text(text).map_err(|why| format!("{path}: {why}")),
                None => DataTable::load(&folder.join(&path)),
            };
            let table = match read {
                Ok(table) => table,
                Err(why) => {
                    error!("Table left out, it can't be read: {why}");
                    continue;
                }
            };
            let Some(kind) = registry.0.get(&table.kind) else {
                warn!("Table {path}: the game has no kind of data \"{}\"; its file stays as it is", table.kind);
                continue;
            };
            let loaded = Loaded::read(&path, &table, kind, assets, None);
            tables.loaded.insert(path, loaded);
        }
        let Some(server) = world.get_resource::<AssetServer>().filter(|server| server.watching_for_changes()) else { return };
        tables.watched = tables.loaded.keys().filter(|path| folder.join(path).is_file()).map(|path| server.load(std::path::PathBuf::from(path))).collect();
    });
}

/// Gives the table at `path` (in `assets/`), changed while playing, the rows its file's
/// `text` says now; nothing while editing, or for a table play didn't start with (it's
/// read at the next Play). A row keeps its place in memory, found by its name in any
/// case: a C++ row the same object with its new values (so a `const T*` game code holds
/// stays good), a Rust one made again (what game code holds of it keeps the old
/// values); rows added are read, rows taken out aren't found any more but are kept until
/// play stops. What it can't be (text that can't be read, another kind of data) leaves
/// it as it was, said in the log. For tools that change tables while playing, as
/// [`read_data_again`](super::read_data_again) is for data assets; files changed
/// outside are read again by themselves where files are watched (the editor). Unreal: a
/// `UDataTable` changed in the editor during Play, `UDataTable::OnDataTableChanged`.
pub fn read_table_again(world: &mut World, path: &str, text: &str) {
    world.resource_scope(|world, mut tables: Mut<DataTables>| {
        let (Some(assets), Some(registry)) = (world.get_resource::<DataAssets>(), world.get_resource::<DataRegistry>()) else { return };
        let Some(before) = tables.loaded.remove(path) else { return };
        let table = match DataTable::from_text(text) {
            Ok(table) if table.kind == before.kind => table,
            Ok(table) => {
                warn!("Table {path} is of {} now: it stays the table of {} it was until play stops", table.kind, before.kind);
                tables.loaded.insert(path.to_owned(), before);
                return;
            }
            Err(why) => {
                error!("Table {path} can't be read as it is now, and stays as it was: {why}");
                tables.loaded.insert(path.to_owned(), before);
                return;
            }
        };
        let Some(kind) = registry.0.get(&table.kind) else {
            tables.loaded.insert(path.to_owned(), before);
            return;
        };
        let loaded = Loaded::read(path, &table, kind, assets, Some(before));
        tables.loaded.insert(path.to_owned(), loaded);
        info!("Table {path} read again");
    });
}

/// After the last `on_end`: with them, the last of the game's C++ library may go.
pub(crate) fn let_go(mut tables: ResMut<DataTables>) {
    tables.loaded.clear();
    tables.watched.clear();
}

/// The path of the table `name` says (its path in `assets/`, or its file's name
/// without `.table.ron`); none if there's no such table, said in the log after `said`
/// (the function asked). Of several of one name the first by path, said too.
fn find(ctx: &mut ActorContext, name: &str, said: &str) -> Option<String> {
    let name = name.trim().replace('\\', "/");
    let found: Vec<String> = match ctx.ecs.get_resource::<DataTables>() {
        Some(tables) if tables.loaded.contains_key(&name) => vec![name.clone()],
        Some(tables) => tables.loaded.keys().filter(|path| name_without(path, TABLE_EXTENSION) == name).cloned().collect(),
        None => Vec::new(),
    };
    match found.len() {
        0 if name.is_empty() => ctx.log().warning(&format!("{said}: no table given")),
        0 => ctx.log().warning(&format!("{said}: there's no table called \"{name}\"")),
        1 => {}
        n => ctx.log().warning(&format!("{said}: {n} tables are called \"{name}\": the first is used, {}", found[0])),
    }
    found.into_iter().next()
}

/// The table at `path`, read for this play.
fn loaded<'a>(ctx: &'a ActorContext, path: &str) -> Option<&'a Loaded> {
    ctx.ecs.get_resource::<DataTables>()?.loaded.get(path)
}

/// The row `row` of the table `table`, if it's of the kind `kind` (its name) as `is`
/// says; none if there's no such table or row, or its rows are of another kind, said in
/// the log after `said`.
fn row_of<'a>(ctx: &'a mut ActorContext, table: &str, row: &str, kind: &str, is: impl Fn(&Data) -> bool, said: &str) -> Option<&'a Data> {
    let path = find(ctx, table, said)?;
    let table = loaded(ctx, &path)?;
    let problem = match table.row(row) {
        Some(data) if is(data) => None,
        Some(_) => Some(format!("{said}: {path} is a table of {}, not {kind}", table.kind)),
        None => Some(format!("{said}: {path} has no row \"{}\"", row.trim())),
    };
    if let Some(problem) = problem {
        ctx.log().warning(&problem);
        return None;
    }
    loaded(ctx, &path)?.row(row)
}

/// `tables.row` for C++: the row's C++ object, of the kind with the table `kind`
/// (called `kind_name`), alive until play stops.
pub(crate) fn row_cpp(ctx: &mut ActorContext, table: &str, row: &str, kind: *const cpp::NosClass, kind_name: &str) -> Option<*const std::ffi::c_void> {
    row_of(ctx, table, row, kind_name, |data| data.cpp(kind).is_some(), "tables.row")?.cpp(kind)
}

impl TablesGroup<'_, '_> {
    /// The row called `row` (in any case) of the table `table`, a `.table.ron` of
    /// `assets/` by its path there ("Data/Enemies.table.ron", best a class's field of
    /// `AssetKind::DataTable`) or only its name ("Enemies"), its rows of the kind of
    /// data `T`: its values, as they were when play started. None, and a warning in
    /// the log, if there's no such table or row, or its rows are of another kind; of
    /// several tables of one name, the first by path (and a warning). Ask
    /// [`has_row`](Self::has_row) first for a row that may not be there. Unreal:
    /// `UDataTable::FindRow<T>(RowName, ContextString)`; Unity: a lookup in a
    /// `ScriptableObject`'s list; Godot: a `Dictionary` of a `Resource`.
    pub fn row<T: GameData>(self, table: &str, row: &str) -> Option<Arc<T>> {
        let kind = class_name::<T>();
        row_of(self.ctx, table, row, &kind, Data::is_rust::<T>, "tables.row")?.rust::<T>()
    }

    /// Whether the table `table` (its path in `assets/` or its name) has a row called
    /// `row`, in any case, of whatever kind: no warning for a row that isn't there
    /// (one for a table that isn't). Unreal: `UDataTableFunctionLibrary::DoesDataTableRowExist`
    /// (`FindRowUnchecked` in C++); Godot: `Dictionary.has`.
    pub fn has_row(self, table: &str, row: &str) -> bool {
        let Some(path) = find(self.ctx, table, "tables.has_row") else { return false };
        loaded(self.ctx, &path).is_some_and(|table| table.row(row).is_some())
    }

    /// The names of the rows of the table `table` (its path in `assets/` or its
    /// name), in the table's order, as its file writes them; none, and a warning, if
    /// there's no such table. Unreal: `UDataTable::GetRowNames`; Godot: `Dictionary.keys`.
    pub fn row_names(self, table: &str) -> Vec<String> {
        let Some(path) = find(self.ctx, table, "tables.row_names") else { return Vec::new() };
        loaded(self.ctx, &path).map_or_else(Vec::new, |table| table.rows.iter().map(|(name, _)| name.clone()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorData, ClassFields, DataAppExt, DataRef},
        level::{spawn_object, LevelObjectData, ObjectKind},
        testing::{run, stop, test_app},
    };
    use std::path::PathBuf;

    /// What an enemy is, as a game would declare a table's rows.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Enemy {
        health: i32,
        speed: f32,
        flies: bool,
        says: Vec<String>,
        drops: DataRef<Loot>,
    }

    impl Default for Enemy {
        fn default() -> Self {
            Self { health: 10, speed: 1.5, flies: false, says: Vec::new(), drops: default() }
        }
    }

    impl GameData for Enemy {}

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Loot {
        name: String,
    }

    impl GameData for Loot {}

    /// What [`Reader`] read.
    #[derive(Resource, Default)]
    struct Log(Vec<String>);

    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Reader {
        table: String,
    }

    impl Actor for Reader {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let names = ctx.tables().row_names(&self.table);
            let mut said = vec![names.join(" ")];
            for name in &names {
                let enemy = ctx.tables().row::<Enemy>(&self.table, name).unwrap();
                let drops = enemy.drops.get(ctx).map_or("nothing".to_owned(), |loot| loot.name.clone());
                said.push(format!("{name}: {} {} {} {} {drops}", enemy.health, enemy.speed, enemy.flies, enemy.says.join("/")));
            }
            ctx.ecs.resource_mut::<Log>().0.push(said.join(" | "));
        }

        fn on_end(&mut self, ctx: &mut ActorContext) {
            let still = ctx.tables().row::<Enemy>(&self.table, "rat").is_some();
            ctx.ecs.resource_mut::<Log>().0.push(format!("end, readable: {still}"));
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("nos_tables_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, path: &str, text: &str) {
            let file = self.0.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const ENEMIES: &str = r#"(
        kind: "Enemy",
        rows: [
            (name: "Rat", fields: {"health": 3, "says": ["squeak"], "drops": "Loot/Cheese.data.ron"}),
            (name: "Bat", fields: {"speed": 4.0, "flies": true, "health": "many", "gone": 1}),
            (name: "rat", fields: {"health": 99}),
            (name: "", fields: {}),
            (name: "Ghost"),
        ],
    )"#;

    fn app(folder: &Folder) -> App {
        let mut app = test_app(60.0);
        app.init_resource::<Log>().add_data::<Enemy>().add_data::<Loot>().add_actor::<Reader>();
        app.world_mut().resource_mut::<DataAssets>().read_from(&folder.0);
        app
    }

    #[test]
    fn a_table_is_saved_and_read_back_as_it_was() {
        let folder = Folder::new("file");
        let mut table = DataTable::new("Enemy");
        let mut rat = TableRow { name: "Rat".into(), ..default() };
        rat.fields.insert("health".into(), Value::Number(3.into()));
        rat.fields.insert("says".into(), Value::Seq(vec![Value::String("Textures/rat.png".into())]));
        table.rows.push(rat);
        table.rows.push(TableRow { name: "Bat".into(), ..default() });
        let file = folder.0.join("Enemies.table.ron");
        table.save(&file).unwrap();
        let mut read = DataTable::load(&file).unwrap();
        assert_eq!(read, table);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains('\r') && text.ends_with(")\n"), "lines end as the Apartment's do: {text:?}");
        assert_eq!(read.row("  RAT ").map(|row| row.name.as_str()), Some("Rat"), "in any case");
        assert!(read.row("Cat").is_none());
        assert_eq!(read.texts_mut().collect::<Vec<_>>(), ["Textures/rat.png"]);
        // Text it doesn't understand is refused, never saved over.
        assert!(DataTable::from_text(r#"(kind: "Enemy", rows: [], more: 1)"#).is_err());
        assert!(DataTable::from_text(r#"(kind: "Enemy", rows: [(name: "A", health: 1)])"#).is_err());
        assert_eq!(DataTable::from_text(r#"(kind: "Enemy")"#), Ok(DataTable::new("Enemy")));
        assert!(wrong_row_name(" ").is_some() && wrong_row_name("a\nb").is_some() && wrong_row_name("Rat 2").is_none());
    }

    #[test]
    fn classes_read_rows_by_table_and_name() {
        let folder = Folder::new("read");
        folder.write("Tables/Enemies.table.ron", ENEMIES);
        folder.write("Loot/Cheese.data.ron", r#"(kind: "Loot", fields: {"name": "Cheese"})"#);
        folder.write("Other/Loot.TABLE.ron", r#"(kind: "Loot", rows: [(name: "Rat")])"#);
        // Another of the same name, after the first by path.
        folder.write("Zoo/Enemies.table.ron", r#"(kind: "Enemy", rows: [(name: "Bat", fields: {"speed": 9.0})])"#);
        folder.write("Old/Map.table.ron", r#"(kind: "Map", rows: [(name: "A")])"#);
        folder.write("Old/Broken.table.ron", "(kind: ");
        let mut app = app(&folder);
        let mut fields = ActorData::new("Reader");
        fields.set("table", r#""Tables/Enemies.table.ron""#).unwrap();
        let reader = LevelObjectData::new("Reader", Transform::IDENTITY, ObjectKind::Empty).with_actor(fields);
        let reading = spawn_object(app.world_mut(), &reader);
        run(&mut app, 0.1);
        let log = app.world().resource::<Log>().0.clone();
        // The second "rat" and the one with no name are left out; the wrong kind of
        // value and an unknown field: the defaults.
        assert_eq!(log, ["Rat Bat Ghost | Rat: 3 1.5 false squeak Cheese | Bat: 10 4 true  nothing | Ghost: 10 1.5 false  nothing"]);

        let mut ctx = ActorContext { ecs: app.world_mut(), entity: reading };
        assert_eq!(ctx.tables().row::<Enemy>("Enemies", "BAT").map(|bat| bat.speed), Some(4.0), "by name, the first by path; the row in any case");
        assert_eq!(ctx.tables().row::<Enemy>(r"Tables\Enemies.table.ron", " rat ").map(|rat| rat.health), Some(3));
        assert!(ctx.tables().row::<Loot>("Tables/Enemies.table.ron", "Rat").is_none(), "another kind");
        assert!(ctx.tables().row::<Loot>("Loot", "rat").is_some(), "the ending in any case");
        assert!(ctx.tables().row::<Enemy>("Enemies", "Cat").is_none());
        assert!(ctx.tables().row::<Enemy>("Map", "A").is_none(), "a kind the game doesn't have: not read");
        assert!(ctx.tables().has_row("Enemies", "ghost") && !ctx.tables().has_row("Enemies", "Cat"));
        assert!(!ctx.tables().has_row("Nowhere", "Rat") && ctx.tables().row_names("Nowhere").is_empty());
        assert!(ctx.tables().row_names("").is_empty());
        let tables = app.world().resource::<DataTables>();
        assert_eq!(tables.row::<Enemy>("Tables/Enemies.table.ron", "ghost").map(|g| g.health), Some(10));
        assert_eq!(tables.row_names("Other/Loot.TABLE.ron"), ["Rat"]);
        assert_eq!(tables.loaded.len(), 3, "the table of a kind the game lacks and the broken one are left out");

        stop(&mut app);
        assert_eq!(app.world().resource::<Log>().0.last().unwrap(), "end, readable: true");
        assert!(app.world().resource::<DataTables>().loaded.is_empty(), "none while editing");
        let left = std::fs::read_to_string(folder.0.join("Tables/Enemies.table.ron")).unwrap();
        assert_eq!(left, ENEMIES, "nothing is written");
    }

    #[test]
    fn a_table_not_saved_yet_is_read_as_the_tool_has_it() {
        let folder = Folder::new("instead");
        folder.write("Tables/Enemies.table.ron", ENEMIES);
        folder.write("Loot/Cheese.data.ron", r#"(kind: "Loot", fields: {"name": "Cheese"})"#);
        let mut app = app(&folder);
        let texts = [
            ("Tables/Enemies.table.ron", r#"(kind: "Enemy", rows: [(name: "Owl", fields: {"health": 7})])"#),
            ("Tables/Made.table.ron", r#"(kind: "Enemy", rows: [(name: "Moth")])"#),
            ("Tables/Broken.table.ron", "(kind: "),
            // A data asset's is the data assets': not read as a table.
            ("Loot/Cheese.data.ron", r#"(kind: "Loot", fields: {"name": "Brie"})"#),
        ];
        let texts = texts.map(|(path, text)| (path.to_owned(), text.to_owned()));
        app.world_mut().resource_mut::<DataAssets>().read_instead(BTreeMap::from(texts));
        app.update();
        let tables = app.world().resource::<DataTables>();
        assert_eq!(tables.row_names("Tables/Enemies.table.ron"), ["Owl"], "as the tool has it, not its file");
        assert_eq!(tables.row::<Enemy>("Tables/Enemies.table.ron", "owl").map(|owl| owl.health), Some(7));
        assert_eq!(tables.row_names("Tables/Made.table.ron"), ["Moth"], "one with no file yet too");
        assert_eq!(tables.loaded.len(), 2, "one that can't be read is left out, a data asset isn't a table");
        assert_eq!(app.world().resource::<DataAssets>().get::<Loot>("Loot/Cheese.data.ron").map(|loot| loot.name.clone()).as_deref(), Some("Brie"));
    }

    #[test]
    fn many_rows_are_read_fast() {
        let folder = Folder::new("many");
        let mut table = DataTable::new("Enemy");
        for i in 0..5000 {
            let mut row = TableRow { name: format!("Enemy {i}"), ..default() };
            row.fields.insert("health".into(), Value::Number((i as i64).into()));
            table.rows.push(row);
        }
        table.save(&folder.0.join("Many.table.ron")).unwrap();
        let mut app = app(&folder);
        let start = std::time::Instant::now();
        app.update();
        let took = start.elapsed();
        assert_eq!(app.world().resource::<DataTables>().row::<Enemy>("Many.table.ron", "enemy 4999").map(|e| e.health), Some(4999));
        eprintln!("5000 rows read in {took:?}");
        assert!(took.as_secs_f32() < 5.0, "{took:?}");
    }

    fn enemy_kind() -> DataKind {
        let mut app = App::new();
        app.add_data::<Enemy>().add_data::<Loot>();
        app.world_mut().resource_mut::<DataRegistry>().0.remove("Enemy").unwrap()
    }

    #[test]
    fn a_table_keeps_the_csv_its_made_from_and_is_reimported_from_it() {
        let folder = Folder::new("source");
        folder.write("Data/Enemies.csv", "Name,health\nRat,3\nBat,x\n");
        let outside = Folder::new("source_outside");
        outside.write("Foes.csv", "Name,health\nOwl,8\n");
        let data = enemy_kind();
        let mut table = DataTable::new("Enemy");
        table.set_source(&folder.0, &folder.0.join("Data").join("Enemies.csv"));
        assert_eq!(table.source, "Data/Enemies.csv", "in assets/, by its path there");
        let (again, problems) = table.reimported(&folder.0, &data).unwrap();
        assert_eq!((again.kind.as_str(), again.source.as_str()), ("Enemy", "Data/Enemies.csv"));
        assert_eq!(again.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Rat", "Bat"]);
        assert_eq!(again.rows[0].fields["health"], Value::Number(3.into()));
        assert_eq!(problems.last().unwrap(), "Line 3, row \"Bat\": health is \"x\", not a whole number: its default", "what from_csv says");
        // Saved, it's kept; one made in the editor says none.
        let text = again.to_text().unwrap();
        assert!(text.contains("source: \"Data/Enemies.csv\""), "{text}");
        assert_eq!(DataTable::from_text(&text).unwrap(), again);
        assert!(!DataTable::new("Enemy").to_text().unwrap().contains("source"));
        // Outside assets/: none noted (a path on this computer isn't kept in the game),
        // but it can be reimported from where the editor keeps it.
        assert!(!table.set_source(&folder.0, &outside.0.join("Foes.csv")));
        assert_eq!(table.source, "");
        assert!(!table.to_text().unwrap().contains("source"));
        assert!(table.reimported(&folder.0, &data).unwrap_err().contains("wasn't made from a CSV"));
        assert_eq!(table.reimported_from(&outside.0.join("Foes.csv"), &data).unwrap().0.rows[0].name, "Owl");
        // None, gone, or not UTF-8: why not.
        assert!(DataTable::new("Enemy").reimported(&folder.0, &data).unwrap_err().contains("wasn't made from a CSV"));
        std::fs::remove_file(outside.0.join("Foes.csv")).unwrap();
        assert!(table.reimported_from(&outside.0.join("Foes.csv"), &data).unwrap_err().starts_with("Foes.csv can't be read"));
        std::fs::write(outside.0.join("Foes.csv"), b"Name\n\xe9t\xe9\n").unwrap();
        assert!(table.reimported_from(&outside.0.join("Foes.csv"), &data).unwrap_err().contains("CSV UTF-8"));
    }

    #[test]
    fn a_table_changed_while_playing_is_read_again_its_rows_kept_where_they_are() {
        let folder = Folder::new("again");
        let path = "Tables/Enemies.table.ron";
        folder.write(path, r#"(kind: "Enemy", rows: [(name: "Rat", fields: {"health": 3}), (name: "Bat"), (name: "Ghost")])"#);
        let mut app = app(&folder);
        app.update();
        let rat = app.world().resource::<DataTables>().row::<Enemy>(path, "rat").unwrap();
        let now = r#"(kind: "Enemy", rows: [(name: "Bat", fields: {"health": 5}), (name: "RAT", fields: {"health": 4}), (name: "Moth"), (name: "moth")])"#;
        read_table_again(app.world_mut(), path, now);
        let tables = app.world().resource::<DataTables>();
        assert_eq!(tables.row_names(path), ["Bat", "RAT", "Moth"], "in its order now, the second Moth left out");
        assert_eq!(tables.row::<Enemy>(path, "rat").map(|rat| rat.health), Some(4));
        assert_eq!(tables.row::<Enemy>(path, "bat").map(|bat| bat.health), Some(5));
        assert!(tables.row::<Enemy>(path, "ghost").is_none(), "taken out, not found");
        assert_eq!(tables.loaded[path].gone.len(), 1, "but kept until play stops");
        assert_eq!(rat.health, 3, "what game code held keeps what it had");
        // Another kind, text that can't be read, a table play didn't start with: as it was.
        read_table_again(app.world_mut(), path, r#"(kind: "Loot", rows: [])"#);
        read_table_again(app.world_mut(), path, "(kind: ");
        read_table_again(app.world_mut(), "Tables/New.table.ron", now);
        let tables = app.world().resource::<DataTables>();
        assert_eq!((tables.row_names(path).len(), tables.loaded.len()), (3, 1));
        stop(&mut app);
        read_table_again(app.world_mut(), path, now);
        assert!(app.world().resource::<DataTables>().loaded.is_empty(), "nothing while editing");
    }
}
