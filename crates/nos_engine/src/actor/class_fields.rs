//! What a Rust class's own code says about its fields, read by
//! `#[derive(ClassFields)]` (the `nos_derive` crate) as Unreal's header tool
//! reads a C++ class's `UPROPERTY`s: each field's saved name, its `///` comment
//! (its tooltip) and its type, so the engine knows an array's elements and an
//! object reference's class without trying values on the class.
//!
//! C++ classes say the same with `f.add(...)` (the kind from the member's type)
//! and the engine's header tool (`nos_header_tool`, the comments).

use std::marker::PhantomData;

use bevy::log::warn;
use ron::Value;

use super::{data::GameData, DataRef, FieldKind, FieldList, ObjectRef};

/// What a class's struct says about its fields; made by
/// `#[derive(ClassFields)]`, which every [`Actor`](super::Actor) and
/// [`GameData`] needs. Unreal: the reflection data its header tool makes from a
/// `UCLASS`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` doesn't say what its fields are",
    label = "an actor class or a kind of data needs #[derive(ClassFields)]",
    note = "add ClassFields to its derives: #[derive(Component, Default, Serialize, Deserialize, ClassFields)] (a kind of data without Component)"
)]
pub trait ClassFields {
    /// Each of its fields as the level saves it, in the struct's order.
    fn class_fields() -> Vec<ClassField>;
}

/// One field of a class, as `#[derive(ClassFields)]` read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassField {
    /// As the level saves it (serde's `rename` followed).
    pub name: &'static str,
    /// The `///` comment above it ("" for none): its tooltip in Details,
    /// unless the class's [`fields`](super::Actor::fields) gives one.
    pub doc: &'static str,
    /// Its type, where the engine can describe it ([`FieldValue`]); none for
    /// another (your own struct, a `Vec3`), shown by its default's value.
    pub value: Option<FieldType>,
}

/// The type of a class field, as Details shows it. Unreal: an `FProperty`'s
/// class, and an `FArrayProperty`'s `Inner`.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldType {
    /// Its kind, or its elements' for an array.
    pub kind: FieldKind,
    /// A `Vec` of `kind`.
    pub array: bool,
    /// For [`FieldKind::Object`]: the class the object must have, "" for any;
    /// for [`FieldKind::Data`]: the kind of data; for [`FieldKind::Row`]: the kind
    /// of the table's rows, "" for any.
    pub object_class: String,
}

/// A type a class field can be, that Details shows with a box of its kind:
/// `f32` (and `f64`), `i32` (and the other whole numbers: `i8` to `i64`,
/// `u8` to `u64`, `isize`, `usize`), `bool`, `String`, [`ObjectRef<T>`],
/// [`DataRef<T>`], [`EventCall`](super::EventCall), [`RowRef<T>`](super::RowRef), and a `Vec` of any of them. Unreal: the property types of a `UPROPERTY`. Other
/// types are shown by their default's value.
pub trait FieldValue {
    fn field_type() -> FieldType;
}

macro_rules! field_values {
    ($($t:ty => $kind:ident),*) => {$(
        impl FieldValue for $t {
            fn field_type() -> FieldType {
                FieldType { kind: FieldKind::$kind, array: false, object_class: String::new() }
            }
        }
        impl FieldValue for Vec<$t> {
            fn field_type() -> FieldType {
                FieldType { array: true, ..<$t>::field_type() }
            }
        }
    )*};
}
field_values!(
    f32 => Float, f64 => Float,
    i32 => Int, i8 => Int, i16 => Int, i64 => Int, isize => Int,
    u8 => Int, u16 => Int, u32 => Int, u64 => Int, usize => Int,
    bool => Bool, String => Text
);

impl<T: 'static> FieldValue for ObjectRef<T> {
    fn field_type() -> FieldType {
        FieldType { kind: FieldKind::Object, array: false, object_class: ObjectRef::<T>::class() }
    }
}

impl<T: 'static> FieldValue for Vec<ObjectRef<T>> {
    fn field_type() -> FieldType {
        FieldType { array: true, ..ObjectRef::<T>::field_type() }
    }
}

impl<T: GameData> FieldValue for DataRef<T> {
    fn field_type() -> FieldType {
        FieldType { kind: FieldKind::Data, array: false, object_class: super::class_name::<T>() }
    }
}

impl<T: GameData> FieldValue for Vec<DataRef<T>> {
    fn field_type() -> FieldType {
        FieldType { array: true, ..DataRef::<T>::field_type() }
    }
}

/// For `#[derive(ClassFields)]`: a field's type, or none where it isn't a
/// [`FieldValue`] (`(&Probe::<T>::new()).field_type()` picks [`Described`]
/// where it applies, else [`NotDescribed`]).
#[doc(hidden)]
pub struct Probe<T>(PhantomData<fn() -> T>);

impl<T> Probe<T> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Probe(PhantomData)
    }
}

#[doc(hidden)]
pub trait Described {
    fn field_type(&self) -> Option<FieldType>;
}

impl<T: FieldValue> Described for Probe<T> {
    fn field_type(&self) -> Option<FieldType> {
        Some(T::field_type())
    }
}

#[doc(hidden)]
pub trait NotDescribed {
    fn field_type(&self) -> Option<FieldType>;
}

impl<T> NotDescribed for &Probe<T> {
    fn field_type(&self) -> Option<FieldType> {
        None
    }
}

/// From what `#[derive(ClassFields)]` read, the fields with these `defaults`:
/// which are arrays, with their elements' kind, which name an object, with its
/// class, which a data asset, with its kind, and which a table's row, with its rows' kind. Warns about a saved field the
/// derive didn't read (renamed by serde in a way it doesn't follow).
pub(crate) fn kinds(class: &str, defaults: Vec<(String, Value)>, described: &[ClassField]) -> FieldList {
    let mut list = FieldList { defaults, ..Default::default() };
    for (name, _) in &list.defaults {
        let Some(field) = described.iter().find(|f| f.name == name) else {
            warn!("Class {class}: its field \"{name}\" isn't one #[derive(ClassFields)] read; shown by its default only");
            continue;
        };
        let Some(value) = &field.value else { continue };
        if value.array {
            list.arrays.insert(name.clone(), value.kind);
        }
        match value.kind {
            FieldKind::Object => drop(list.objects.insert(name.clone(), value.object_class.clone())),
            FieldKind::Data => drop(list.data.insert(name.clone(), value.object_class.clone())),
            FieldKind::EventCall => drop(list.calls.insert(name.clone())),
            FieldKind::Row => drop(list.rows.insert(name.clone(), value.object_class.clone())),
            _ => {}
        }
    }
    list
}
