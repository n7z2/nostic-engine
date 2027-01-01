//! Class fields that choose a data table and one of its rows, as Unreal's
//! `FDataTableRowHandle` (with its `RowType` meta, which only takes tables of one
//! row struct): chosen in Properties, the table in a picker of the tables of the
//! field's kind and the row in a dropdown of that table's rows, saved in the level as
//! `{"table": path, "row": name}`, and read from game code when it's needed.
//!
//! Rust: [`RowRef<T>`] (any kind of rows with [`AnyRow`]); C++: `nos::RowRef<T>`,
//! read with `tables.row(field)` (`NOS_ROW_REF`).

use std::{any::TypeId, fmt, marker::PhantomData, sync::Arc};

use ron::Value;
use serde::{Deserialize, Serialize};

use super::{
    class_fields::{FieldType, FieldValue},
    class_name, ActorContext, FieldKind, GameData,
};

/// The keys of a [`RowRef`] as levels save it: `{"table": path, "row": name}`.
pub(crate) const TABLE_KEY: &str = "table";
pub(crate) const ROW_KEY: &str = "row";

/// For [`RowRef`]: rows of any kind, from any table (Unreal: an
/// `FDataTableRowHandle` without `RowType`). Read its row with
/// `ctx.tables().row::<T>(&field.table, &field.row)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnyRow;

/// A class field (or a field of a kind of data) choosing a data table whose rows are
/// of the kind `T` and one of its rows: in Properties, a picker of only the tables of
/// that kind, and a dropdown of the chosen table's rows. Saved as
/// `{"table": path, "row": name}`; a table moved in Assets is followed. Read it with
/// [`get`](Self::get). Unreal: a `UPROPERTY(meta = (RowType = "EnemyRow"))
/// FDataTableRowHandle` and its `GetRow<T>`; Unity: a `ScriptableObject` and a key;
/// Godot: a `Resource` and a key. C++: `nos::RowRef<T>`, read with `tables.row(field)`.
///
/// ```ignore
/// #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
/// #[serde(default)]
/// struct Spawner { enemy: RowRef<Enemy> }
/// // in an event:
/// if let Some(enemy) = self.enemy.get(ctx) { ctx.log().info(&format!("{} health", enemy.health)); }
/// ```
#[derive(Serialize, Deserialize)]
#[serde(default, bound = "")]
pub struct RowRef<T: 'static = AnyRow> {
    /// The table: its path in `assets/` ("Data/Enemies.table.ron"), as Properties
    /// chooses it, or only its name ("Enemies"); "" for none.
    pub table: String,
    /// The row's name, found in any case; "" for none.
    pub row: String,
    #[serde(skip)]
    kind: PhantomData<fn() -> T>,
}

impl<T: 'static> RowRef<T> {
    /// The row `row` of the table `table` (its path in `assets/` or its name), for a
    /// field's default or to keep one found in code.
    pub fn new(table: impl Into<String>, row: impl Into<String>) -> Self {
        Self { table: table.into(), row: row.into(), kind: PhantomData }
    }

    /// Whether it names no row: no table, or no row of it, is chosen. Unreal:
    /// `FDataTableRowHandle::IsNull`.
    pub fn is_none(&self) -> bool {
        self.table.trim().is_empty() || self.row.trim().is_empty()
    }

    /// The kind of rows it takes ("" for any): `T`'s name.
    pub(crate) fn kind() -> String {
        if TypeId::of::<T>() == TypeId::of::<AnyRow>() {
            String::new()
        } else {
            class_name::<T>()
        }
    }

    /// As a level saves it: for tools, such as the editor's Properties.
    pub fn saved(&self) -> Value {
        saved(&self.table, &self.row)
    }

    /// One as a level saves it; none if `value` isn't one.
    pub fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Map(_) => value.clone().into_rust().ok(),
            _ => None,
        }
    }
}

