//! What Details shows about a class's field besides its value, as Unreal's
//! `UPROPERTY(meta = (...))` specifiers: a tooltip (`ToolTip`), the unit of a
//! number (`Units`), the least and most it may be set to (`ClampMin`,
//! `ClampMax`), another field that must be on for it to be edited
//! (`EditCondition`, greyed out or hidden with `EditConditionHides`), the name
//! shown instead of the one made from the field's (`DisplayName`) and, for a
//! text naming a file, the kind of asset it is (a `TSoftObjectPtr<USoundBase>`,
//! or an `FSoftObjectPath` with `AllowedClasses`).
//!
//! Rust: [`Actor::fields`](super::Actor::fields) with [`Fields`]; C++: what
//! `f.add(...)` gives in a class's `fields` (`nos::FieldInfo`, `NosField`).

use std::collections::BTreeMap;

use bevy::log::warn;
use ron::Value;

use super::{FieldKind, FieldList};

/// The unit of a number field, shown after its number in Details (`4.5 m`);
/// other units of its kind can be typed in (`50 cm`). Unreal: the `Units`
/// metadata (`EUnit`). Values are as they're stored: the engine's units are
/// metres, degrees or radians, seconds, kilograms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Every unit, in the order of their C numbers (`NOS_UNIT_METRES` is 1).
    pub const ALL: [Unit; 9] = [
        Unit::Metres,
        Unit::Degrees,
        Unit::Radians,
        Unit::Seconds,
        Unit::Kilograms,
        Unit::MetresPerSecond,
        Unit::DegreesPerSecond,
        Unit::Percent,
        Unit::Pixels,
    ];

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

    /// The unit of a C number (`NOS_UNIT_*`); none for 0 (`NOS_UNIT_NONE`) or
    /// a number it doesn't know.
    pub(crate) fn from_c(number: u32) -> Option<Unit> {
        Self::ALL.get((number as usize).checked_sub(1)?).copied()
    }
}

/// What kind of file of `assets/` a text field names: Details then shows an
/// asset picker over the files of that kind, with their thumbnails. Unreal: a
/// `TSoftObjectPtr<USoundBase>` (or `UTexture`, `UStaticMesh`...) property, or
/// an `FSoftObjectPath` with `AllowedClasses`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// A particle system (`.particles.ron`), for `particles.spawn_at`. Unreal: a
    /// `TObjectPtr<UNiagaraSystem>` property.
    ParticleSystem,
    /// A data table (`.table.ron`), for `tables.row`. Unreal: a
    /// `TObjectPtr<UDataTable>` property.
    DataTable,
    /// A curve (`.curve.ron`), for `curves.value`. Unreal: a `TObjectPtr<UCurveFloat>`
    /// (or `UCurveLinearColor`, `UCurveVector`) property.
    Curve,
}

impl AssetKind {
    /// Every kind, in the order of their C numbers (`NOS_ASSET_SOUND` is 1).
    pub const ALL: [AssetKind; 13] = [
        AssetKind::Sound,
        AssetKind::Texture,
        AssetKind::Video,
        AssetKind::Model,
        AssetKind::Shader,
        AssetKind::Prefab,
        AssetKind::AnimationStates,
        AssetKind::Sequence,
        AssetKind::Material,
        AssetKind::Level,
        AssetKind::ParticleSystem,
        AssetKind::DataTable,
        AssetKind::Curve,
    ];

    pub(crate) fn from_c(number: u32) -> Option<AssetKind> {
        Self::ALL.get((number as usize).checked_sub(1)?).copied()
    }
}

/// What Details shows about one field of a class besides its value, set in the
/// class's `fields` (Rust: [`Fields::field`], C++: `f.add(...)`). Unreal: the
/// field's `UPROPERTY` metadata. Each setter gives the info back, so they
/// chain: `f.field("range").units(Unit::Metres).clamp_min(0.0)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldInfo {
    /// Shown when the mouse is over the field's name ("" for none). Unreal:
    /// `ToolTip`. Where the class doesn't say one, the `///` comment above the
    /// field gives it (Rust: `#[derive(ClassFields)]`; C++: the header tool),
    /// as Unreal's header tool does.
    pub tooltip: String,
    /// Shown instead of the name made from the field's (`signed_by` is shown
    /// "Signed By": [`display_name`]); "" for that one. Only what Details
    /// shows: the level still saves the field's own name. Unreal: `DisplayName`.
    pub display_name: String,
    /// Shown after a number, or each number of an array. Unreal: `Units`.
    pub units: Option<Unit>,
    /// The least and most a number (or each of an array's) can be set to in
    /// Details: what's dragged or typed stops there. Game code and the level
    /// file may still hold others. Unreal: `ClampMin`, `ClampMax`.
    pub clamp_min: Option<f64>,
    pub clamp_max: Option<f64>,
    /// Another field of the class, true or false, that must be on for this one
    /// to be edited (`"third_person"`), or off with a `!` (`"!third_person"`);
    /// "" for none. Unreal: `EditCondition`.
    pub edit_condition: String,
    /// While the edit condition isn't met, hidden rather than greyed out.
    /// Unreal: `EditConditionHides`.
    pub edit_condition_hides: bool,
    /// For a text (or an array of texts) naming a file of `assets/`: its kind,
    /// so Details shows an asset picker. Unreal: `TSoftObjectPtr<USoundBase>`.
    pub asset: Option<AssetKind>,
}

