//! What Properties shows about a game component's field besides its value, said in its
//! code as Bevy's reflection says it: the field's `///` comment is its tooltip (Bevy's
//! `documentation` feature, on for every game built with the engine), and
//! `#[reflect(@...)]` attributes give its unit, its limits, the name shown, when it
//! can be edited and, for a text naming a file, the kind of asset it is.
//!
//! ```ignore
//! #[derive(Component, Reflect, Default)]
//! #[reflect(Component, Default)]
//! pub struct Hatch {
//!     /// Swings open while true.
//!     pub open: bool,
//!     /// How far it opens.
//!     #[reflect(@Unit::Degrees, @0.0..=180.0, @EditableWhen("open"))]
//!     pub angle: f32,
//!     #[reflect(@Unit::Metres, @0.0.., @ShownAs("Hinge Offset"))]
//!     pub hinge: f32,
//!     /// Heard as it opens.
//!     #[reflect(@AssetKind::Sound)]
//!     pub sound: String,
//! }
//! ```
//!
//! A text naming a data asset says its kind with `#[reflect(@DataOf("Item"))]`, and an
//! `Entity` field that takes only objects with one of the game's components says it
//! with `#[reflect(@OnlyWith("Swing"))]`.
//!
//! Limits are a range of numbers of any type: `@0.0..=180.0` (least and most),
//! `@0.0..` (only a least), `@..=1.0` (only a most). Unreal: a `UPROPERTY`'s `meta`
//! (`ToolTip` from its comment, `Units`, `ClampMin` / `ClampMax`, `DisplayName`,
//! `EditCondition` / `EditConditionHides`, a `TSoftObjectPtr`'s class, `AllowedClasses`); Unity:
//! `[Tooltip]`, `[Range]`, `[InspectorName]`.

use std::ops::{RangeFrom, RangeInclusive, RangeToInclusive};

use bevy::reflect::{attributes::CustomAttributes, Reflect};

use crate::actor::FieldInfo;

/// The unit of a number field, shown after its number in Properties (`4.5 m`);
/// other units of its kind can be typed in (`50 cm`). On a game component's field:
/// `#[reflect(@Unit::Metres)]`. Unreal: the `Units` metadata (`EUnit`). Values are as
/// they're stored: the engine's units are metres, degrees or radians, seconds,
/// kilograms.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Metres,
    Degrees,
    Radians,
    Seconds,
    Kilograms,
    MetresPerSecond,
    DegreesPerSecond,
    /// 0 to 100.
    Percent,
    Pixels,
}

impl Unit {
    /// As shown after a number: `m`, `°`, `rad`, `s`, `kg`, `m/s`, `°/s`, `%`,
    /// `px`.
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Metres => "m",
            Unit::Degrees => "°",
            Unit::Radians => "rad",
            Unit::Seconds => "s",
            Unit::Kilograms => "kg",
            Unit::MetresPerSecond => "m/s",
            Unit::DegreesPerSecond => "°/s",
            Unit::Percent => "%",
            Unit::Pixels => "px",
        }
    }
}

/// What kind of file of `assets/` a text field names: Properties then shows an
/// asset picker over the files of that kind, with their thumbnails, and the file is
/// found by Where It's Used and followed when it's moved or renamed. On a game
/// component's `String` field (or a list or `Option` of them):
/// `#[reflect(@AssetKind::Sound)]`, "" for none. Unreal: a
/// `TSoftObjectPtr<USoundBase>` (or `UTexture`, `UStaticMesh`...) property, or
/// an `FSoftObjectPath` with `AllowedClasses`.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    /// A sound file, or a folder of them (a random one plays each time).
    Sound,
    /// A picture.
    Texture,
    Video,
    /// A model's file (`.glb`, `.gltf`).
    Model,
    /// A screen effect: its shader (`.wgsl`) or a screen effect material, for
    /// `screen.add_effect`. Unreal: a
    /// `TSoftObjectPtr<UMaterialInterface>` used as a post-process material.
    Shader,
    /// A prefab (`.prefab.ron`), for `world.spawn_prefab`. Unreal: a
    /// `TSubclassOf<AActor>` (a Blueprint class) to spawn; Unity: a prefab field.
    Prefab,
    /// An Animation States file (`.states.ron`), for `animation.set_states`. Unreal: a
    /// `TSubclassOf<UAnimInstance>` (an Animation Blueprint) property.
    AnimationStates,
    /// A sequence (`.sequence.ron`, a cutscene), for `sequences.play`. Unreal: a
    /// `TSoftObjectPtr<ULevelSequence>` property.
    Sequence,
    /// A material (`.material.ron`), for `rendering.set_material`. Unreal: a
    /// `TSoftObjectPtr<UMaterialInterface>` property.
    Material,
    /// A level (`.level.ron`), for `world.load_level`. Unreal: a
    /// `TSoftObjectPtr<UWorld>` property.
    Level,
    /// A data asset (`.data.ron`). A field says which kind of data with [`DataOf`]
    /// instead, which makes it this kind; this alone takes none.
    Data,
}

