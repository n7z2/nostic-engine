//! The fields of an actor class or of a [kind of data](super::data), as the
//! editor and saved files know them: their defaults, what kind each is and what
//! the code says about them. Both have the same, so the editor shows and checks
//! both the same way.

use std::collections::{BTreeMap, BTreeSet};

use ron::Value;

use super::{class_fields, display_name, field_info, ClassFields, FieldInfo, FieldKind, Fields};

/// A class's fields, or a kind of data's. Unreal: the `FProperty`s of a `UClass`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldList {
    /// Every field with its default value, for editing.
    pub defaults: Vec<(String, Value)>,
    /// The fields that are arrays (`Vec<T>` in Rust, `std::vector<T>` in C++),
    /// by name, with the kind of their elements, known even where the default
    /// is empty. Unreal: a `TArray<T>` property (`FArrayProperty` and its
    /// `Inner`). An array of anything else isn't here ("set in code").
    pub arrays: BTreeMap<String, FieldKind>,
    /// The fields that name another object of the level
    /// ([`ObjectRef`](super::ObjectRef), `nos::Entity` in C++), or arrays of
    /// them, with the class that object must have ("" for any). Their defaults
    /// are names ("" for none), as the level saves them. Unreal: an
    /// `FObjectProperty` and its `PropertyClass`. A kind of data has none.
    pub objects: BTreeMap<String, String>,
    /// The fields that name a data asset ([`DataRef`](super::DataRef),
    /// `nos::DataRef<T>` in C++), or arrays of them, with the kind of data it
    /// must be. Their values are the file's path in `assets/` ("" for none).
    /// Unreal: a `TObjectPtr<UItemData>` property and its `PropertyClass`.
    pub data: BTreeMap<String, String>,
    /// The fields that are event calls ([`EventCall`](super::EventCall),
    /// `nos::EventCall` in C++), or arrays of them: an object of the level and
    /// one of its events, saved as `{"object": name, "event": name}`. Unity: a
    /// `UnityEvent`. A kind of data has none.
    pub calls: BTreeSet<String>,
    /// The fields that choose a data table and one of its rows
    /// ([`RowRef`](super::RowRef), `nos::RowRef<T>` in C++), or arrays of them, with
    /// the kind of data the table's rows must be ("" for any). Saved as
    /// `{"table": path, "row": name}`. Unreal: an `FDataTableRowHandle` property and
    /// its `RowType` meta.
    pub rows: BTreeMap<String, String>,
    /// What the code says about its fields besides their values (a tooltip,
    /// a unit, limits, an edit condition, an asset kind), by name; fields it
    /// says nothing about aren't here. Unreal: each `UPROPERTY`'s `meta`.
    pub info: BTreeMap<String, FieldInfo>,
}

impl FieldList {
    /// The fields of a Rust struct called `name`: from its defaults, what
    /// `#[derive(ClassFields)]` read (an array's elements, an object's class, a
    /// comment for a tooltip), and what `say` says (the struct's `fields`).
    pub(crate) fn of_rust<T: Default + serde::Serialize + ClassFields>(name: &str, say: fn(&mut Fields)) -> Self {
        let defaults = match ron::to_string(&T::default()).map(|text| ron::from_str(&text)) {
            Ok(Ok(Value::Map(fields))) => fields
                .into_iter()
                .filter_map(|(key, value)| match key {
                    Value::String(key) => Some((key, value)),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(), // a struct without fields
        };
        let described = T::class_fields();
        let mut list = class_fields::kinds(name, defaults, &described);
        let mut fields = Fields::default();
        for field in described.iter().filter(|f| !f.doc.is_empty()) {
            if list.has(field.name) {
                fields.field(field.name).tooltip(field.doc);
            }
        }
        say(&mut fields);
        list.info = fields.list;
        field_info::check(name, &mut list);
        list
    }

    /// Whether it has a field called `name`.
    pub fn has(&self, name: &str) -> bool {
        self.defaults.iter().any(|(n, _)| n == name)
    }

    /// The value its field `name` has where nothing else is said.
    pub fn default_of(&self, name: &str) -> Option<&Value> {
        self.defaults.iter().find(|(n, _)| n == name).map(|(_, value)| value)
    }

    /// What the code says about the field `name` (nothing, if it says nothing).
    pub fn info(&self, name: &str) -> &FieldInfo {
        static NONE: FieldInfo = FieldInfo::NONE;
        self.info.get(name).unwrap_or(&NONE)
    }

    /// The name Details shows for the field `name`: the one the code says
    /// ([`FieldInfo::display_name`]), else one made from `name` as Unreal's
    /// ([`crate::actor::display_name`]: `signed_by` is "Signed By"). For the
    /// editor, not game code.
    pub fn display_name(&self, name: &str) -> String {
        let said = self.info(name).display_name.trim();
        if !said.is_empty() {
            return said.to_owned();
        }
        display_name(name, matches!(self.default_of(name), Some(Value::Bool(_))))
    }

    /// Whether the field `name` can be edited where the fields have these `values`
    /// (the others their defaults): its edit condition
    /// ([`FieldInfo::edit_condition`]) is met, or it has none.
    pub fn editable(&self, name: &str, values: &BTreeMap<String, Value>) -> bool {
        field_info::condition_met(self.info(name), values, &self.defaults)
    }

    /// Whether `value` can be the field `name`: it has that field, and the value
    /// is of its kind.
    pub fn fits(&self, name: &str, value: &Value) -> bool {
        let Some(default) = self.default_of(name) else { return false };
        let one = |kind: FieldKind, value: &Value| match kind {
            FieldKind::Float | FieldKind::Int => matches!(value, Value::Number(_)),
            FieldKind::Bool => matches!(value, Value::Bool(_)),
            FieldKind::Text | FieldKind::Data => matches!(value, Value::String(_)),
            // A name, or the object found for it.
            FieldKind::Object => matches!(value, Value::String(_) | Value::Map(_)),
            FieldKind::EventCall | FieldKind::Row => matches!(value, Value::Map(_)),
        };
        if let Some(kind) = self.arrays.get(name) {
            return matches!(value, Value::Seq(items) if items.iter().all(|item| one(*kind, item)));
        }
        if self.objects.contains_key(name) {
            return one(FieldKind::Object, value);
        }
        if self.calls.contains(name) {
            return one(FieldKind::EventCall, value);
        }
        if self.rows.contains_key(name) {
            return one(FieldKind::Row, value);
        }
        std::mem::discriminant(default) == std::mem::discriminant(value)
    }
}

/// Every text in saved `fields`, also those in arrays: the paths of sounds,
/// the names of objects.
pub(crate) fn texts_mut(fields: &mut BTreeMap<String, Value>) -> impl Iterator<Item = &mut String> {
    fields.values_mut().flat_map(value_texts_mut)
}

/// The texts in one saved field: itself, or those of an array or whatever else it
/// holds (not the names in a map).
pub(crate) fn value_texts_mut(value: &mut Value) -> Box<dyn Iterator<Item = &mut String> + '_> {
    match value {
        Value::String(text) => Box::new(std::iter::once(text)),
        Value::Seq(items) => Box::new(items.iter_mut().flat_map(value_texts_mut)),
        Value::Option(Some(inside)) => value_texts_mut(inside),
        Value::Map(map) => Box::new(map.values_mut().flat_map(value_texts_mut)),
        _ => Box::new(std::iter::empty()),
    }
}