impl FieldInfo {
    /// Nothing said about the field.
    pub const NONE: FieldInfo = FieldInfo {
        tooltip: String::new(),
        display_name: String::new(),
        units: None,
        clamp_min: None,
        clamp_max: None,
        edit_condition: String::new(),
        edit_condition_hides: false,
        asset: None,
    };

    /// Shown when the mouse is over the field's name. Unreal: `ToolTip`.
    pub fn tooltip(&mut self, text: &str) -> &mut Self {
        self.tooltip = text.to_owned();
        self
    }

    /// Shown in Details instead of the name made from the field's. Unreal:
    /// `DisplayName`.
    pub fn display_name(&mut self, text: &str) -> &mut Self {
        self.display_name = text.to_owned();
        self
    }

    /// Shown after its number. Unreal: `Units`.
    pub fn units(&mut self, unit: Unit) -> &mut Self {
        self.units = Some(unit);
        self
    }

    /// The least it can be set to in Details. Unreal: `ClampMin`.
    pub fn clamp_min(&mut self, least: f64) -> &mut Self {
        self.clamp_min = Some(least);
        self
    }

    /// The most it can be set to in Details. Unreal: `ClampMax`.
    pub fn clamp_max(&mut self, most: f64) -> &mut Self {
        self.clamp_max = Some(most);
        self
    }

    /// Greyed out in Details unless the class's true / false field `field` is
    /// on (`"!field"`: off). Unreal: `EditCondition`.
    pub fn edit_condition(&mut self, field: &str) -> &mut Self {
        self.edit_condition = field.to_owned();
        self
    }

    /// Hidden, not greyed out, while its edit condition isn't met. Unreal:
    /// `EditConditionHides`.
    pub fn edit_condition_hides(&mut self) -> &mut Self {
        self.edit_condition_hides = true;
        self
    }

    /// Names a file of `assets/` of this kind: Details shows an asset picker.
    /// Unreal: a `TSoftObjectPtr<USoundBase>` field.
    pub fn asset(&mut self, kind: AssetKind) -> &mut Self {
        self.asset = Some(kind);
        self
    }

    /// The edit condition as the field it names and whether that field must be
    /// on; none if there's no condition.
    pub fn condition(&self) -> Option<(&str, bool)> {
        let condition = self.edit_condition.trim();
        match condition.strip_prefix('!') {
            _ if condition.is_empty() => None,
            Some(field) => Some((field.trim(), false)),
            None => Some((condition, true)),
        }
    }

    /// The range a number of the field can be set to in Details. Always a
    /// range `f64::clamp` takes: a limit that isn't a number counts as none, and
    /// a most below the least as the least (a class's check warns about both).
    pub fn range(&self) -> std::ops::RangeInclusive<f64> {
        let least = self.clamp_min.filter(|n| !n.is_nan()).unwrap_or(f64::NEG_INFINITY);
        let most = self.clamp_max.filter(|n| !n.is_nan()).unwrap_or(f64::INFINITY);
        least..=most.max(least)
    }
}