impl<T: GameData> RowRef<T> {
    /// Its row's values, as they are now; none if it names none ([`is_none`](Self::is_none),
    /// said nowhere), or if there's no such table or row, or the table's rows are of
    /// another kind (said in the log, as [`TablesGroup::row`](super::group::TablesGroup::row)
    /// says). Ask again rather than keep it: a table changed while playing in the
    /// editor is read again at once. Unreal: `FDataTableRowHandle::GetRow<T>`.
    pub fn get(&self, ctx: &mut ActorContext) -> Option<Arc<T>> {
        if self.is_none() {
            return None;
        }
        ctx.tables().row::<T>(&self.table, &self.row)
    }
}

/// A row field as levels save it: the table's path and the row's name ("" for none).
pub(crate) fn saved(table: &str, row: &str) -> Value {
    let mut map = ron::Map::new();
    map.insert(Value::String(TABLE_KEY.into()), Value::String(table.into()));
    map.insert(Value::String(ROW_KEY.into()), Value::String(row.into()));
    Value::Map(map)
}

impl<T: 'static> FieldValue for RowRef<T> {
    fn field_type() -> FieldType {
        FieldType { kind: FieldKind::Row, array: false, object_class: Self::kind() }
    }
}

impl<T: 'static> FieldValue for Vec<RowRef<T>> {
    fn field_type() -> FieldType {
        FieldType { array: true, ..RowRef::<T>::field_type() }
    }
}

impl<T: 'static> Default for RowRef<T> {
    fn default() -> Self {
        Self::new("", "")
    }
}

impl<T: 'static> Clone for RowRef<T> {
    fn clone(&self) -> Self {
        Self::new(self.table.clone(), self.row.clone())
    }
}

impl<T: 'static> PartialEq for RowRef<T> {
    fn eq(&self, other: &Self) -> bool {
        (&self.table, &self.row) == (&other.table, &other.row)
    }
}

impl<T: 'static> Eq for RowRef<T> {}

