//! The files of `assets/` a game component names: its texts whose field says what kind
//! of asset it is (`#[reflect(@AssetKind::Sound)]`) or of data asset
//! (`#[reflect(@DataOf("Item"))]`), found by Bevy's reflection, so a
//! tool can list them (Where It's Used) and change them (a file moved or renamed).
//!
//! ```ignore
//! #[derive(Component, Reflect, Default)]
//! #[reflect(Component, Default)]
//! pub struct Hatch {
//!     #[reflect(@AssetKind::Sound)]
//!     pub creak: String,
//!     /// Each a picture; a list or an `Option` of texts says it once for all of them.
//!     #[reflect(@AssetKind::Texture)]
//!     pub posters: Vec<String>,
//! }
//! ```

use bevy::reflect::{attributes::CustomAttributes, PartialReflect, ReflectMut, TypeInfo, VariantInfo};

use super::field_info::{AssetKind, DataOf};

/// Calls `visit` with each text of `value` (a game component, or any reflected value)
/// that names a file of `assets/`: a `String` field with an asset kind
/// (`#[reflect(@AssetKind::Sound)]`) or a data asset's (`#[reflect(@DataOf("Item"))]`,
/// visited as [`AssetKind::Data`]), and each text inside such a field's list, array,
/// tuple, map's values or enum variant (an `Option`); a struct inside goes by its own
/// fields' kinds, also in a list. `visit` gets the kind, where the field is (its name,
/// `ease.sound` inside a struct or variant, a tuple's field by its place) and the text,
/// which it may change: what a file moved or renamed corrects. A set's texts aren't
/// visited (Bevy's sets can't be changed in place); an empty text (none) is. Unreal: the
/// soft object paths a package's properties hold, as the asset registry gathers them and
/// `FSoftObjectPathFixupArchive` changes them after a move; Unity: `AssetDatabase.
/// GetDependencies` over a component's serialized object references.
pub fn for_each_asset_path(value: &mut dyn PartialReflect, mut visit: impl FnMut(AssetKind, &str, &mut String)) {
    walk(value, None, "", &mut visit);
}

fn kind_of(attributes: &CustomAttributes) -> Option<AssetKind> {
    attributes.get::<AssetKind>().copied().or_else(|| attributes.contains::<DataOf>().then_some(AssetKind::Data))
}

fn joined(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_owned()
    } else {
        format!("{at}.{name}")
    }
}