/// The name Details shows for a field called `name` (as saved), as Unreal
/// shows a property's: words split at `_` and where a small letter is followed
/// by a capital or a letter by a digit, each word starting with a capital
/// (`signed_by` and `SignedBy` are "Signed By", `max_hp` "Max Hp",
/// `texture2d` "Texture 2d"); for a true / false field, a leading `b` before a
/// capital is left out (`bLocked` is "Locked"). Unreal:
/// `FName::NameToDisplayString`. A class can say another one with
/// [`FieldInfo::display_name`]. For the editor, not game code.
pub fn display_name(name: &str, is_bool: bool) -> String {
    let chars: Vec<char> = name.chars().collect();
    let skip = usize::from(is_bool && chars.len() > 1 && chars[0] == 'b' && chars[1].is_uppercase());
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate().skip(skip) {
        if c == '_' || c.is_whitespace() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        let before = (i > skip).then(|| chars[i - 1]);
        let splits = match before {
            Some(b) => (b.is_lowercase() && c.is_uppercase()) || (b.is_alphabetic() && c.is_ascii_digit()),
            None => false,
        };
        if splits && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        word.push(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    let capital = |word: String| {
        let mut chars = word.chars();
        chars.next().map_or(String::new(), |first| first.to_uppercase().chain(chars).collect())
    };
    let shown: Vec<String> = words.into_iter().map(capital).collect();
    if shown.is_empty() {
        name.to_owned()
    } else {
        shown.join(" ")
    }
}

/// What a Rust class says about its fields, in [`Actor::fields`](super::Actor::fields).
/// Unreal: the `meta` of each `UPROPERTY`. C++: `nos::Fields<T>`, whose `add`
/// gives the same settings.
#[derive(Default)]
pub struct Fields {
    pub(crate) list: BTreeMap<String, FieldInfo>,
}

impl Fields {
    /// The settings of the field called `name` (as saved: the struct's field
    /// name), to say more about it.
    pub fn field(&mut self, name: &str) -> &mut FieldInfo {
        self.list.entry(name.to_owned()).or_default()
    }
}

/// Warns about what a class's field settings can't mean, and leaves out
/// settings of fields it doesn't have: a unit or limits on something that isn't
/// a number, an asset kind on something that isn't a text, an edit condition
/// that isn't another true / false field of the class.
pub(crate) fn check(class: &str, list: &mut FieldList) {
    let FieldList { defaults, arrays, objects, data, calls, rows, info } = list;
    let kind_of = |name: &str| -> Option<FieldKind> {
        if objects.contains_key(name) {
            return Some(FieldKind::Object);
        }
        if data.contains_key(name) {
            return Some(FieldKind::Data);
        }
        if calls.contains(name) {
            return Some(FieldKind::EventCall);
        }
        if rows.contains_key(name) {
            return Some(FieldKind::Row);
        }
        if let Some(kind) = arrays.get(name) {
            return Some(*kind);
        }
        match &defaults.iter().find(|(n, _)| n == name)?.1 {
            Value::Number(ron::Number::Integer(_)) => Some(FieldKind::Int),
            Value::Number(_) => Some(FieldKind::Float),
            Value::Bool(_) => Some(FieldKind::Bool),
            Value::String(_) => Some(FieldKind::Text),
            _ => None,
        }
    };
    info.retain(|name, field| {
        let Some(kind) = defaults.iter().any(|(n, _)| n == name).then(|| kind_of(name)) else {
            warn!("Class {class}: field settings for \"{name}\", which isn't one of its fields");
            return false;
        };
        let number = matches!(kind, Some(FieldKind::Float | FieldKind::Int));
        if !number && (field.units.is_some() || field.clamp_min.is_some() || field.clamp_max.is_some()) {
            warn!("Class {class}: \"{name}\" isn't a number, so it has no unit or limits");
        }
        // Limits that can't be: left out.
        for (limit, which) in [(&mut field.clamp_min, "least"), (&mut field.clamp_max, "most")] {
            if limit.is_some_and(f64::is_nan) {
                warn!("Class {class}: the {which} of \"{name}\" isn't a number; left out");
                *limit = None;
            }
        }
        if let (Some(least), Some(most)) = (field.clamp_min, field.clamp_max) {
            if most < least {
                warn!("Class {class}: the most of \"{name}\" ({most}) is below its least ({least}); both left out");
                (field.clamp_min, field.clamp_max) = (None, None);
            }
        }
        if kind != Some(FieldKind::Text) && field.asset.is_some() {
            warn!("Class {class}: \"{name}\" isn't a text, so it names no asset");
        }
        if let Some((other, _)) = field.condition() {
            let is_bool = kind_of(other) == Some(FieldKind::Bool) && !arrays.contains_key(other);
            if !is_bool {
                warn!("Class {class}: the edit condition of \"{name}\", \"{other}\", isn't one of its true / false fields");
            }
        }
        true
    });
}

/// Whether a field's edit condition is met by the fields `values` (falling back
/// on `defaults`); true where there's none, or where it names no true / false
/// field.
pub(crate) fn condition_met(info: &FieldInfo, values: &BTreeMap<String, Value>, defaults: &[(String, Value)]) -> bool {
    let Some((field, on)) = info.condition() else { return true };
    let value = values.get(field).or_else(|| defaults.iter().find(|(n, _)| n == field).map(|(_, v)| v));
    match value {
        Some(Value::Bool(value)) => *value == on,
        _ => true,
    }
}