/// The kind of data asset a game component's `String` field (or a list or `Option` of
/// them) names, by the kind's name as the game added it: `#[reflect(@DataOf("Item"))]`.
/// Properties then shows a picker of the data files of that kind, and the file is
/// found by Where It's Used and followed when it's moved or renamed, as an asset
/// field's ([`AssetKind`]). The value is the file's path in `assets/`, "" for none: a
/// system reads it with [`DataAssets::get`](crate::actor::DataAssets::get). Unreal: a
/// `TObjectPtr<UItemData>` property; Unity: a field of a `ScriptableObject` type.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataOf(pub &'static str);

/// Only objects that have the game's component of that name for an `Entity` field (an
/// `Option` or a list of them): `#[reflect(@OnlyWith("Swing"))]`. Properties' object
/// picker then lists only those. Unreal: `AllowedClasses`, or a `TObjectPtr<ADoor>`;
/// Bevy: a query's `With<Swing>`.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnlyWith(pub &'static str);


/// The name Properties shows for a game component's field instead of the one made
/// from its own (`hinge` is "Hinge"): `#[reflect(@ShownAs("Hinge Offset"))]`. Only what's
/// shown: the level still saves the field's own name. Unreal: `DisplayName`; Unity:
/// `[InspectorName]`.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShownAs(pub &'static str);

/// Another true / false field of the same struct that must be on for this one to be
/// edited in Properties, greyed out while it's off: `#[reflect(@EditableWhen("open"))]`,
/// or off with a `!` (`"!open"`). Unreal: `EditCondition`.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditableWhen(pub &'static str);

/// As [`EditableWhen`], but hidden rather than greyed out while the field it names
/// isn't as it says: `#[reflect(@ShownWhen("open"))]`. Unreal: `EditCondition` with
/// `EditConditionHides`.
#[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShownWhen(pub &'static str);

/// What a field of a game component's type says about itself, from its reflection:
/// `attributes` its `#[reflect(@...)]` ones and `docs` its `///` comment (Bevy's
/// `NamedField::custom_attributes` and `docs`, also an enum variant's fields'): the
/// tooltip, unit, limits, name shown, edit condition and asset kind Properties gives
/// it, as a class's field's. Unreal: `FProperty::GetMetaData`.
pub fn field_info(attributes: &CustomAttributes, docs: Option<&str>) -> FieldInfo {
    let mut info = FieldInfo { tooltip: docs.map(tooltip).unwrap_or_default(), ..FieldInfo::NONE };
    if let Some(ShownAs(name)) = attributes.get::<ShownAs>() {
        info.display_name = (*name).to_owned();
    }
    info.units = attributes.get::<Unit>().copied();
    info.asset = attributes.get::<AssetKind>().copied();
    (info.clamp_min, info.clamp_max) = limits(attributes);
    if let Some(ShownWhen(field)) = attributes.get::<ShownWhen>() {
        info.edit_condition = (*field).to_owned();
        info.edit_condition_hides = true;
    } else if let Some(EditableWhen(field)) = attributes.get::<EditableWhen>() {
        info.edit_condition = (*field).to_owned();
    }
    info
}