/// `kind` the asset kind of the field `value` is in (or is), passed on into its lists,
/// tuples and enum variants but not into a struct's fields.
fn walk(value: &mut dyn PartialReflect, kind: Option<AssetKind>, at: &str, visit: &mut dyn FnMut(AssetKind, &str, &mut String)) {
    if let Some(kind) = kind {
        if let Some(text) = value.try_downcast_mut::<String>() {
            visit(kind, at, text);
            return;
        }
    }
    let info = value.get_represented_type_info();
    match value.reflect_mut() {
        ReflectMut::Struct(fields) => {
            let info = match info {
                Some(TypeInfo::Struct(info)) => Some(info),
                _ => None,
            };
            for i in 0..fields.field_len() {
                let Some(name) = fields.name_at(i).map(str::to_owned) else { continue };
                let own = info.and_then(|info| info.field(&name)).and_then(|field| kind_of(field.custom_attributes()));
                if let Some(field) = fields.field_at_mut(i) {
                    walk(field, own, &joined(at, &name), visit);
                }
            }
        }
        ReflectMut::TupleStruct(fields) => {
            let info = match info {
                Some(TypeInfo::TupleStruct(info)) => Some(info),
                _ => None,
            };
            for i in 0..fields.field_len() {
                let own = info.and_then(|info| info.field_at(i)).and_then(|field| kind_of(field.custom_attributes()));
                if let Some(field) = fields.field_mut(i) {
                    walk(field, own, &joined(at, &i.to_string()), visit);
                }
            }
        }
        ReflectMut::Enum(variant) => {
            let info = match info {
                Some(TypeInfo::Enum(info)) => info.variant(variant.variant_name()),
                _ => None,
            };
            for i in 0..variant.field_len() {
                let name = variant.name_at(i).map(str::to_owned);
                let own = match (info, &name) {
                    (Some(VariantInfo::Struct(fields)), Some(name)) => fields.field(name).and_then(|field| kind_of(field.custom_attributes())),
                    (Some(VariantInfo::Tuple(fields)), None) => fields.field_at(i).and_then(|field| kind_of(field.custom_attributes())),
                    _ => None,
                };
                // A struct variant's fields by name: Bevy 0.16's `DynamicEnum` finds only a
                // tuple variant's by place. An `Option`'s value is its field's.
                let (field, place) = match &name {
                    Some(name) => (variant.field_mut(name), joined(at, name)),
                    None => (variant.field_at_mut(i), at.to_owned()),
                };
                if let Some(field) = field {
                    walk(field, own.or(kind), &place, visit);
                }
            }
        }
        ReflectMut::Tuple(fields) => {
            for i in 0..fields.field_len() {
                if let Some(field) = fields.field_mut(i) {
                    walk(field, kind, &joined(at, &i.to_string()), visit);
                }
            }
        }
        ReflectMut::List(items) => {
            for i in 0..items.len() {
                if let Some(item) = items.get_mut(i) {
                    walk(item, kind, at, visit);
                }
            }
        }
        ReflectMut::Array(items) => {
            for i in 0..items.len() {
                if let Some(item) = items.get_mut(i) {
                    walk(item, kind, at, visit);
                }
            }
        }
        ReflectMut::Map(items) => {
            for i in 0..items.len() {
                if let Some((_, item)) = items.get_at_mut(i) {
                    walk(item, kind, at, visit);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bevy::reflect::Reflect;

    use super::*;

    #[derive(Reflect, Default)]
    struct Hatch {
        #[reflect(@AssetKind::Sound)]
        creak: String,
        /// Not a file: no kind.
        label: String,
        #[reflect(@AssetKind::Texture)]
        posters: Vec<String>,
        #[reflect(@AssetKind::Model)]
        handle: Option<String>,
        lock: Lock,
        locks: Vec<Lock>,
        bell: Bell,
        #[reflect(@AssetKind::Video)]
        shown: BTreeMap<String, String>,
        #[reflect(@AssetKind::Prefab)]
        pair: (String, u8),
        #[reflect(@DataOf("Item"))]
        key: String,
        #[reflect(@DataOf("Item"))]
        spares: Vec<String>,
    }

    #[derive(Reflect, Default)]
    struct Lock {
        #[reflect(@AssetKind::Sound)]
        click: String,
        code: String,
    }

    #[derive(Reflect, Default)]
    enum Bell {
        #[default]
        Silent,
        Rings {
            #[reflect(@AssetKind::Sound)]
            ring: String,
            name: String,
        },
    }

    /// Each text whose field says it's a file, with where it is: in a list, an
    /// `Option`, a struct, a list of structs, an enum variant, a map's values and a
    /// tuple, and a data asset's; not a text without a kind, nor a struct's text taking its outer field's.
    #[test]
    fn every_text_a_field_says_is_a_file_is_visited_and_can_be_changed() {
        let lock = |click: &str| Lock { click: click.into(), code: "Sounds/not.wav".into() };
        let mut hatch = Hatch {
            creak: "Sounds/creak.wav".into(),
            label: "Sounds/creak.wav".into(),
            posters: vec!["Textures/a.png".into(), "Textures/b.png".into()],
            handle: Some("Meshes/handle.glb".into()),
            lock: lock("Sounds/click.wav"),
            locks: vec![lock("Sounds/one.wav")],
            bell: Bell::Rings { ring: "Sounds/ring.wav".into(), name: "Sounds/not.wav".into() },
            shown: BTreeMap::from([("Sounds/not.wav".into(), "Videos/tv.mp4".into())]),
            pair: ("Prefabs/a.prefab.ron".into(), 1),
            key: "Items/Key.data.ron".into(),
            spares: vec!["Items/Spare.data.ron".into()],
        };
        let mut seen = Vec::new();
        for_each_asset_path(&mut hatch, |kind, at, path| {
            seen.push((kind, at.to_owned(), path.clone()));
            *path = path.replace('/', "\\");
        });
        let expected = [
            (AssetKind::Sound, "creak", "Sounds/creak.wav"),
            (AssetKind::Texture, "posters", "Textures/a.png"),
            (AssetKind::Texture, "posters", "Textures/b.png"),
            (AssetKind::Model, "handle", "Meshes/handle.glb"),
            (AssetKind::Sound, "lock.click", "Sounds/click.wav"),
            (AssetKind::Sound, "locks.click", "Sounds/one.wav"),
            (AssetKind::Sound, "bell.ring", "Sounds/ring.wav"),
            (AssetKind::Video, "shown", "Videos/tv.mp4"),
            (AssetKind::Prefab, "pair.0", "Prefabs/a.prefab.ron"),
            (AssetKind::Data, "key", "Items/Key.data.ron"),
            (AssetKind::Data, "spares", "Items/Spare.data.ron"),
        ];
        let expected: Vec<(AssetKind, String, String)> = expected.iter().map(|(kind, at, path)| (*kind, (*at).to_owned(), (*path).to_owned())).collect();
        assert_eq!(seen, expected);
        assert_eq!((hatch.creak.as_str(), hatch.label.as_str()), ("Sounds\\creak.wav", "Sounds/creak.wav"), "changed where it's a file");
        assert_eq!((hatch.lock.click.as_str(), hatch.lock.code.as_str()), ("Sounds\\click.wav", "Sounds/not.wav"));
        assert_eq!(hatch.posters, ["Textures\\a.png", "Textures\\b.png"]);
        assert!(matches!(&hatch.bell, Bell::Rings { ring, name } if ring == "Sounds\\ring.wav" && name == "Sounds/not.wav"));
        assert_eq!(hatch.shown.keys().next().map(String::as_str), Some("Sounds/not.wav"), "a map's keys aren't");
    }
}