impl<T: 'static> fmt::Debug for RowRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowRef").field("table", &self.table).field("row", &self.row).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorData, ActorRegistry, ClassFields, DataAppExt, DataAssets, DataRegistry},
        level::{spawn_object, LevelObjectData, ObjectKind},
        testing::{run, stop, test_app},
    };
    use bevy::prelude::*;
    use std::path::PathBuf;

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Enemy {
        health: i32,
        /// What it drops, a row of a table of loot.
        drops: RowRef<Loot>,
    }
    impl GameData for Enemy {}

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Loot {
        name: String,
    }
    impl GameData for Loot {}

    /// What [`Spawner`] read.
    #[derive(Resource, Default)]
    struct Said(Vec<String>);

    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Spawner {
        /// The enemy it makes.
        enemy: RowRef<Enemy>,
        waves: Vec<RowRef<Enemy>>,
        wrong: RowRef<Loot>,
        any: RowRef,
    }

    impl Actor for Spawner {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let enemy = self.enemy.get(ctx);
            let drops = enemy.as_ref().and_then(|enemy| enemy.drops.get(ctx));
            let mut said = vec![format!(
                "enemy {} drops {}",
                enemy.map_or("none".to_owned(), |e| e.health.to_string()),
                drops.map_or("nothing".to_owned(), |loot| loot.name.clone())
            )];
            for wave in &self.waves {
                said.push(wave.get(ctx).map_or("none".to_owned(), |e| e.health.to_string()));
            }
            said.push(format!("wrong {}", self.wrong.get(ctx).is_some()));
            let any = ctx.tables().row::<Loot>(&self.any.table, &self.any.row);
            said.push(format!("any {}", any.map_or("none".to_owned(), |loot| loot.name.clone())));
            ctx.ecs.resource_mut::<Said>().0.push(said.join(", "));
        }
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder() -> Folder {
        let folder = std::env::temp_dir().join(format!("nos_row_ref_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("Data")).unwrap();
        let enemies = r#"(kind: "Enemy", rows: [
            (name: "Rat", fields: {"health": 3, "drops": {"table": "Loot", "row": "cheese"}}),
            (name: "Bat", fields: {"health": 5}),
        ])"#;
        std::fs::write(folder.join("Data/Enemies.table.ron"), enemies).unwrap();
        std::fs::write(folder.join("Data/Loot.table.ron"), r#"(kind: "Loot", rows: [(name: "Cheese", fields: {"name": "Cheese"})])"#).unwrap();
        Folder(folder)
    }

    #[test]
    fn a_row_field_is_saved_as_its_table_and_row_and_says_its_kind() {
        let field = RowRef::<Enemy>::new("Data/Enemies.table.ron", "Rat");
        assert_eq!(field.saved(), saved("Data/Enemies.table.ron", "Rat"));
        assert_eq!(RowRef::<Enemy>::read(&field.saved()), Some(field.clone()));
        assert_eq!(RowRef::<Enemy>::read(&Value::String("Data/Enemies.table.ron".into())), None, "a path alone isn't one");
        let text = ron::to_string(&field).unwrap();
        assert_eq!(ron::from_str::<RowRef<Enemy>>(&text).unwrap(), field);
        assert!(!field.is_none());
        assert!(RowRef::<Enemy>::new("Data/Enemies.table.ron", " ").is_none() && RowRef::<Enemy>::new("", "Rat").is_none());
        // A level's map with only the table: the row none.
        let only_table = ron::from_str::<Value>(r#"{"table": "Enemies"}"#).unwrap();
        assert_eq!(RowRef::<Enemy>::read(&only_table), Some(RowRef::new("Enemies", "")));

        let mut app = test_app(60.0);
        app.add_data::<Enemy>().add_data::<Loot>().add_actor::<Spawner>();
        let class = &app.world().resource::<ActorRegistry>().0["Spawner"];
        let rows: Vec<_> = class.rows.iter().map(|(field, kind)| (field.as_str(), kind.as_str())).collect();
        assert_eq!(rows, [("any", ""), ("enemy", "Enemy"), ("waves", "Enemy"), ("wrong", "Loot")], "the kind its rows must be, \"\" for any");
        assert_eq!(class.arrays.get("waves"), Some(&FieldKind::Row), "known while empty");
        assert_eq!(class.default_of("enemy"), Some(&saved("", "")));
        assert!(class.fits("enemy", &saved("Data/Enemies.table.ron", "Rat")));
        assert!(!class.fits("enemy", &Value::String("Data/Enemies.table.ron".into())));
        assert_eq!(class.info("enemy").tooltip, "The enemy it makes.");
        let enemy = &app.world().resource::<DataRegistry>().0["Enemy"].fields;
        assert_eq!(enemy.rows["drops"], "Loot", "a kind of data may have one too");
    }

    #[test]
    fn a_row_field_gives_its_row_or_none_with_what_went_wrong() {
        let folder = folder();
        let mut app = test_app(60.0);
        app.init_resource::<Said>().add_data::<Enemy>().add_data::<Loot>().add_actor::<Spawner>();
        app.world_mut().resource_mut::<DataAssets>().read_from(&folder.0);
        let mut actor = ActorData::new("Spawner");
        actor.set("enemy", r#"{"table": "Data/Enemies.table.ron", "row": "RAT"}"#).unwrap();
        let waves = r#"[{"table": "Enemies", "row": "Bat"}, {"table": "Data/Enemies.table.ron", "row": "Ghost"}, {"table": "Gone", "row": "Rat"}, {"table": "", "row": ""}]"#;
        actor.set("waves", waves).unwrap();
        // Rows of another kind: none (and a warning).
        actor.set("wrong", r#"{"table": "Data/Enemies.table.ron", "row": "Rat"}"#).unwrap();
        actor.set("any", r#"{"table": "Data/Loot.table.ron", "row": "Cheese"}"#).unwrap();
        spawn_object(app.world_mut(), &LevelObjectData::new("Spawner", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor));
        run(&mut app, 0.1);
        // The row it names in any case, the row a row names, a table by its name,
        // rows that aren't there, and one naming none.
        assert_eq!(app.world().resource::<Said>().0, ["enemy 3 drops Cheese, 5, none, none, none, wrong false, any Cheese"]);
        stop(&mut app);
    }
}