/// The least and most a field's range attribute gives (`@0.0..=1.0`, `@0..`, `@..=5`),
/// of whichever number type it's written in; `NaN` limits left out, and both where the
/// most is below the least.
fn limits(attributes: &CustomAttributes) -> (Option<f64>, Option<f64>) {
    let given = || -> (Option<f64>, Option<f64>) {
        macro_rules! of {
            ($($t:ty)*) => {$(
                if let Some(range) = attributes.get::<RangeInclusive<$t>>() {
                    return (Some(*range.start() as f64), Some(*range.end() as f64));
                }
                if let Some(range) = attributes.get::<RangeFrom<$t>>() {
                    return (Some(range.start as f64), None);
                }
                if let Some(range) = attributes.get::<RangeToInclusive<$t>>() {
                    return (None, Some(range.end as f64));
                }
            )*};
        }
        of!(f32 f64 i8 i16 i32 i64 isize u8 u16 u32 u64 usize);
        (None, None)
    };
    let (least, most) = given();
    let (least, most) = (least.filter(|n| !n.is_nan()), most.filter(|n| !n.is_nan()));
    match (least, most) {
        (Some(least), Some(most)) if most < least => (None, None),
        limits => limits,
    }
}

/// A field's `///` lines as one tooltip, as a class field's: each line trimmed, lines
/// joined with spaces, an empty line starting a new one.
fn tooltip(docs: &str) -> String {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in docs.split('\n').map(str::trim) {
        let line = line.strip_prefix('*').map_or(line, str::trim);
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
            continue;
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }
    paragraphs.join("\n")
}

#[cfg(test)]
mod tests {
    use bevy::reflect::{TypeInfo, Typed};

    use super::*;

    #[derive(Reflect, Default)]
    struct Hatch {
        /// Swings open
        /// while true.
        ///
        /// Set by game code.
        open: bool,
        #[reflect(@Unit::Degrees, @-180.0..=180.0, @EditableWhen("open"))]
        angle: f32,
        /// Where its hinge is.
        #[reflect(@Unit::Metres, @0.0_f32.., @ShownAs("Hinge Offset"), @ShownWhen("!open"))]
        hinge: f32,
        #[reflect(@..=10)]
        slats: i32,
        #[reflect(@5.0..=1.0)]
        backwards: f32,
        plain: u8,
        #[reflect(@AssetKind::Sound)]
        creak: String,
    }

    fn info_of(field: &str) -> FieldInfo {
        let TypeInfo::Struct(info) = Hatch::type_info() else { panic!("a struct") };
        let field = info.field(field).unwrap();
        field_info(field.custom_attributes(), field.docs())
    }

    /// The `///` comment is the tooltip (lines joined, an empty line a new one), the
    /// attributes the unit, limits, name shown and edit condition; a field saying
    /// nothing says nothing.
    #[test]
    fn a_fields_comment_and_attributes_are_its_info() {
        assert_eq!(info_of("open").tooltip, "Swings open while true.\nSet by game code.");
        let angle = info_of("angle");
        assert_eq!((angle.units, angle.clamp_min, angle.clamp_max), (Some(Unit::Degrees), Some(-180.0), Some(180.0)));
        assert_eq!((angle.edit_condition.as_str(), angle.edit_condition_hides, angle.tooltip.as_str()), ("open", false, ""));
        let hinge = info_of("hinge");
        assert_eq!((hinge.units, hinge.clamp_min, hinge.clamp_max), (Some(Unit::Metres), Some(0.0), None));
        assert_eq!((hinge.display_name.as_str(), hinge.edit_condition.as_str(), hinge.edit_condition_hides), ("Hinge Offset", "!open", true));
        assert_eq!(hinge.tooltip, "Where its hinge is.");
        let slats = info_of("slats");
        assert_eq!((slats.clamp_min, slats.clamp_max), (None, Some(10.0)));
        let backwards = info_of("backwards");
        assert_eq!((backwards.clamp_min, backwards.clamp_max), (None, None), "a most below the least: none");
        assert_eq!(info_of("plain"), FieldInfo::NONE);
        assert_eq!(info_of("creak"), FieldInfo { asset: Some(AssetKind::Sound), ..FieldInfo::NONE }, "a file of a kind");
    }
}
