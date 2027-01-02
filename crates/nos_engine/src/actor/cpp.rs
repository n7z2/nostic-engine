//! Actor classes written in C++. Guide: `docs/manual/Cpp.md`.
//!
//! The engine stays Rust; a game's classes can be C++. They're described to the
//! engine by a table of plain C functions ([`NosClass`]), made for you by the
//! header `include/nos/actor.hpp`, and they call the engine back through another
//! table ([`NosApi`]) that comes with every call. Nothing crosses the border but
//! numbers, flat structs and text, so the same works for a C++ DLL later.
//!
//! The C side of every struct here is in `include/nos/engine.h`: change both
//! together, and raise [`NOS_API_VERSION`] when anything the engine and a game's
//! library share changes: [`NosApi`], [`NosClass`], and every struct and enum
//! number that crosses the border. A game's library is built apart and may be
//! older than the engine; the version is all that tells them apart
//! (`tests/cpp_parity.rs` pins `engine.h` to it).

use std::{
    ffi::{c_char, c_void, CStr, CString},
    sync::Arc,
};

use bevy::{ecs::entity_disabling::Disabled, prelude::*};
use ron::{value::Number, Value};

pub use super::cpp_game::{
    cpp_game_file, load_cpp_game_library, project_cpp_files, CppBuild, CppGameError, CppGameFailure, CppGameLibraries,
    CppGameLibrary, ProjectCppPlugin, BINARIES_DIR, CPP_GAME_SETTLE, NOS_GAME_BUILD_DEBUG, NOS_GAME_BUILD_RELEASE,
};
pub use super::hot_reload::{reload_cpp_game, CppHotReload, CppHotReloadReport, CppReloadOutcome};
use super::{
    end_actor_with, group, run_actor, ActorClass, ActorContext, ActorData, ActorRegistry, AssetKind, AttachRule, AttachRules, Begun, Call,
    routines::StepKind, Driver, FieldInfo, LogLevel, PlaySet, RoutineHandle, StopSet, TimerHandle, Unit,
};
use crate::{
    character::{Character, Pawn},
    input_actions::InputKey,
    level::{LevelObjectData, ObjectKind},
    material::MaterialQuality,
    nav::MoveResult,
    player::InputMode,
    render::{
        draw_mode::{DrawMode, ShowFlag},
        picture::{EffectQuality, PictureSetting},
    },
    settings::WindowMode,
    sound::{Attenuation, FalloffCurve, SoundPlace, SoundShape, SoundSource},
    collision::{CollisionFilter, CollisionResponse},
    volume::CollisionVolume,
    widget::{element::Listen, Align, Anchor, Ease, WidgetSays, WidgetType, WidgetValue},
    EngineMode,
};

/// Raised when anything the engine and a game's library share changes
/// ([`NosApi`], [`NosClass`], every struct and enum number in `engine.h`);
/// `engine.h` has the same number, and a library built with another is refused.
pub const NOS_API_VERSION: u32 = 92;

// --- What crosses the border (mirrored in engine.h) ---

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NosVec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NosQuat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

/// Four numbers, such as a screen effect's vector or colour setting.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NosVec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl From<Vec4> for NosVec4 {
    fn from(v: Vec4) -> Self {
        Self { x: v.x, y: v.y, z: v.z, w: v.w }
    }
}

impl From<NosVec4> for Vec4 {
    fn from(v: NosVec4) -> Self {
        Vec4::new(v.x, v.y, v.z, v.w)
    }
}

/// A colour: red, green, blue and alpha, 0 to 1, as a colour picker shows them (sRGB).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NosColour {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl From<NosColour> for Color {
    fn from(c: NosColour) -> Self {
        Color::srgba(c.r, c.g, c.b, c.a)
    }
}

impl From<Color> for NosColour {
    fn from(c: Color) -> Self {
        let c = c.to_srgba();
        NosColour { r: c.red, g: c.green, b: c.blue, a: c.alpha }
    }
}

/// A size in pixels, such as a screen resolution.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NosUVec2 {
    pub x: u32,
    pub y: u32,
}

impl From<UVec2> for NosUVec2 {
    fn from(v: UVec2) -> Self {
        Self { x: v.x, y: v.y }
    }
}

impl From<NosUVec2> for UVec2 {
    fn from(v: NosUVec2) -> Self {
        UVec2::new(v.x, v.y)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NosTransform {
    pub translation: NosVec3,
    pub rotation: NosQuat,
    pub scale: NosVec3,
}

impl From<Vec3> for NosVec3 {
    fn from(v: Vec3) -> Self {
        Self { x: v.x, y: v.y, z: v.z }
    }
}

impl From<NosVec3> for Vec3 {
    fn from(v: NosVec3) -> Self {
        Vec3::new(v.x, v.y, v.z)
    }
}

impl From<Quat> for NosQuat {
    fn from(q: Quat) -> Self {
        NosQuat { x: q.x, y: q.y, z: q.z, w: q.w }
    }
}

impl From<Transform> for NosTransform {
    fn from(t: Transform) -> Self {
        Self {
            translation: t.translation.into(),
            rotation: t.rotation.into(),
            scale: t.scale.into(),
        }
    }
}

impl From<NosTransform> for Transform {
    fn from(t: NosTransform) -> Self {
        let q = t.rotation;
        Transform {
            translation: t.translation.into(),
            rotation: Quat::from_xyzw(q.x, q.y, q.z, q.w).normalize(),
            scale: t.scale.into(),
        }
    }
}

/// What a ray hit ([`super::Hit`] without its tags; ask `tags.has`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NosHit {
    /// The level object's root.
    pub object: u64,
    pub point: NosVec3,
    pub normal: NosVec3,
    pub distance: f32,
    /// The physics material of what it hit, by its number for this play
    /// ([`crate::physics::material::PhysicsMaterials`]): its path and surface type from
    /// `physics_material_path` and `physics_material_surface`; 0 for none.
    pub physics_material: u32,
}

/// A noise a class heard ([`super::Noise`]), for its `on_noise_heard`; the tag lives
/// through the call.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosNoise {
    pub at: NosVec3,
    pub loudness: f32,
    /// Who made it; it may be gone.
    pub maker: u64,
    pub tag: *const c_char,
}

/// A line of subtitles ([`super::Subtitle`]), for `on_subtitle`; the text lives
/// through the call.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosSubtitle {
    pub text: *const c_char,
    pub seconds: f32,
    /// The voice saying it; 0 for a sequence's own line.
    pub voice: u64,
    /// The object the voice is on; 0 for none.
    pub speaker: u64,
}

/// Something sensed or lost ([`super::Stimulus`]), for `on_perception_changed` and
/// `perception_stimulus_of`; `sense` a [`super::Sense`] as a number; the tag lives
/// through the call (null from `perception_stimulus_of`, which writes it apart).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosStimulus {
    pub what: u64,
    pub sense: u32,
    pub sensed: bool,
    pub at: NosVec3,
    pub strength: f32,
    pub age: f32,
    pub tag: *const c_char,
}

impl NosStimulus {
    fn of(stimulus: &super::Stimulus, tag: *const c_char) -> Self {
        Self {
            what: stimulus.what.to_bits(),
            sense: stimulus.sense as u32,
            sensed: stimulus.sensed,
            at: stimulus.at.into(),
            strength: stimulus.strength,
            age: stimulus.age,
            tag,
        }
    }
}

/// How an object sees ([`super::SightSense`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NosSightSense {
    pub distance: f32,
    pub lose_distance: f32,
    pub angle: f32,
    pub line_of_sight: bool,
    pub needs_light: f32,
    pub dark_distance: f32,
}

impl From<super::SightSense> for NosSightSense {
    fn from(s: super::SightSense) -> Self {
        Self { distance: s.distance, lose_distance: s.lose_distance, angle: s.angle, line_of_sight: s.line_of_sight, needs_light: s.needs_light, dark_distance: s.dark_distance }
    }
}

impl From<NosSightSense> for super::SightSense {
    fn from(s: NosSightSense) -> Self {
        Self { distance: s.distance, lose_distance: s.lose_distance, angle: s.angle, line_of_sight: s.line_of_sight, needs_light: s.needs_light, dark_distance: s.dark_distance }
    }
}

/// How an object hears, for perception ([`super::HearingSense`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NosHearingSense {
    pub range: f32,
    pub through_walls: f32,
    pub remember_for: f32,
}

impl From<super::HearingSense> for NosHearingSense {
    fn from(h: super::HearingSense) -> Self {
        Self { range: h.range, through_walls: h.through_walls, remember_for: h.remember_for }
    }
}

impl From<NosHearingSense> for super::HearingSense {
    fn from(h: NosHearingSense) -> Self {
        Self { range: h.range, through_walls: h.through_walls, remember_for: h.remember_for }
    }
}

impl From<&super::Hit> for NosHit {
    fn from(hit: &super::Hit) -> Self {
        Self {
            object: hit.object.to_bits(),
            point: hit.point.into(),
            normal: hit.normal.into(),
            distance: hit.distance,
            physics_material: hit.physics_material_number,
        }
    }
}

/// A box lined up with the world's axes ([`super::Bounds`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NosBounds {
    pub center: NosVec3,
    pub half_size: NosVec3,
}

/// `NosAttachRules`: [`AttachRule`] as a number.
pub const NOS_ATTACH_SNAP: u32 = 0;
pub const NOS_ATTACH_KEEP: u32 = 1;

/// How `transform_attach_to` puts an object onto another ([`AttachRules`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NosAttachRules {
    pub location: u32,
    pub rotation: u32,
    pub scale: u32,
}

impl From<NosAttachRules> for AttachRules {
    fn from(rules: NosAttachRules) -> Self {
        let rule = |index| {
            AttachRule::from_index(index).unwrap_or_else(|| {
                warn!("transform.attach_to: no attach rule {index}; NOS_ATTACH_SNAP instead");
                AttachRule::Snap
            })
        };
        Self { location: rule(rules.location), rotation: rule(rules.rotation), scale: rule(rules.scale) }
    }
}

/// [`CollisionResponse`] as a number (`CollisionResponse::index`).
pub const NOS_RESPONSE_IGNORE: u32 = 0;
pub const NOS_RESPONSE_OVERLAP: u32 = 1;
pub const NOS_RESPONSE_BLOCK: u32 = 2;

/// `NosVolume::shape`: [`VolumeShape`] as a number.
pub const NOS_VOLUME_BOX: u32 = 0;
pub const NOS_VOLUME_SPHERE: u32 = 1;
pub const NOS_VOLUME_CAPSULE: u32 = 2;

/// A collision volume ([`CollisionVolume`]) as it crosses: `half_size` for a
/// box, `radius` for a sphere, `radius` and `half_height` for a capsule.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosVolume {
    pub shape: u32,
    pub half_size: NosVec3,
    pub radius: f32,
    pub half_height: f32,
    pub offset: NosVec3,
    /// A collision filter's name; null or "" for Overlap All Movable.
    pub filter: *const c_char,
    /// May be null for none.
    pub only_tag: *const c_char,
}

impl NosVolume {
    /// Nothing for a shape it doesn't know.
    fn volume(&self) -> Option<CollisionVolume> {
        let volume = match self.shape {
            NOS_VOLUME_BOX => CollisionVolume::cuboid(self.half_size.into()),
            NOS_VOLUME_SPHERE => CollisionVolume::sphere(self.radius),
            NOS_VOLUME_CAPSULE => CollisionVolume::capsule(self.radius, self.half_height),
            _ => return None,
        };
        let only_tag = text(self.only_tag).trim().to_owned();
        let filter = match text(self.filter).trim() {
            "" => CollisionFilter::OVERLAP_ALL_MOVABLE.to_owned(),
            name => name.to_owned(),
        };
        Some(CollisionVolume { filter, only_tag, ..volume.at(self.offset.into()) })
    }
}

/// `NosAttenuation::shape`: [`SoundShape`] as a number.
pub const NOS_SOUND_SPHERE: u32 = 0;
pub const NOS_SOUND_BOX: u32 = 1;
/// `NosAttenuation::curve`: [`FalloffCurve`] as a number.
pub const NOS_FALLOFF_LINEAR: u32 = 0;
pub const NOS_FALLOFF_NATURAL: u32 = 1;
pub const NOS_FALLOFF_STEEP: u32 = 2;

/// How far a sound carries ([`Attenuation`]): `radius` for a sphere, `size`
/// for a box.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosAttenuation {
    pub shape: u32,
    pub radius: f32,
    pub size: NosVec3,
    pub falloff: f32,
    pub curve: u32,
    pub through_walls: f32,
}

impl NosAttenuation {
    /// Nothing for a shape or curve it doesn't know.
    fn attenuation(&self) -> Option<Attenuation> {
        let shape = match self.shape {
            NOS_SOUND_SPHERE => SoundShape::Sphere { radius: self.radius },
            NOS_SOUND_BOX => SoundShape::Box { size: Vec3::from(self.size).to_array() },
            _ => return None,
        };
        let curve = match self.curve {
            NOS_FALLOFF_LINEAR => FalloffCurve::Linear,
            NOS_FALLOFF_NATURAL => FalloffCurve::Natural,
            NOS_FALLOFF_STEEP => FalloffCurve::Steep,
            _ => return None,
        };
        Some(Attenuation { shape, falloff: self.falloff, curve, through_walls: self.through_walls })
    }
}

/// A sound and how it plays ([`SoundSource`], without `auto_play`, which is
/// for sounds placed in a level). `group` may be null for the project's
/// default group; without `has_attenuation` it's equally loud everywhere.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosSoundSource {
    pub sound: *const c_char,
    pub volume: f32,
    pub pitch: f32,
    pub vary_volume: f32,
    pub vary_pitch: f32,
    pub looping: bool,
    pub pause_min: f32,
    pub pause_max: f32,
    pub fade: f32,
    pub group: *const c_char,
    pub has_attenuation: bool,
    pub attenuation: NosAttenuation,
}

impl NosSoundSource {
    /// Nothing for an attenuation it doesn't know.
    fn source(&self) -> Option<SoundSource> {
        let attenuation = match self.has_attenuation {
            true => Some(self.attenuation.attenuation()?),
            false => None,
        };
        Some(SoundSource {
            sound: text(self.sound).to_owned(),
            volume: self.volume,
            pitch: self.pitch,
            vary_volume: self.vary_volume,
            vary_pitch: self.vary_pitch,
            looping: self.looping,
            pause: [self.pause_min, self.pause_max],
            fade: self.fade,
            group: text(self.group).to_owned(),
            attenuation,
            ..default()
        })
    }
}

/// `NosSoundPlace::kind`: [`SoundPlace`] as a number.
pub const NOS_SOUND_EVERYWHERE: u32 = 0;
pub const NOS_SOUND_AT: u32 = 1;
pub const NOS_SOUND_ON: u32 = 2;

/// Where a sound comes from ([`SoundPlace`]): `at` for `NOS_SOUND_AT`, `on`
/// for `NOS_SOUND_ON`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosSoundPlace {
    pub kind: u32,
    pub at: NosVec3,
    pub on: u64,
}

impl NosSoundPlace {
    /// Nothing for a kind it doesn't know or an object that isn't there.
    fn place(&self) -> Option<SoundPlace> {
        match self.kind {
            NOS_SOUND_EVERYWHERE => Some(SoundPlace::Everywhere),
            NOS_SOUND_AT => Some(SoundPlace::At(self.at.into())),
            NOS_SOUND_ON => entity(self.on).map(SoundPlace::On),
            _ => None,
        }
    }
}

/// What a routine's step does (`NosRoutineStep::kind`): waits `seconds`; calls
/// the class's `on_routine_step`; asks it once a frame until it gives true;
/// waits for the event `event`.
pub const NOS_ROUTINE_WAIT: u32 = 0;
pub const NOS_ROUTINE_CALL: u32 = 1;
pub const NOS_ROUTINE_WAIT_UNTIL: u32 = 2;
pub const NOS_ROUTINE_WAIT_FOR_EVENT: u32 = 3;

/// One step of a routine for `routines_start`: `kind` is a `NOS_ROUTINE_*`,
/// `seconds` for a wait, `event` for a wait for an event (else unused).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosRoutineStep {
    pub kind: u32,
    pub seconds: f32,
    pub event: *const c_char,
}

impl NosRoutineStep {
    fn kind(&self) -> Option<StepKind> {
        Some(match self.kind {
            NOS_ROUTINE_WAIT => StepKind::Wait(if self.seconds.is_nan() { 0.0 } else { self.seconds.max(0.0) }),
            NOS_ROUTINE_CALL => StepKind::Call,
            NOS_ROUTINE_WAIT_UNTIL => StepKind::WaitUntil,
            NOS_ROUTINE_WAIT_FOR_EVENT => StepKind::WaitForEvent(text(self.event).to_owned()),
            _ => return None,
        })
    }
}

/// A field's value as written in code (`2.5`, `true`, `"text"`), for
/// [`ActorData::set`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosFieldText {
    pub name: *const c_char,
    pub value: *const c_char,
}

/// An object for `world_spawn` ([`LevelObjectData`] of an Empty): its name,
/// where, its tags, and its class (null or "" for none) with the fields that
/// differ from the class's.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NosLevelObjectData {
    pub name: *const c_char,
    pub transform: NosTransform,
    pub tags: *const *const c_char,
    pub tag_count: u32,
    pub class_name: *const c_char,
    pub fields: *const NosFieldText,
    pub field_count: u32,
}

impl NosLevelObjectData {
    /// The object to spawn; what's wrong with a field is said in the actor's
    /// log and the field left out.
    fn data(&self, ctx: &mut ActorContext) -> LevelObjectData {
        let name = text(self.name);
        let mut data = LevelObjectData::new(name, self.transform.into(), ObjectKind::Empty);
        data.tags = slice(self.tags, self.tag_count).iter().map(|tag| text(*tag).to_owned()).collect();
        let class = text(self.class_name).trim();
        if !class.is_empty() {
            let mut actor = ActorData::new(class);
            for field in slice(self.fields, self.field_count) {
                let (field, value) = (text(field.name), text(field.value));
                if let Err(error) = actor.set(field, value) {
                    ctx.log().warning(&format!("world.spawn: {name}'s {field} can't be {value}: {error}"));
                }
            }
            data.actor = Some(actor);
        }
        data
    }
}

/// `count` things from C++ at `at`, or none if it's null.
fn slice<'a, T>(at: *const T, count: u32) -> &'a [T] {
    if at.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: C++ gives `count` of them at `at`, alive through the call.
    unsafe { std::slice::from_raw_parts(at, count as usize) }
}

impl From<NosQuat> for Quat {
    fn from(q: NosQuat) -> Self {
        Quat::from_xyzw(q.x, q.y, q.z, q.w).normalize()
    }
}

/// `NosField::kind`.
pub const NOS_FLOAT: u32 = 0;
pub const NOS_INT: u32 = 1;
pub const NOS_BOOL: u32 = 2;
pub const NOS_TEXT: u32 = 3;
/// Another object of the level, a `nos::Entity`. Unreal: a `TObjectPtr<AActor>`
/// property.
pub const NOS_OBJECT: u32 = 4;
/// A data asset of a kind the game declares, a `nos::DataRef<T>`. Unreal: a
/// `TObjectPtr<UItemData>` property.
pub const NOS_DATA_REF: u32 = 5;
/// Another object of the level and one of its events, a `nos::EventCall`: in a
/// `NosValue`, `entity` and the event in `text`. Unity: a `UnityEvent`'s
/// persistent call.
pub const NOS_EVENT_CALL: u32 = 6;
/// A data table and one of its rows, a `nos::RowRef<T>`: in a `NosValue`, the
/// table's path in `text` and the row's name in `row`. Unreal: an
/// `FDataTableRowHandle` property.
pub const NOS_ROW_REF: u32 = 7;
/// Added to one of the kinds above, an array of it: `NOS_ARRAY | NOS_FLOAT` is a
/// `std::vector<float>`. Unreal: a `TArray<T>` property.
pub const NOS_ARRAY: u32 = 16;

/// `NosField::units`: none, or a [`Unit`] (`NOS_UNIT_METRES` is 1, in the
/// order of [`Unit::ALL`]).
pub const NOS_UNIT_NONE: u32 = 0;
/// `NosField::asset`: none, or an [`AssetKind`] (`NOS_ASSET_SOUND` is 1, in the
/// order of [`AssetKind::ALL`]).
pub const NOS_ASSET_NONE: u32 = 0;
/// `NosField::flags`: `clamp_min` is set.
pub const NOS_FIELD_CLAMP_MIN: u32 = 1;
/// `clamp_max` is set.
pub const NOS_FIELD_CLAMP_MAX: u32 = 2;
/// Hidden, not greyed out, while its edit condition isn't met.
pub const NOS_FIELD_EDIT_CONDITION_HIDES: u32 = 4;

/// A field of a class that the editor shows and levels save, and what Details
/// shows about it besides its value (Unreal: the `UPROPERTY`'s `meta`).
#[repr(C)]
pub struct NosField {
    pub name: *const c_char,
    pub kind: u32,
    /// For `NOS_OBJECT` (or an array of it): the class the object must have,
    /// or null for any.
    pub object_class: *const c_char,
    /// For `NOS_DATA_REF` (or an array of it): where the table of the kind of data
    /// it takes is, set once the game has listed its classes; null there for a
    /// kind it didn't list (`NOS_DATA`). For `NOS_ROW_REF` the same for the kind of
    /// the table's rows, or null itself for rows of any kind (`nos::RowRef<>`).
    pub data_kind: *const *const NosClass,
    /// Shown when the mouse is over its name, or null. Unreal: `ToolTip`.
    pub tooltip: *const c_char,
    /// `NOS_UNIT_*`, for a number (or an array of them). Unreal: `Units`.
    pub units: u32,
    /// `NOS_ASSET_*`, for a text (or an array of them) naming a file of
    /// `assets/`. Unreal: a `TSoftObjectPtr<USoundBase>`.
    pub asset: u32,
    /// `NOS_FIELD_CLAMP_MIN`, `NOS_FIELD_CLAMP_MAX`,
    /// `NOS_FIELD_EDIT_CONDITION_HIDES`, together.
    pub flags: u32,
    /// The least and most Details sets it to, where `flags` says so. Unreal:
    /// `ClampMin`, `ClampMax`.
    pub clamp_min: f64,
    pub clamp_max: f64,
    /// Another true / false field that must be on (`"!name"`: off) for this
    /// one to be edited, or null. Unreal: `EditCondition`.
    pub edit_condition: *const c_char,
    /// Shown in Details instead of the name made from `name` (`signed_by` is
    /// shown "Signed By"), or null. Unreal: `DisplayName`.
    pub display_name: *const c_char,
}

impl NosField {
    /// A field of `kind` called `name`, nothing else said about it.
    pub const fn new(name: *const c_char, kind: u32) -> NosField {
        NosField {
            name,
            kind,
            object_class: std::ptr::null(),
            data_kind: std::ptr::null(),
            tooltip: std::ptr::null(),
            units: NOS_UNIT_NONE,
            asset: NOS_ASSET_NONE,
            flags: 0,
            clamp_min: 0.0,
            clamp_max: 0.0,
            edit_condition: std::ptr::null(),
            display_name: std::ptr::null(),
        }
    }

    /// The kind of data it takes, for `NOS_DATA_REF`, if the game listed it.
    fn data_kind(&self) -> Option<&NosClass> {
        // SAFETY: a variable of the game's library, alive as this field is; what
        // it holds is null or the kind's table, of the same library.
        unsafe { self.data_kind.as_ref().and_then(|kind| kind.as_ref()) }
    }

    /// What Details shows about it besides its value.
    fn info(&self, class: &str) -> FieldInfo {
        let name = text(self.name);
        let units = Unit::from_c(self.units);
        if units.is_none() && self.units != NOS_UNIT_NONE {
            warn!("Class {class}: \"{name}\" has a unit the engine doesn't know ({})", self.units);
        }
        let asset = AssetKind::from_c(self.asset);
        if asset.is_none() && self.asset != NOS_ASSET_NONE {
            warn!("Class {class}: \"{name}\" names a kind of asset the engine doesn't know ({})", self.asset);
        }
        FieldInfo {
            tooltip: text(self.tooltip).to_owned(),
            display_name: text(self.display_name).to_owned(),
            units,
            clamp_min: (self.flags & NOS_FIELD_CLAMP_MIN != 0).then_some(self.clamp_min),
            clamp_max: (self.flags & NOS_FIELD_CLAMP_MAX != 0).then_some(self.clamp_max),
            edit_condition: text(self.edit_condition).to_owned(),
            edit_condition_hides: self.flags & NOS_FIELD_EDIT_CONDITION_HIDES != 0,
            asset,
        }
    }
}

/// A field's value: `number` for floats and ints, `boolean`, `text`, or for
/// `NOS_OBJECT` `entity` (0 for none; the engine also gives the object's name in
/// `text`), or for `NOS_DATA_REF` `text`, its path, and `data`, its values (null
/// for none; the engine gives them), or for `NOS_EVENT_CALL` `entity`, the object (0
/// for none), and `text`, the event, or for `NOS_ROW_REF` `text`, the table's path
/// (or name), and `row`, the row's name; for an array, its `count` elements at
/// `items`, each a value of the element's kind.
#[repr(C)]
pub struct NosValue {
    pub number: f64,
    pub boolean: bool,
    pub text: *const c_char,
    pub items: *const NosValue,
    pub count: u32,
    pub entity: u64,
    pub data: *const c_void,
    pub row: *const c_char,
}

impl NosValue {
    const NONE: NosValue = NosValue {
        number: 0.0,
        boolean: false,
        text: std::ptr::null(),
        items: std::ptr::null(),
        count: 0,
        entity: 0,
        data: std::ptr::null(),
        row: std::ptr::null(),
    };
}

/// Everything the engine needs to know about one C++ class, or one kind of data
/// (`data`: its events are never called).
#[repr(C)]
pub struct NosClass {
    pub name: *const c_char,
    pub fields: *const NosField,
    pub field_count: u32,
    /// False if `tick` does nothing, to save the call.
    pub ticks: bool,
    /// True if `tick` also runs while the game is paused (`world_set_paused`).
    pub ticks_when_paused: bool,
    /// True for a kind of data (`NOS_DATA`), not a class of objects.
    pub data: bool,
    /// What the class is built on: "Pawn", "Character", "Component" (it goes on an
    /// object's components), or null for a plain actor.
    pub base: *const c_char,
    pub create: extern "C" fn() -> *mut c_void,
    pub destroy: extern "C" fn(*mut c_void),
    pub get_field: extern "C" fn(*mut c_void, u32, *mut NosValue),
    pub set_field: extern "C" fn(*mut c_void, u32, *const NosValue),
    pub on_begin: extern "C" fn(*mut c_void, *mut NosContext),
    /// With the seconds since the last frame.
    pub on_tick: extern "C" fn(*mut c_void, *mut NosContext, f32),
    pub on_event: extern "C" fn(*mut c_void, *mut NosContext, *const c_char, u64),
    pub on_end: extern "C" fn(*mut c_void, *mut NosContext),
    /// How a move from `nav_move_to` ended: [`MoveEnd`] as a number.
    pub on_move_done: extern "C" fn(*mut c_void, *mut NosContext, u32),
    /// One of its timers ran out: the handle `timers_after` or `timers_every` gave.
    pub on_timer: extern "C" fn(*mut c_void, *mut NosContext, u64),
    /// Something came into its object's collision volume: that object.
    pub on_overlap_begin: extern "C" fn(*mut c_void, *mut NosContext, u64),
    /// Something left it.
    pub on_overlap_end: extern "C" fn(*mut c_void, *mut NosContext, u64),
    /// Something came into one of its object's volumes: which (a component, or the
    /// object for its own), and what.
    pub on_component_overlap_begin: extern "C" fn(*mut c_void, *mut NosContext, u64, u64),
    /// Something left one of them, or that component was removed.
    pub on_component_overlap_end: extern "C" fn(*mut c_void, *mut NosContext, u64, u64),
    /// A button it called `widgets_on_clicked` for was clicked: that button.
    pub on_clicked: extern "C" fn(*mut c_void, *mut NosContext, u64),
    /// The player changed a control it called `widgets_on_changed` for: the
    /// control, what (`NOS_CHANGED_*`: 0 ticked or unticked, with 1 or 0; 1 a
    /// value; 2 writing; 3 `NOS_COMMITTED_TEXT`, done with the text box), the
    /// number, the writing (empty for the first two), and for 3 how it was
    /// done with ([`TextCommit`](crate::widget::TextCommit) as a number, `NOS_TEXT_COMMIT_*`; else 0).
    pub on_changed: extern "C" fn(*mut c_void, *mut NosContext, u64, u32, f32, *const c_char, u32),
    /// A routine it started is at a step of `NOS_ROUTINE_CALL` (do it, give
    /// true) or `NOS_ROUTINE_WAIT_UNTIL` (true: go on): the routine's handle and
    /// the step's number, counted from 0.
    pub on_routine_step: extern "C" fn(*mut c_void, *mut NosContext, u64, u32) -> bool,
    /// Its object and a solid thing started touching (both are told): that
    /// object, the hit on it (where in the world, the way it pushed this one,
    /// length 1, distance 0, the physics material of its part that was touched;
    /// alive through the call) and how hard, in newton-seconds (0 when a
    /// character's walking was stopped).
    pub on_hit: extern "C" fn(*mut c_void, *mut NosContext, u64, *const NosHit, f32),
    /// Its object fell below the level's kill height; C++'s own removes it.
    pub on_fell_out_of_level: extern "C" fn(*mut c_void, *mut NosContext),
    /// It listens (`hearing_set_range`) and heard a noise.
    pub on_noise_heard: extern "C" fn(*mut c_void, *mut NosContext, *const NosNoise),
    /// Something it perceives was sensed or lost.
    pub on_perception_changed: extern "C" fn(*mut c_void, *mut NosContext, *const NosStimulus),
    /// Its move came to a Navigation Link: that object.
    pub on_move_reached_link: extern "C" fn(*mut c_void, *mut NosContext, u64),
    /// A sequence it started (`sequences_play`) ended or was skipped to its end: its player.
    pub on_sequence_finished: extern "C" fn(*mut c_void, *mut NosContext, u64),
    /// A line of subtitles to show (told to every class).
    pub on_subtitle: extern "C" fn(*mut c_void, *mut NosContext, *const NosSubtitle),
    /// A console command it added (`console_add_command`) was typed: its name, the
    /// words typed after it and how many.
    pub on_console_command: extern "C" fn(*mut c_void, *mut NosContext, *const c_char, *const *const c_char, u32),
    /// The events its `on_event` answers, `event_count` of them (null for none),
    /// for an event call's dropdown in Properties.
    pub events: *const NosEvent,
    pub event_count: u32,
}

/// An event a class answers: its name, as `on_event` gets it, and what it does
/// (null for nothing said). Unreal: a `UFUNCTION(BlueprintCallable)`.
#[repr(C)]
pub struct NosEvent {
    pub name: *const c_char,
    pub tooltip: *const c_char,
}

// SAFETY: class and field tables are constant data and functions, never
// changed after the game hands them over.
unsafe impl Sync for NosField {}
unsafe impl Sync for NosClass {}

/// Passed to every event: the engine's functions, and the actor they act for.
#[repr(C)]
pub struct NosContext {
    pub api: *const NosApi,
    pub inner: *mut c_void,
}

type Ctx = *mut c_void;
type Text = *const c_char;

/// The engine functions C++ can call: those of [`ActorContext`]'s groups, as
/// `group_function`. Entities are `Entity::to_bits`, 0 for none.
#[repr(C)]
pub struct NosApi {
    pub version: u32,
    /// This actor's object.
    pub self_entity: extern "C" fn(Ctx) -> u64,
    pub world_delta_seconds: extern "C" fn(Ctx) -> f32,
    pub world_time_seconds: extern "C" fn(Ctx) -> f32,
    pub world_set_paused: extern "C" fn(Ctx, bool),
    pub world_is_paused: extern "C" fn(Ctx) -> bool,
    pub world_set_gravity: extern "C" fn(Ctx, f32),
    pub world_gravity: extern "C" fn(Ctx) -> f32,
    pub world_set_time_scale: extern "C" fn(Ctx, f32),
    pub world_time_scale: extern "C" fn(Ctx) -> f32,
    pub world_find: extern "C" fn(Ctx, Text) -> u64,
    pub world_player_pawn: extern "C" fn(Ctx) -> u64,
    /// The objects made for Level Settings > Game's rules and HUD classes; 0 for none.
    pub world_game_rules: extern "C" fn(Ctx) -> u64,
    pub world_hud: extern "C" fn(Ctx) -> u64,
    /// A level object's name into `out`; gives its whole length.
    pub world_name_of: extern "C" fn(Ctx, u64, *mut c_char, u32) -> u32,
    /// Opens a level (a file in `assets/`) at the next frame; false if there's none.
    pub world_load_level: extern "C" fn(Ctx, Text) -> bool,
    /// The open level's file and the start level's, in `assets/`, into `out`; each gives its whole length.
    pub world_level: extern "C" fn(Ctx, *mut c_char, u32) -> u32,
    pub world_start_level: extern "C" fn(Ctx, *mut c_char, u32) -> u32,
    pub world_quit: extern "C" fn(Ctx),
    pub world_keep_across_levels: extern "C" fn(Ctx, u64, bool),
    pub world_is_kept_across_levels: extern "C" fn(Ctx, u64) -> bool,
    pub world_is_loading_level: extern "C" fn(Ctx) -> bool,
    pub world_level_loading_progress: extern "C" fn(Ctx) -> f32,
    pub world_despawn: extern "C" fn(Ctx, u64),
    /// Puts up to `max` of them in `out`; gives how many there are in all.
    pub world_all_with_tag: extern "C" fn(Ctx, Text, *mut u64, u32) -> u32,
    /// Adds an object to the level until play stops; 0 if its class isn't known.
    pub world_spawn: extern "C" fn(Ctx, *const NosLevelObjectData) -> u64,
    /// Adds a prefab's objects (path in `assets/`, its middle at the
    /// transform) and puts them in `out`, if there are no more than `max`;
    /// gives how many it made. With more than `max` it makes none and gives how
    /// many there are, so C++ can ask again with more room.
    pub world_spawn_prefab: extern "C" fn(Ctx, Text, NosTransform, *mut u64, u32) -> u32,
    pub input_is_down: extern "C" fn(Ctx, Text) -> bool,
    pub input_just_pressed: extern "C" fn(Ctx, Text) -> bool,
    /// [`InputMode::index`]; another number is left alone.
    pub input_set_mode: extern "C" fn(Ctx, u32),
    pub input_mode: extern "C" fn(Ctx) -> u32,
    pub input_set_mouse_cursor_visible: extern "C" fn(Ctx, bool),
    pub input_is_mouse_cursor_visible: extern "C" fn(Ctx) -> bool,
    pub input_release_held_keys: extern "C" fn(Ctx),
    /// Context, action, key name, value; false for a key it doesn't know.
    pub input_bind_key: extern "C" fn(Ctx, Text, Text, Text, NosVec3) -> bool,
    /// Context, action, key name; false if it wasn't bound.
    pub input_unbind_key: extern "C" fn(Ctx, Text, Text, Text) -> bool,
    pub input_unbind_action: extern "C" fn(Ctx, Text, Text),
    /// Context, priority, whether held keys wait to be pressed again.
    pub input_add_context: extern "C" fn(Ctx, Text, i32, bool),
    pub input_remove_context: extern "C" fn(Ctx, Text),
    pub input_has_context: extern "C" fn(Ctx, Text) -> bool,
    pub input_action_value: extern "C" fn(Ctx, Text, *mut NosVec3),
    pub input_is_action_down: extern "C" fn(Ctx, Text) -> bool,
    pub input_action_started: extern "C" fn(Ctx, Text) -> bool,
    pub input_action_completed: extern "C" fn(Ctx, Text) -> bool,
    pub input_key_count_for_action: extern "C" fn(Ctx, Text) -> u32,
    /// Action, index, out, size: the key's name (as `tags_at`).
    pub input_key_for_action: extern "C" fn(Ctx, Text, u32, *mut c_char, u32) -> u32,
    /// Context, action, key name, out; false if it isn't bound there.
    pub input_binding_value: extern "C" fn(Ctx, Text, Text, Text, *mut NosVec3) -> bool,
    /// Context, action, key name, value; false for a key it doesn't know or an
    /// empty context or action.
    pub input_bind_player_key: extern "C" fn(Ctx, Text, Text, Text, NosVec3) -> bool,
    /// Context, action, value; false for an empty context or action.
    pub input_unbind_player_key: extern "C" fn(Ctx, Text, Text, NosVec3) -> bool,
    /// Context, action, value; false if the player had chosen none for it.
    pub input_reset_player_key: extern "C" fn(Ctx, Text, Text, NosVec3) -> bool,
    pub input_reset_player_keys: extern "C" fn(Ctx),
    pub input_set_mouse_captured: extern "C" fn(Ctx, bool),
    pub input_is_mouse_captured: extern "C" fn(Ctx) -> bool,
    pub input_key_count_just_pressed: extern "C" fn(Ctx) -> u32,
    /// Index, out, size: the key's name (as `tags_at`).
    pub input_key_just_pressed: extern "C" fn(Ctx, u32, *mut c_char, u32) -> u32,
    pub events_send: extern "C" fn(Ctx, u64, Text),
    pub events_answered_count: extern "C" fn(Ctx, u64) -> u32,
    /// Object, index, out, size: the event's name (as `tags_at`).
    pub events_answered_at: extern "C" fn(Ctx, u64, u32, *mut c_char, u32) -> u32,
    pub sound_play: extern "C" fn(Ctx, Text) -> u64,
    pub sound_start: extern "C" fn(Ctx, u64),
    pub sound_fade_out: extern "C" fn(Ctx, u64, f32),
    /// The sound and its settings, where it comes from; the voice, 0 if it
    /// doesn't play (no sound, an unknown shape, an object that's gone).
    pub sound_play_with: extern "C" fn(Ctx, *const NosSoundSource, NosSoundPlace) -> u64,
    /// Z order; the root.
    pub widgets_create_on_screen: extern "C" fn(Ctx, i32) -> u64,
    /// Parent, [`WidgetType`] as a number (`NOS_WIDGET_*`), name; 0 if it can't.
    pub widgets_add: extern "C" fn(Ctx, u64, u32, Text) -> u64,
    pub widgets_remove: extern "C" fn(Ctx, u64),
    /// Under, name; 0 if there's none.
    pub widgets_find: extern "C" fn(Ctx, u64, Text) -> u64,
    pub widgets_set_text: extern "C" fn(Ctx, u64, Text),
    pub widgets_set_visible: extern "C" fn(Ctx, u64, bool),
    pub widgets_set_colour: extern "C" fn(Ctx, u64, NosColour),
    pub widgets_set_image: extern "C" fn(Ctx, u64, Text),
    pub widgets_set_progress: extern "C" fn(Ctx, u64, f32),
    /// [`Anchor`] as a number (`NOS_ANCHOR_*`); one it doesn't know is left alone.
    pub widgets_set_anchor: extern "C" fn(Ctx, u64, u32),
    pub widgets_set_position: extern "C" fn(Ctx, u64, f32, f32),
    pub widgets_set_size: extern "C" fn(Ctx, u64, f32, f32),
    /// Across, down: [`Align`] as numbers (`NOS_ALIGN_*`).
    pub widgets_set_alignment: extern "C" fn(Ctx, u64, u32, u32),
    /// Left, top, right, bottom.
    pub widgets_set_padding: extern "C" fn(Ctx, u64, f32, f32, f32, f32),
    pub widgets_set_gap: extern "C" fn(Ctx, u64, f32, f32),
    pub widgets_set_columns: extern "C" fn(Ctx, u64, u32),
    /// Font file, size.
    pub widgets_set_font: extern "C" fn(Ctx, u64, Text, f32),
    /// X, y, colour.
    pub widgets_set_shadow: extern "C" fn(Ctx, u64, f32, f32, NosColour),
    pub widgets_set_text_alignment: extern "C" fn(Ctx, u64, u32),
    /// The class's `on_clicked` gets the button when it's clicked; false if it
    /// isn't a button.
    pub widgets_on_clicked: extern "C" fn(Ctx, u64) -> bool,
    /// A Panel's object; its root, 0 if it isn't one.
    pub widgets_create_on_panel: extern "C" fn(Ctx, u64) -> u64,
    /// A placed camera's object; its root, 0 if it isn't one.
    pub widgets_create_on_camera: extern "C" fn(Ctx, u64) -> u64,
    /// Start, end, objects left out and how many; the Panel it's on, 0 if none.
    pub widgets_aim_pointer: extern "C" fn(Ctx, NosVec3, NosVec3, *const u64, u32) -> u64,
    pub widgets_press_pointer: extern "C" fn(Ctx),
    pub widgets_release_pointer: extern "C" fn(Ctx),
    /// Size, colour.
    pub widgets_set_outline: extern "C" fn(Ctx, u64, f32, NosColour),
    /// Width, colour.
    pub widgets_set_edge: extern "C" fn(Ctx, u64, f32, NosColour),
    pub widgets_set_corners: extern "C" fn(Ctx, u64, f32),
    /// Normal, hovered, pressed.
    pub widgets_set_button_colours: extern "C" fn(Ctx, u64, NosColour, NosColour, NosColour),
    pub widgets_set_checked: extern "C" fn(Ctx, u64, bool),
    pub widgets_is_checked: extern "C" fn(Ctx, u64) -> bool,
    pub widgets_is_hovered: extern "C" fn(Ctx, u64) -> bool,
    pub widgets_set_value: extern "C" fn(Ctx, u64, f32),
    pub widgets_value: extern "C" fn(Ctx, u64) -> f32,
    /// Min, max, step.
    pub widgets_set_range: extern "C" fn(Ctx, u64, f32, f32, f32),
    pub widgets_set_hint: extern "C" fn(Ctx, u64, Text),
    pub widgets_set_max_length: extern "C" fn(Ctx, u64, u32),
    /// Copies the writing into `out` (`size` bytes with the NUL), cut if it
    /// doesn't fit; gives its whole length without the NUL.
    pub widgets_text: extern "C" fn(Ctx, u64, *mut c_char, u32) -> u32,
    /// The class's `on_changed` gets the control's changes of this kind
    /// (`NOS_CHANGED_*` / `NOS_COMMITTED_TEXT`); false if it isn't the control
    /// for that kind (a check box for `NOS_CHANGED_CHECKED`...).
    pub widgets_on_changed: extern "C" fn(Ctx, u64, u32) -> bool,
    pub widgets_set_opacity: extern "C" fn(Ctx, u64, f32),
    pub widgets_set_translation: extern "C" fn(Ctx, u64, f32, f32),
    /// Every, shown.
    pub widgets_play_blink: extern "C" fn(Ctx, u64, f32, f32),
    /// From, to, seconds, [`Ease`] as a number (`NOS_EASE_*`).
    pub widgets_play_fade: extern "C" fn(Ctx, u64, f32, f32, f32, u32),
    /// From x, from y, to x, to y, seconds, ease.
    pub widgets_play_move: extern "C" fn(Ctx, u64, f32, f32, f32, f32, f32, u32),
    pub widgets_stop_animations: extern "C" fn(Ctx, u64),
    pub widgets_is_animating: extern "C" fn(Ctx, u64) -> bool,
    pub widgets_set_model: extern "C" fn(Ctx, u64, Text),
    pub widgets_set_model_animation: extern "C" fn(Ctx, u64, Text),
    pub widgets_set_model_turn: extern "C" fn(Ctx, u64, f32, f32, f32),
    /// Yaw, pitch and roll in degrees.
    pub widgets_model_turn: extern "C" fn(Ctx, u64) -> NosVec3,
    pub widgets_turn_model: extern "C" fn(Ctx, u64, f32, f32, f32),
    pub widgets_set_model_spin: extern "C" fn(Ctx, u64, f32),
    pub widgets_set_model_zoom: extern "C" fn(Ctx, u64, f32),
    pub widgets_model_zoom: extern "C" fn(Ctx, u64) -> f32,
    pub widgets_set_model_view: extern "C" fn(Ctx, u64, f32, f32, f32),
    pub widgets_set_model_light: extern "C" fn(Ctx, u64, NosVec3, NosColour, f32, f32),
    pub widgets_set_model_mouse: extern "C" fn(Ctx, u64, f32, f32),
    pub widgets_set_model_limits: extern "C" fn(Ctx, u64, f32, f32, f32, f32),
    /// Fills `out` and gives true if the object is there.
    pub transform_get_of: extern "C" fn(Ctx, u64, *mut NosTransform) -> bool,
    pub transform_set_of: extern "C" fn(Ctx, u64, NosTransform) -> bool,
    /// Puts an object somewhere else at once, with what physics or its own movement
    /// moves; true to keep its velocity, else it stands still.
    pub transform_teleport: extern "C" fn(Ctx, u64, NosTransform, bool) -> bool,
    pub transform_distance_to: extern "C" fn(Ctx, u64) -> f32,
    /// Fills `out` and gives true if the object has meshes.
    pub transform_bounds_of: extern "C" fn(Ctx, u64, *mut NosBounds) -> bool,
    /// Child, parent, offset.
    pub transform_attach: extern "C" fn(Ctx, u64, u64, NosTransform),
    pub transform_detach: extern "C" fn(Ctx, u64),
    /// Child, parent, the point's name ("" for the object itself), offset, rules.
    pub transform_attach_to: extern "C" fn(Ctx, u64, u64, Text, NosTransform, NosAttachRules) -> bool,
    pub transform_attach_point_count: extern "C" fn(Ctx, u64) -> u32,
    /// Object, index, out, size: the point's name (as `tags_at`).
    pub transform_attach_point_at: extern "C" fn(Ctx, u64, u32, *mut c_char, u32) -> u32,
    /// Object, the point's name; fills `out` (may be null), false if it has none.
    pub transform_attach_point: extern "C" fn(Ctx, u64, Text, *mut NosTransform) -> bool,
    /// 0 if it isn't attached.
    pub transform_attach_parent: extern "C" fn(Ctx, u64) -> u64,
    /// Puts up to `max` in `out` and gives how many there are in all.
    pub transform_attached_to: extern "C" fn(Ctx, u64, *mut u64, u32) -> u32,
    /// Child, location speed, rotation speed.
    pub transform_set_attach_lag: extern "C" fn(Ctx, u64, f32, f32),
    pub tags_has: extern "C" fn(Ctx, u64, Text) -> bool,
    pub tags_count: extern "C" fn(Ctx, u64) -> u32,
    /// Copies tag `index` into `out` (`size` bytes with the NUL), cut if it
    /// doesn't fit; gives its whole length without the NUL, 0 if there's none.
    pub tags_at: extern "C" fn(Ctx, u64, u32, *mut c_char, u32) -> u32,
    pub tags_add: extern "C" fn(Ctx, u64, Text),
    pub tags_remove: extern "C" fn(Ctx, u64, Text),
    /// Center, half size, rotation, `ignore_count` objects at `ignore`; puts up
    /// to `max` in `out` and gives how many there are in all.
    pub physics_overlap_box: extern "C" fn(Ctx, NosVec3, NosVec3, NosQuat, *const u64, u32, *mut u64, u32) -> u32,
    pub physics_set_collision_enabled: extern "C" fn(Ctx, u64, bool),
    /// Start, end, `ignore_count` objects to leave out at `ignore`; fills `out`
    /// and gives true if it hit something.
    pub physics_cast_ray: extern "C" fn(Ctx, NosVec3, NosVec3, *const u64, u32, *mut NosHit) -> bool,
    /// As `physics_cast_ray`, a ray of the kind named (null or "" for Sight).
    pub physics_cast_ray_of_kind: extern "C" fn(Ctx, NosVec3, NosVec3, Text, *const u64, u32, *mut NosHit) -> bool,
    /// Of, the filter's name.
    pub physics_set_collision_filter: extern "C" fn(Ctx, u64, Text),
    /// Of; copies the filter's name into `out` (`size` bytes with the NUL), cut
    /// if it doesn't fit; gives its whole length without the NUL.
    pub physics_collision_filter_of: extern "C" fn(Ctx, u64, *mut c_char, u32) -> u32,
    /// Of, the object or ray kind, a `NOS_RESPONSE_*`; nothing for another number.
    pub physics_set_collision_response: extern "C" fn(Ctx, u64, Text, u32),
    /// Of, the kind; a `NOS_RESPONSE_*`.
    pub physics_collision_response_of: extern "C" fn(Ctx, u64, Text) -> u32,
    pub physics_set_overlap_events: extern "C" fn(Ctx, u64, bool),
    pub physics_overlap_events_of: extern "C" fn(Ctx, u64) -> bool,
    pub physics_set_hit_events: extern "C" fn(Ctx, u64, bool),
    pub physics_hit_events_of: extern "C" fn(Ctx, u64) -> bool,
    /// Of, the volume; nothing for an unknown shape.
    pub physics_set_volume: extern "C" fn(Ctx, u64, *const NosVolume),
    pub physics_remove_volume: extern "C" fn(Ctx, u64),
    /// Of; puts up to `max` in `out` and gives how many there are in all.
    pub physics_overlapping_of: extern "C" fn(Ctx, u64, *mut u64, u32) -> u32,
    /// Of, other.
    pub physics_is_overlapping_of: extern "C" fn(Ctx, u64, u64) -> bool,
    /// Of, newtons, as an acceleration; false if it doesn't simulate physics.
    pub physics_add_force: extern "C" fn(Ctx, u64, NosVec3, bool) -> bool,
    /// Of, newtons, the point of the world.
    pub physics_add_force_at: extern "C" fn(Ctx, u64, NosVec3, NosVec3) -> bool,
    /// Of, newton-seconds, as a change of speed.
    pub physics_add_impulse: extern "C" fn(Ctx, u64, NosVec3, bool) -> bool,
    /// Of, newton-seconds, the point of the world.
    pub physics_add_impulse_at: extern "C" fn(Ctx, u64, NosVec3, NosVec3) -> bool,
    /// Of, newton-metres, as an acceleration.
    pub physics_add_torque: extern "C" fn(Ctx, u64, NosVec3, bool) -> bool,
    /// Of, metres per second.
    pub physics_set_velocity: extern "C" fn(Ctx, u64, NosVec3) -> bool,
    pub physics_velocity: extern "C" fn(Ctx, u64) -> NosVec3,
    pub physics_is_simulating: extern "C" fn(Ctx, u64) -> bool,
    pub physics_set_simulating: extern "C" fn(Ctx, u64, bool) -> bool,
    pub camera_view_point: extern "C" fn(Ctx) -> NosTransform,
    /// 0 without a player camera.
    pub camera_object: extern "C" fn(Ctx) -> u64,
    /// 0 without a player.
    pub camera_arm_object: extern "C" fn(Ctx) -> u64,
    /// Metres; 0 is first person.
    pub camera_set_arm_length: extern "C" fn(Ctx, f32),
    pub camera_arm_length: extern "C" fn(Ctx) -> f32,
    /// Min, max; radians, down below 0.
    pub camera_set_view_pitch_limits: extern "C" fn(Ctx, f32, f32),
    pub camera_view_pitch_min: extern "C" fn(Ctx) -> f32,
    pub camera_view_pitch_max: extern "C" fn(Ctx) -> f32,
    /// False if it's gone or already a light.
    pub light_add_spot_light: extern "C" fn(Ctx, u64) -> bool,
    /// The setters give false if `of` isn't a light (a spot light for the cone).
    pub light_set_visible: extern "C" fn(Ctx, u64, bool) -> bool,
    pub light_is_visible: extern "C" fn(Ctx, u64) -> bool,
    pub light_set_intensity: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_intensity: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_colour: extern "C" fn(Ctx, u64, NosColour) -> bool,
    pub light_colour: extern "C" fn(Ctx, u64) -> NosColour,
    /// Metres.
    pub light_set_range: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_range: extern "C" fn(Ctx, u64) -> f32,
    /// Degrees from the middle to the edge.
    pub light_set_cone_angle: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_cone_angle: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_cast_shadows: extern "C" fn(Ctx, u64, bool) -> bool,
    pub light_casts_shadows: extern "C" fn(Ctx, u64) -> bool,
    /// A share of what it'd be in volumetric fog.
    pub light_set_fog_glow: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_fog_glow: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_fades_evenly: extern "C" fn(Ctx, u64, bool) -> bool,
    pub light_fades_evenly: extern "C" fn(Ctx, u64) -> bool,
    pub light_set_fade_curve: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_fade_curve: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_shine: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_shine: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_bounce: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_bounce: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_bulb_size: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_bulb_size: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_shadow_offset: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_shadow_offset: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_shadow_offset_on_slopes: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_shadow_offset_on_slopes: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_shadows_in_fog: extern "C" fn(Ctx, u64, bool) -> bool,
    pub light_shadows_in_fog: extern "C" fn(Ctx, u64) -> bool,
    pub light_set_warmth: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_warmth: extern "C" fn(Ctx, u64) -> f32,
    pub light_set_colour_from_warmth: extern "C" fn(Ctx, u64, bool) -> bool,
    pub light_colour_from_warmth: extern "C" fn(Ctx, u64) -> bool,
    pub light_set_groups: extern "C" fn(Ctx, u64, bool, bool, bool) -> bool,
    pub light_in_group: extern "C" fn(Ctx, u64, i32) -> bool,
    pub light_set_tube_length: extern "C" fn(Ctx, u64, f32) -> bool,
    pub light_tube_length: extern "C" fn(Ctx, u64) -> f32,
    /// 0 Dynamic, 1 Baked, 2 Both.
    pub light_mobility: extern "C" fn(Ctx, u64) -> u32,
    /// Hours; false if the level has no Sky.
    pub sky_set_time_of_day: extern "C" fn(Ctx, f32) -> bool,
    /// Hours; -1 without one.
    pub sky_time_of_day: extern "C" fn(Ctx) -> f32,
    /// 0 to 10.
    pub sky_set_wind_strength: extern "C" fn(Ctx, f32),
    pub sky_wind_strength: extern "C" fn(Ctx) -> f32,
    /// False if it points nowhere along the ground.
    pub sky_set_wind_direction: extern "C" fn(Ctx, NosVec3) -> bool,
    pub sky_wind_direction: extern "C" fn(Ctx) -> NosVec3,
    /// [`DrawMode::index`]; one it doesn't know is left alone.
    pub screen_set_draw_mode: extern "C" fn(Ctx, u32),
    pub screen_draw_mode: extern "C" fn(Ctx) -> u32,
    /// [`ShowFlag`] as a number: 0 fog, 1 sky, 2 particles, 3 wind.
    pub screen_set_show_flag: extern "C" fn(Ctx, u32, bool),
    pub screen_show_flag: extern "C" fn(Ctx, u32) -> bool,
    /// Camera, shader, weight.
    pub screen_add_effect: extern "C" fn(Ctx, u64, Text, f32) -> bool,
    /// Camera, shader.
    pub screen_remove_effect: extern "C" fn(Ctx, u64, Text) -> bool,
    /// Camera, shader, setting, value.
    pub screen_set_effect_value: extern "C" fn(Ctx, u64, Text, Text, f32) -> bool,
    /// Camera, shader, setting.
    pub screen_effect_value: extern "C" fn(Ctx, u64, Text, Text) -> f32,
    /// Camera, shader, setting, value (a vec2 to vec4, or a colour).
    pub screen_set_effect_vector: extern "C" fn(Ctx, u64, Text, Text, NosVec4) -> bool,
    /// Camera, shader, setting.
    pub screen_effect_vector: extern "C" fn(Ctx, u64, Text, Text) -> NosVec4,
    /// A camera's exposure, tone curve, bloom, ambient occlusion or volumetric
    /// fog (a `PictureSetting`'s number).
    pub screen_set_picture_value: extern "C" fn(Ctx, u64, u32, f32) -> bool,
    pub screen_reset_picture_value: extern "C" fn(Ctx, u64, u32) -> bool,
    pub screen_picture_value: extern "C" fn(Ctx, u64, u32) -> f32,
    /// 0 info, 1 warning, 2 error.
    pub log_write: extern "C" fn(Ctx, u32, Text),
    /// Direction, scale.
    pub motion_add_input: extern "C" fn(Ctx, NosVec3, f32),
    pub motion_control_rotation: extern "C" fn(Ctx) -> NosQuat,
    /// Radians, right above 0.
    pub motion_add_yaw_input: extern "C" fn(Ctx, f32),
    /// Radians, up above 0.
    pub motion_add_pitch_input: extern "C" fn(Ctx, f32),
    /// Place, within; gives [`MoveResult`] as a number.
    pub nav_move_to: extern "C" fn(Ctx, NosVec3, f32) -> u32,
    /// Goal object, within; gives [`MoveResult`] as a number.
    pub nav_move_to_object: extern "C" fn(Ctx, u64, f32) -> u32,
    pub nav_stop: extern "C" fn(Ctx),
    /// From, to, out, max: the path's points put in `out` if they fit in `max`
    /// (else none are); gives how many there are, 0 for no way.
    pub nav_find_path: extern "C" fn(Ctx, NosVec3, NosVec3, *mut NosVec3, u32) -> u32,
    /// Point, extent, out; false if there's no place on the mesh there.
    pub nav_project_point: extern "C" fn(Ctx, NosVec3, NosVec3, *mut NosVec3) -> bool,
    /// Origin, radius, out; false if there's none.
    pub nav_random_point: extern "C" fn(Ctx, NosVec3, f32, *mut NosVec3) -> bool,
    pub nav_is_building: extern "C" fn(Ctx) -> bool,
    /// Of, on; false if it's gone.
    pub nav_set_affects_navigation: extern "C" fn(Ctx, u64, bool) -> bool,
    pub nav_affects_navigation: extern "C" fn(Ctx, u64) -> bool,
    /// False if there's no move under way.
    pub nav_pause: extern "C" fn(Ctx) -> bool,
    /// False if there's no move under way.
    pub nav_resume: extern "C" fn(Ctx) -> bool,
    /// [`MoveStatus`](crate::nav::MoveStatus) as a number.
    pub nav_move_status: extern "C" fn(Ctx) -> u32,
    /// Of, on; false if it's gone.
    pub nav_set_navigation_link: extern "C" fn(Ctx, u64, bool) -> bool,
    pub nav_is_navigation_link: extern "C" fn(Ctx, u64) -> bool,
    /// From, to, out, max: the links put in `out` if they fit in `max` (else none
    /// are); gives how many there are.
    pub nav_links_on_path: extern "C" fn(Ctx, NosVec3, NosVec3, *mut u64, u32) -> u32,
    /// Of any character; 0 if it isn't one.
    pub movement_max_walk_speed_of: extern "C" fn(Ctx, u64) -> f32,
    /// False if it isn't a character.
    pub movement_set_max_walk_speed_of: extern "C" fn(Ctx, u64, f32) -> bool,
    /// Of any character, m/s as far as it went; zero if it isn't one.
    pub movement_velocity_of: extern "C" fn(Ctx, u64) -> NosVec3,
    pub movement_jump: extern "C" fn(Ctx),
    pub movement_stop_jumping: extern "C" fn(Ctx),
    pub movement_set_orient_to_movement: extern "C" fn(Ctx, bool),
    pub movement_orient_to_movement: extern "C" fn(Ctx) -> bool,
    /// Target; from this pawn's eyes.
    pub sight_has_line_to: extern "C" fn(Ctx, u64) -> bool,
    /// From, target.
    pub sight_has_line_from: extern "C" fn(Ctx, NosVec3, u64) -> bool,
    /// Of any object, within seconds.
    pub rendering_was_drawn_of: extern "C" fn(Ctx, u64, f32) -> bool,
    /// Of any object; false if it's gone.
    pub rendering_set_cast_shadows: extern "C" fn(Ctx, u64, bool) -> bool,
    pub rendering_casts_shadows: extern "C" fn(Ctx, u64) -> bool,
    /// Object, shown, what's attached to it too.
    pub rendering_set_visible: extern "C" fn(Ctx, u64, bool, bool) -> bool,
    pub rendering_is_visible: extern "C" fn(Ctx, u64) -> bool,
    pub rendering_set_light_groups: extern "C" fn(Ctx, u64, bool, bool, bool) -> bool,
    pub rendering_in_light_group: extern "C" fn(Ctx, u64, i32) -> bool,
    /// Object, slot ("" every one), material file ("" its own).
    pub rendering_set_material: extern "C" fn(Ctx, u64, Text, Text) -> bool,
    /// Object, slot: the material file shown there, written into `out`.
    pub rendering_material_of: extern "C" fn(Ctx, u64, Text, *mut c_char, u32) -> u32,
    /// Object, index: the name of one of its slots, written into `out`; 0 past the last.
    pub rendering_material_slot_at: extern "C" fn(Ctx, u64, u32, *mut c_char, u32) -> u32,
    /// Object, slot ("" every one with it), parameter's name, value: for that object alone.
    pub rendering_set_material_number: extern "C" fn(Ctx, u64, Text, Text, f32) -> bool,
    /// Object, slot, parameter's name: the number as it is for that object; 0 if none.
    pub rendering_material_number: extern "C" fn(Ctx, u64, Text, Text) -> f32,
    /// As rendering_set_material_number, for a colour (Tiling and Moves take r and g).
    pub rendering_set_material_colour: extern "C" fn(Ctx, u64, Text, Text, NosColour) -> bool,
    /// As rendering_material_number, for a colour; all 0 if none.
    pub rendering_material_colour: extern "C" fn(Ctx, u64, Text, Text) -> NosColour,
    /// As rendering_set_material_number, for a texture: an image in assets/, "" for none.
    pub rendering_set_material_texture: extern "C" fn(Ctx, u64, Text, Text, Text) -> bool,
    /// Object, slot, parameter's name: its texture's path, written into `out`.
    pub rendering_material_texture: extern "C" fn(Ctx, u64, Text, Text, *mut c_char, u32) -> u32,
    /// Seconds; gives the handle, which the class's `on_timer` gets then, or 0.
    pub timers_after: extern "C" fn(Ctx, f32) -> u64,
    /// Seconds between calls; 0 for 0 or less.
    pub timers_every: extern "C" fn(Ctx, f32) -> u64,
    pub timers_cancel: extern "C" fn(Ctx, u64),
    pub timers_is_active: extern "C" fn(Ctx, u64) -> bool,
    /// Seconds until it's called; -1 if it isn't active.
    pub timers_remaining: extern "C" fn(Ctx, u64) -> f32,
    /// `count` steps; gives the handle, which the class's `on_routine_step`
    /// gets with a step's number, or 0 (no steps, or a kind it doesn't know).
    pub routines_start: extern "C" fn(Ctx, *const NosRoutineStep, u32) -> u64,
    pub routines_cancel: extern "C" fn(Ctx, u64),
    pub routines_cancel_all: extern "C" fn(Ctx),
    pub routines_is_active: extern "C" fn(Ctx, u64) -> bool,
    pub settings_set_screen_resolution: extern "C" fn(Ctx, NosUVec2),
    pub settings_screen_resolution: extern "C" fn(Ctx) -> NosUVec2,
    pub settings_desktop_resolution: extern "C" fn(Ctx) -> NosUVec2,
    /// Out, max; gives how many there are in all.
    pub settings_supported_resolutions: extern "C" fn(Ctx, *mut NosUVec2, u32) -> u32,
    /// [`WindowMode::index`]; another number is left alone.
    pub settings_set_window_mode: extern "C" fn(Ctx, u32),
    pub settings_window_mode: extern "C" fn(Ctx) -> u32,
    pub settings_set_frame_rate_limit: extern "C" fn(Ctx, f32),
    pub settings_frame_rate_limit: extern "C" fn(Ctx) -> f32,
    pub settings_set_vsync_enabled: extern "C" fn(Ctx, bool),
    pub settings_vsync_enabled: extern "C" fn(Ctx) -> bool,
    pub settings_set_render_scale: extern "C" fn(Ctx, f32),
    pub settings_render_scale: extern "C" fn(Ctx) -> f32,
    pub settings_set_tone_mapping_enabled: extern "C" fn(Ctx, bool),
    pub settings_tone_mapping_enabled: extern "C" fn(Ctx) -> bool,
    /// An `EffectQuality`'s number; an unknown one is left alone.
    pub settings_set_bloom_quality: extern "C" fn(Ctx, u32),
    pub settings_bloom_quality: extern "C" fn(Ctx) -> u32,
    pub settings_set_ambient_occlusion_quality: extern "C" fn(Ctx, u32),
    pub settings_ambient_occlusion_quality: extern "C" fn(Ctx) -> u32,
    pub settings_set_volumetric_fog_quality: extern "C" fn(Ctx, u32),
    pub settings_volumetric_fog_quality: extern "C" fn(Ctx) -> u32,
    /// A `MaterialQuality`'s number; an unknown one is left alone.
    pub settings_set_material_quality: extern "C" fn(Ctx, u32),
    pub settings_material_quality: extern "C" fn(Ctx) -> u32,
    pub settings_apply: extern "C" fn(Ctx),
    pub settings_save: extern "C" fn(Ctx) -> bool,
    pub settings_reset_to_defaults: extern "C" fn(Ctx),
    pub settings_set_master_volume: extern "C" fn(Ctx, f32),
    pub settings_master_volume: extern "C" fn(Ctx) -> f32,
    /// A sound group by name (empty, or text that isn't UTF-8: the Default Group).
    pub settings_set_sound_group_volume: extern "C" fn(Ctx, Text, f32),
    pub settings_sound_group_volume: extern "C" fn(Ctx, Text) -> f32,
    /// The game's values kept for the player by name (text that isn't UTF-8 is
    /// no name: nothing kept, the default given); each getter gives its default
    /// when none is kept.
    pub settings_set_number: extern "C" fn(Ctx, Text, f32),
    pub settings_number: extern "C" fn(Ctx, Text, f32) -> f32,
    pub settings_set_flag: extern "C" fn(Ctx, Text, bool),
    pub settings_flag: extern "C" fn(Ctx, Text, bool) -> bool,
    pub settings_set_text: extern "C" fn(Ctx, Text, Text),
    /// Name, default; the value into `out`, giving its whole length.
    pub settings_text: extern "C" fn(Ctx, Text, Text, *mut c_char, u32) -> u32,
    /// The data asset of the kind with the table `kind` called `name` (its path in
    /// `assets/`, or its file's name): its values in `data` (null for none), alive
    /// until play stops, and its path in the text, whose whole length it gives (0
    /// for none).
    pub data_get: extern "C" fn(Ctx, *const NosClass, Text, *mut *const c_void, *mut c_char, u32) -> u32,
    /// How many data assets of that kind there are.
    pub data_count: extern "C" fn(Ctx, *const NosClass) -> u32,
    /// The one at `index`, in their paths' order, as `data_get` gives one.
    pub data_at: extern "C" fn(Ctx, *const NosClass, u32, *mut *const c_void, *mut c_char, u32) -> u32,
    /// The C++ object of the class on an object, its class's table in the last:
    /// null if it has none, or one of another library than the asking class.
    pub components_get: extern "C" fn(Ctx, u64, *mut *const NosClass) -> *const c_void,
    /// The component of an object by its name (text that isn't UTF-8 is no name): 0
    /// for none.
    pub components_find: extern "C" fn(Ctx, u64, Text) -> u64,
    /// Up to the room given of an object's components; gives how many there are.
    pub components_list: extern "C" fn(Ctx, u64, *mut u64, u32) -> u32,
    /// The object a component is of; 0 for what isn't one.
    pub components_owner_of: extern "C" fn(Ctx, u64) -> u64,
    /// A component's name into the text, whose whole length it gives (0 for what isn't one).
    pub components_name_of: extern "C" fn(Ctx, u64, *mut c_char, u32) -> u32,
    /// Adds a component to an object until play stops: of a kind or a component
    /// class by name, named (empty: the kind's), at a place from it; 0 if it can't be.
    pub components_add: extern "C" fn(Ctx, u64, Text, Text, NosTransform) -> u64,
    /// Removes a component until play stops; false if it isn't one or is gone.
    pub components_remove: extern "C" fn(Ctx, u64) -> bool,
    /// Puts a component on another of its object's (or the object itself) at a point
    /// ("" for none), an offset from it as the rules say; false if it can't be.
    pub components_attach_to: extern "C" fn(Ctx, u64, u64, Text, NosTransform, NosAttachRules) -> bool,
    /// A component back on its object itself, where it is.
    pub components_detach: extern "C" fn(Ctx, u64),
    /// What a component is on: another of its object's, or the object; 0 for what isn't one.
    pub components_attach_parent: extern "C" fn(Ctx, u64) -> u64,
    /// A flag of the game by name (text that isn't UTF-8 is no name: nothing).
    pub game_set_flag: extern "C" fn(Ctx, Text, bool),
    pub game_flag: extern "C" fn(Ctx, Text) -> bool,
    pub game_set_count: extern "C" fn(Ctx, Text, i32),
    pub game_count: extern "C" fn(Ctx, Text) -> i32,
    /// Gives the count now.
    pub game_add_to_count: extern "C" fn(Ctx, Text, i32) -> i32,
    pub game_clear: extern "C" fn(Ctx),
    pub game_set_number: extern "C" fn(Ctx, Text, f32),
    pub game_number: extern "C" fn(Ctx, Text) -> f32,
    /// A text of the game by name; the value into `out`, giving its whole length.
    pub game_set_text: extern "C" fn(Ctx, Text, Text),
    pub game_text: extern "C" fn(Ctx, Text, *mut c_char, u32) -> u32,
    /// A slot by name; each gives whether it was done.
    pub saves_save: extern "C" fn(Ctx, Text) -> bool,
    pub saves_load: extern "C" fn(Ctx, Text) -> bool,
    pub saves_exists: extern "C" fn(Ctx, Text) -> bool,
    pub saves_remove: extern "C" fn(Ctx, Text) -> bool,
    /// Plays a file's animation states on a model ("" takes them off); false if it
    /// can't (text that isn't UTF-8 is no file).
    pub animation_set_states: extern "C" fn(Ctx, u64, Text) -> bool,
    /// The file of the states a model plays into the text; its whole length.
    pub animation_states: extern "C" fn(Ctx, u64, *mut c_char, u32) -> u32,
    /// The state it's in into the text; its whole length.
    pub animation_state: extern "C" fn(Ctx, u64, *mut c_char, u32) -> u32,
    pub animation_time_in_state: extern "C" fn(Ctx, u64) -> f32,
    pub animation_set_number: extern "C" fn(Ctx, u64, Text, f32),
    pub animation_number: extern "C" fn(Ctx, u64, Text) -> f32,
    pub animation_set_flag: extern "C" fn(Ctx, u64, Text, bool),
    pub animation_flag: extern "C" fn(Ctx, u64, Text) -> bool,
    /// Maker (0: this actor), at, loudness, largest range (0: none), tag.
    pub hearing_emit: extern "C" fn(Ctx, u64, NosVec3, f32, f32, Text),
    /// Of an object or component; false if it's gone.
    pub hearing_set_range: extern "C" fn(Ctx, u64, f32) -> bool,
    pub hearing_range: extern "C" fn(Ctx, u64) -> f32,
    pub hearing_set_through_walls: extern "C" fn(Ctx, u64, f32) -> bool,
    pub hearing_through_walls: extern "C" fn(Ctx, u64) -> f32,
    /// Sound, place, seconds into its file: the voice, 0 if it doesn't play (as `sound_play_with`).
    pub sound_play_from: extern "C" fn(Ctx, *const NosSoundSource, NosSoundPlace, f32) -> u64,
    /// A voice or an object, volume, seconds.
    pub sound_set_volume: extern "C" fn(Ctx, u64, f32, f32),
    pub sound_is_playing: extern "C" fn(Ctx, u64) -> bool,
    pub sound_time: extern "C" fn(Ctx, u64) -> f32,
    /// Group, volume, seconds.
    pub sound_set_group_volume: extern "C" fn(Ctx, Text, f32, f32),
    pub sound_group_volume: extern "C" fn(Ctx, Text) -> f32,
    /// This actor's: a sense (`NOS_SENSE_*`), up to `max` in `out`; gives how many in all.
    pub perception_perceived: extern "C" fn(Ctx, u32, *mut u64, u32) -> u32,
    /// What, sense, the stimulus out, the tag out and its room: 0 if not known, else the
    /// tag's whole length + 1.
    pub perception_stimulus_of: extern "C" fn(Ctx, u64, u32, *mut NosStimulus, *mut c_char, u32) -> u32,
    pub perception_set_sense_enabled: extern "C" fn(Ctx, u32, bool) -> bool,
    pub perception_is_sense_enabled: extern "C" fn(Ctx, u32) -> bool,
    pub perception_set_sight: extern "C" fn(Ctx, NosSightSense) -> bool,
    pub perception_sight: extern "C" fn(Ctx) -> NosSightSense,
    pub perception_set_hearing: extern "C" fn(Ctx, NosHearingSense) -> bool,
    pub perception_hearing: extern "C" fn(Ctx) -> NosHearingSense,
    pub perception_forget_all: extern "C" fn(Ctx),
    pub light_brightness_at: extern "C" fn(Ctx, NosVec3) -> f32,
    /// An object (0: the player's own view), seconds, ease (`NOS_EASE_*`).
    pub camera_see_through: extern "C" fn(Ctx, u64, f32, u32),
    pub camera_seen_through: extern "C" fn(Ctx) -> u64,
    /// A sequence's file: its player, 0 if it can't be read.
    pub sequences_play: extern "C" fn(Ctx, Text) -> u64,
    pub sequences_pause: extern "C" fn(Ctx, u64),
    pub sequences_resume: extern "C" fn(Ctx, u64),
    pub sequences_stop: extern "C" fn(Ctx, u64),
    pub sequences_skip_to_end: extern "C" fn(Ctx, u64),
    pub sequences_set_time: extern "C" fn(Ctx, u64, f32),
    pub sequences_time: extern "C" fn(Ctx, u64) -> f32,
    pub sequences_length: extern "C" fn(Ctx, u64) -> f32,
    pub sequences_is_playing: extern "C" fn(Ctx, u64) -> bool,
    pub sequences_is_paused: extern "C" fn(Ctx, u64) -> bool,
    /// A command's name and what it does: the class's `on_console_command` gets it
    /// when typed. False if not added (the log says why).
    pub console_add_command: extern "C" fn(Ctx, Text, Text) -> bool,
    pub console_remove_command: extern "C" fn(Ctx, Text) -> bool,
    pub console_run: extern "C" fn(Ctx, Text),
    /// A file of assets/ as text into `out`: 0 if it can't be read, else its whole
    /// length + 1.
    pub files_load_text: extern "C" fn(Ctx, Text, *mut c_char, u32) -> u32,
    /// Folder, name, subfolders: the paths found, one a line, into `out`; the whole length.
    pub files_find: extern "C" fn(Ctx, Text, Text, bool, *mut c_char, u32) -> u32,
    /// System, at: what plays it; 0 if it can't be played.
    pub particles_spawn_at: extern "C" fn(Ctx, Text, NosTransform) -> u64,
    /// System, to, point, offset: what plays it; 0 if it can't be played.
    pub particles_spawn_attached: extern "C" fn(Ctx, Text, u64, Text, NosTransform) -> u64,
    pub particles_activate: extern "C" fn(Ctx, u64, bool),
    pub particles_deactivate: extern "C" fn(Ctx, u64),
    pub particles_is_active: extern "C" fn(Ctx, u64) -> bool,
    /// System, at, auto destroy, auto activate: what plays it; 0 if it can't be played.
    pub particles_spawn_at_with: extern "C" fn(Ctx, Text, NosTransform, bool, bool) -> u64,
    /// System, to, point, offset, auto destroy, auto activate: as `particles_spawn_attached`.
    pub particles_spawn_attached_with: extern "C" fn(Ctx, Text, u64, Text, NosTransform, bool, bool) -> u64,
    /// Particles, a user parameter's name, its value.
    pub particles_set_number: extern "C" fn(Ctx, u64, Text, f32),
    pub particles_set_colour: extern "C" fn(Ctx, u64, Text, NosColour),
    /// Table (its path in `assets/` or its name), the kind of its rows, the row's name:
    /// the row's values, alive until play stops; null if there's none of that kind.
    pub tables_row: extern "C" fn(Ctx, Text, *const NosClass, Text) -> *const c_void,
    /// Table, row: whether it has such a row.
    pub tables_has_row: extern "C" fn(Ctx, Text, Text) -> bool,
    /// Table: its rows' names, one a line, into `out`; the whole length.
    pub tables_row_names: extern "C" fn(Ctx, Text, *mut c_char, u32) -> u32,
    /// Curve (its path in `assets/` or its name), time: its value into `out`; false if
    /// there's no number curve of that name.
    pub curves_value: extern "C" fn(Ctx, Text, f32, *mut f32) -> bool,
    /// Curve, time: its colour (sRGB) into `out`; false if there's no colour curve.
    pub curves_colour: extern "C" fn(Ctx, Text, f32, *mut NosColour) -> bool,
    /// Curve, time: its vector into `out`; false if there's no vector curve.
    pub curves_vector: extern "C" fn(Ctx, Text, f32, *mut NosVec3) -> bool,
    /// Curve: its first key's time and its last's into `first` and `last`; false if
    /// there's no such curve or it has no keys.
    pub curves_time_range: extern "C" fn(Ctx, Text, *mut f32, *mut f32) -> bool,
    /// A hit's physics material's number (`NosHit::physics_material`): its path in
    /// `assets/` into `out`, "" for 0 or none of that number; the whole length.
    pub physics_material_path: extern "C" fn(Ctx, u32, *mut c_char, u32) -> u32,
    /// The same: its surface type, "Default" for 0 or one that names none.
    pub physics_material_surface: extern "C" fn(Ctx, u32, *mut c_char, u32) -> u32,
    /// Of any character: the floor it stands on into `out` (may be null); false if
    /// it's in the air or isn't a character.
    pub movement_floor_of: extern "C" fn(Ctx, u64, *mut NosHit) -> bool,
}

// --- The API, on top of ActorContext ---

fn with<R>(ctx: Ctx, f: impl FnOnce(&mut ActorContext) -> R) -> R {
    // SAFETY: `inner` is always the `ActorContext` of the call in progress
    // (see `call_cpp`), alive and not otherwise borrowed while C++ runs.
    let ctx = unsafe { &mut *(ctx as *mut ActorContext<'static>) };
    f(ctx)
}

fn text<'a>(p: Text) -> &'a str {
    if p.is_null() {
        return "";
    }
    // SAFETY: C++ passes NUL-terminated text that lives through the call.
    unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("")
}

/// Writes `words` into C++'s `out` of `size` bytes, cut short and ended with a
/// NUL; gives the whole length, so C++ can ask again with more room.
fn put_text(words: &str, out: *mut c_char, size: u32) -> u32 {
    if !out.is_null() && size > 0 {
        let n = words.len().min(size as usize - 1);
        // SAFETY: C++ gives `size` writable bytes at `out`.
        unsafe {
            std::ptr::copy_nonoverlapping(words.as_ptr().cast::<c_char>(), out, n);
            *out.add(n) = 0;
        }
    }
    words.len() as u32
}

fn entity(bits: u64) -> Option<Entity> {
    (bits != 0).then(|| Entity::try_from_bits(bits).ok()).flatten()
}

fn bits(entity: Option<Entity>) -> u64 {
    entity.map_or(0, Entity::to_bits)
}

/// Puts up to `max` entities in `out`; gives how many there are in all.
fn put_entities(found: &[Entity], out: *mut u64, max: u32) -> u32 {
    if !out.is_null() {
        for (i, e) in found.iter().take(max as usize).enumerate() {
            // SAFETY: C++ gives room for `max` entities at `out`.
            unsafe { *out.add(i) = e.to_bits() };
        }
    }
    found.len() as u32
}

/// `count` entities from C++ at `at`, those that are real.
fn entities(at: *const u64, count: u32) -> Vec<Entity> {
    if at.is_null() || count == 0 {
        return Vec::new();
    }
    // SAFETY: C++ gives `count` entities at `at`.
    let bits = unsafe { std::slice::from_raw_parts(at, count as usize) };
    bits.iter().filter_map(|b| entity(*b)).collect()
}

pub use crate::input_actions::key_code;

extern "C" fn api_self_entity(ctx: Ctx) -> u64 {
    with(ctx, |ctx| ctx.me().to_bits())
}

// world
extern "C" fn api_world_delta_seconds(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.world().delta_seconds())
}
extern "C" fn api_world_time_seconds(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.world().time_seconds())
}
extern "C" fn api_world_set_paused(ctx: Ctx, paused: bool) {
    with(ctx, |ctx| ctx.world().set_paused(paused));
}
extern "C" fn api_world_is_paused(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.world().is_paused())
}
extern "C" fn api_world_set_gravity(ctx: Ctx, gravity: f32) {
    with(ctx, |ctx| ctx.world().set_gravity(gravity));
}
extern "C" fn api_world_gravity(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.world().gravity())
}
extern "C" fn api_world_set_time_scale(ctx: Ctx, scale: f32) {
    with(ctx, |ctx| ctx.world().set_time_scale(scale));
}
extern "C" fn api_world_time_scale(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.world().time_scale())
}
extern "C" fn api_world_find(ctx: Ctx, name: Text) -> u64 {
    with(ctx, |ctx| bits(ctx.world().find(text(name))))
}
extern "C" fn api_world_player_pawn(ctx: Ctx) -> u64 {
    with(ctx, |ctx| bits(ctx.world().player_pawn()))
}
extern "C" fn api_world_game_rules(ctx: Ctx) -> u64 {
    with(ctx, |ctx| bits(ctx.world().game_rules()))
}
extern "C" fn api_world_hud(ctx: Ctx) -> u64 {
    with(ctx, |ctx| bits(ctx.world().hud()))
}
extern "C" fn api_world_name_of(ctx: Ctx, object: u64, out: *mut c_char, size: u32) -> u32 {
    put_text(&with(ctx, |ctx| entity(object).map(|object| ctx.world().name_of(object)).unwrap_or_default()), out, size)
}
extern "C" fn api_world_load_level(ctx: Ctx, path: Text) -> bool {
    with(ctx, |ctx| ctx.world().load_level(text(path)))
}
extern "C" fn api_world_level(ctx: Ctx, out: *mut c_char, size: u32) -> u32 {
    put_text(&with(ctx, |ctx| ctx.world().level()), out, size)
}
extern "C" fn api_world_start_level(ctx: Ctx, out: *mut c_char, size: u32) -> u32 {
    put_text(&with(ctx, |ctx| ctx.world().start_level()), out, size)
}
extern "C" fn api_world_quit(ctx: Ctx) {
    with(ctx, |ctx| ctx.world().quit())
}
extern "C" fn api_world_keep_across_levels(ctx: Ctx, object: u64, keep: bool) {
    with(ctx, |ctx| {
        if let Some(object) = entity(object) {
            ctx.world().keep_across_levels(object, keep);
        }
    })
}
extern "C" fn api_world_is_kept_across_levels(ctx: Ctx, object: u64) -> bool {
    with(ctx, |ctx| entity(object).is_some_and(|object| ctx.world().is_kept_across_levels(object)))
}
extern "C" fn api_world_is_loading_level(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.world().is_loading_level())
}
extern "C" fn api_world_level_loading_progress(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.world().level_loading_progress())
}
extern "C" fn api_world_despawn(ctx: Ctx, what: u64) {
    with(ctx, |ctx| entity(what).map(|e| ctx.world().despawn(e)));
}
extern "C" fn api_world_all_with_tag(ctx: Ctx, tag: Text, out: *mut u64, max: u32) -> u32 {
    let found = with(ctx, |ctx| ctx.world().all_with_tag(text(tag)));
    put_entities(&found, out, max)
}
extern "C" fn api_world_spawn(ctx: Ctx, data: *const NosLevelObjectData) -> u64 {
    // SAFETY: C++ passes a pointer to its own NosLevelObjectData, or null.
    let Some(data) = (unsafe { data.as_ref() }) else { return 0 };
    with(ctx, |ctx| {
        let data = data.data(ctx);
        bits(ctx.world().spawn(&data))
    })
}
extern "C" fn api_world_spawn_prefab(ctx: Ctx, path: Text, at: NosTransform, out: *mut u64, max: u32) -> u32 {
    with(ctx, |ctx| {
        let Some(objects) = group::prefab_objects(ctx, text(path), at.into()) else { return 0 };
        if objects.len() > max as usize {
            return objects.len() as u32;
        }
        put_entities(&group::spawn_all(ctx, &objects), out, max)
    })
}

// input
extern "C" fn api_input_is_down(ctx: Ctx, key: Text) -> bool {
    with(ctx, |ctx| key_code(text(key)).is_some_and(|k| ctx.input().is_down(k)))
}
extern "C" fn api_input_just_pressed(ctx: Ctx, key: Text) -> bool {
    with(ctx, |ctx| key_code(text(key)).is_some_and(|k| ctx.input().just_pressed(k)))
}
extern "C" fn api_input_set_mode(ctx: Ctx, mode: u32) {
    match InputMode::from_index(mode) {
        Some(mode) => with(ctx, |ctx| ctx.input().set_mode(mode)),
        None => warn!("input.set_mode: no input mode {mode}"),
    }
}
extern "C" fn api_input_mode(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.input().mode().index())
}
extern "C" fn api_input_set_mouse_cursor_visible(ctx: Ctx, visible: bool) {
    with(ctx, |ctx| ctx.input().set_mouse_cursor_visible(visible))
}
extern "C" fn api_input_is_mouse_cursor_visible(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.input().is_mouse_cursor_visible())
}
extern "C" fn api_input_release_held_keys(ctx: Ctx) {
    with(ctx, |ctx| ctx.input().release_held_keys())
}
extern "C" fn api_input_bind_key(ctx: Ctx, context: Text, action: Text, key: Text, value: NosVec3) -> bool {
    let Some(key) = InputKey::from_name(text(key)) else {
        warn!("input.bind_key: no key {:?}", text(key));
        return false;
    };
    with(ctx, |ctx| ctx.input().bind_key(text(context), text(action), key, value.into()));
    true
}
extern "C" fn api_input_unbind_key(ctx: Ctx, context: Text, action: Text, key: Text) -> bool {
    let Some(key) = InputKey::from_name(text(key)) else { return false };
    with(ctx, |ctx| ctx.input().unbind_key(text(context), text(action), key))
}
extern "C" fn api_input_unbind_action(ctx: Ctx, context: Text, action: Text) {
    with(ctx, |ctx| ctx.input().unbind_action(text(context), text(action)))
}
extern "C" fn api_input_add_context(ctx: Ctx, context: Text, priority: i32, ignore_held_keys: bool) {
    with(ctx, |ctx| ctx.input().add_context(text(context), priority, ignore_held_keys))
}
extern "C" fn api_input_remove_context(ctx: Ctx, context: Text) {
    with(ctx, |ctx| ctx.input().remove_context(text(context)))
}
extern "C" fn api_input_has_context(ctx: Ctx, context: Text) -> bool {
    with(ctx, |ctx| ctx.input().has_context(text(context)))
}
extern "C" fn api_input_action_value(ctx: Ctx, action: Text, out: *mut NosVec3) {
    let value = with(ctx, |ctx| ctx.input().action_value(text(action)));
    if !out.is_null() {
        // SAFETY: C++ gives a writable NosVec3.
        unsafe { *out = value.into() };
    }
}
extern "C" fn api_input_is_action_down(ctx: Ctx, action: Text) -> bool {
    with(ctx, |ctx| ctx.input().is_action_down(text(action)))
}
extern "C" fn api_input_action_started(ctx: Ctx, action: Text) -> bool {
    with(ctx, |ctx| ctx.input().action_started(text(action)))
}
extern "C" fn api_input_action_completed(ctx: Ctx, action: Text) -> bool {
    with(ctx, |ctx| ctx.input().action_completed(text(action)))
}
extern "C" fn api_input_key_count_for_action(ctx: Ctx, action: Text) -> u32 {
    with(ctx, |ctx| ctx.input().keys_for_action(text(action)).len() as u32)
}
extern "C" fn api_input_key_for_action(ctx: Ctx, action: Text, index: u32, out: *mut c_char, size: u32) -> u32 {
    let key = with(ctx, |ctx| ctx.input().keys_for_action(text(action)).get(index as usize).map(|k| k.name()));
    put_text(&key.unwrap_or_default(), out, size)
}
extern "C" fn api_input_binding_value(ctx: Ctx, context: Text, action: Text, key: Text, out: *mut NosVec3) -> bool {
    let Some(key) = InputKey::from_name(text(key)) else { return false };
    let Some(value) = with(ctx, |ctx| ctx.input().binding_value(text(context), text(action), key)) else { return false };
    if !out.is_null() {
        // SAFETY: C++ gives a writable NosVec3.
        unsafe { *out = value.into() };
    }
    true
}
extern "C" fn api_input_bind_player_key(ctx: Ctx, context: Text, action: Text, key: Text, value: NosVec3) -> bool {
    let Some(key) = InputKey::from_name(text(key)) else {
        warn!("input.bind_player_key: no key {:?}", text(key));
        return false;
    };
    with(ctx, |ctx| ctx.input().bind_player_key(text(context), text(action), key, value.into()))
}
extern "C" fn api_input_unbind_player_key(ctx: Ctx, context: Text, action: Text, value: NosVec3) -> bool {
    with(ctx, |ctx| ctx.input().unbind_player_key(text(context), text(action), value.into()))
}
extern "C" fn api_input_reset_player_key(ctx: Ctx, context: Text, action: Text, value: NosVec3) -> bool {
    with(ctx, |ctx| ctx.input().reset_player_key(text(context), text(action), value.into()))
}
extern "C" fn api_input_reset_player_keys(ctx: Ctx) {
    with(ctx, |ctx| ctx.input().reset_player_keys())
}
extern "C" fn api_input_set_mouse_captured(ctx: Ctx, captured: bool) {
    with(ctx, |ctx| ctx.input().set_mouse_captured(captured))
}
extern "C" fn api_input_is_mouse_captured(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.input().is_mouse_captured())
}
extern "C" fn api_input_key_count_just_pressed(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.input().keys_just_pressed().len() as u32)
}
extern "C" fn api_input_key_just_pressed(ctx: Ctx, index: u32, out: *mut c_char, size: u32) -> u32 {
    let key = with(ctx, |ctx| ctx.input().keys_just_pressed().get(index as usize).map(|k| k.name()));
    put_text(&key.unwrap_or_default(), out, size)
}

// events
extern "C" fn api_events_send(ctx: Ctx, to: u64, name: Text) {
    with(ctx, |ctx| entity(to).map(|to| ctx.events().send(to, text(name))));
}
extern "C" fn api_events_answered_count(ctx: Ctx, of: u64) -> u32 {
    with(ctx, |ctx| entity(of).map_or(0, |e| ctx.events().answered_by(e).len() as u32))
}
extern "C" fn api_events_answered_at(ctx: Ctx, of: u64, index: u32, out: *mut c_char, size: u32) -> u32 {
    let name = with(ctx, |ctx| entity(of).and_then(|e| ctx.events().answered_by(e).into_iter().nth(index as usize)));
    name.map_or(0, |name| put_text(&name, out, size))
}

// sound
extern "C" fn api_sound_play(ctx: Ctx, sound: Text) -> u64 {
    with(ctx, |ctx| bits(ctx.sound().play(text(sound))))
}
extern "C" fn api_sound_start(ctx: Ctx, object: u64) {
    with(ctx, |ctx| entity(object).map(|o| ctx.sound().start(o)));
}
extern "C" fn api_sound_fade_out(ctx: Ctx, what: u64, seconds: f32) {
    with(ctx, |ctx| entity(what).map(|w| ctx.sound().fade_out(w, seconds)));
}
extern "C" fn api_sound_play_with(ctx: Ctx, sound: *const NosSoundSource, place: NosSoundPlace) -> u64 {
    play_from(ctx, sound, place, 0.0, "play_with")
}
extern "C" fn api_sound_play_from(ctx: Ctx, sound: *const NosSoundSource, place: NosSoundPlace, seconds: f32) -> u64 {
    play_from(ctx, sound, place, seconds, "play_from")
}
fn play_from(ctx: Ctx, sound: *const NosSoundSource, place: NosSoundPlace, seconds: f32, called: &str) -> u64 {
    // SAFETY: C++ passes a pointer to its own NosSoundSource, or null.
    let Some(sound) = (unsafe { sound.as_ref() }) else { return 0 };
    let (Some(source), Some(place)) = (sound.source(), place.place()) else {
        with(ctx, |ctx| ctx.log().warning(&format!("sound.{called}: a shape, curve or place it doesn't know, or no object")));
        return 0;
    };
    with(ctx, |ctx| bits(ctx.sound().play_from(source, place, seconds)))
}
extern "C" fn api_sound_set_volume(ctx: Ctx, what: u64, volume: f32, seconds: f32) {
    with(ctx, |ctx| entity(what).map(|w| ctx.sound().set_volume(w, volume, seconds)));
}
extern "C" fn api_sound_is_playing(ctx: Ctx, what: u64) -> bool {
    with(ctx, |ctx| entity(what).is_some_and(|w| ctx.sound().is_playing(w)))
}
extern "C" fn api_sound_time(ctx: Ctx, what: u64) -> f32 {
    with(ctx, |ctx| entity(what).map_or(0.0, |w| ctx.sound().time(w)))
}
extern "C" fn api_sound_set_group_volume(ctx: Ctx, group: Text, volume: f32, seconds: f32) {
    with(ctx, |ctx| ctx.sound().set_group_volume(text(group), volume, seconds));
}
extern "C" fn api_sound_group_volume(ctx: Ctx, group: Text) -> f32 {
    with(ctx, |ctx| ctx.sound().group_volume(text(group)))
}

// perception
extern "C" fn api_perception_perceived(ctx: Ctx, sense: u32, out: *mut u64, max: u32) -> u32 {
    let found = with(ctx, |ctx| super::Sense::from_number(sense).map(|sense| ctx.perception().perceived(sense)).unwrap_or_default());
    put_entities(&found, out, max)
}
extern "C" fn api_perception_stimulus_of(ctx: Ctx, what: u64, sense: u32, out: *mut NosStimulus, tag: *mut c_char, size: u32) -> u32 {
    let known = with(ctx, |ctx| match (entity(what), super::Sense::from_number(sense)) {
        (Some(what), Some(sense)) => ctx.perception().stimulus_of(what, sense),
        _ => None,
    });
    let Some(known) = known else { return 0 };
    if !out.is_null() {
        // SAFETY: C++ gives a `NosStimulus` to write into, or null.
        unsafe { *out = NosStimulus::of(&known, std::ptr::null()) };
    }
    put_text(&known.tag, tag, size) + 1
}
extern "C" fn api_perception_set_sense_enabled(ctx: Ctx, sense: u32, on: bool) -> bool {
    with(ctx, |ctx| super::Sense::from_number(sense).is_some_and(|sense| ctx.perception().set_sense_enabled(sense, on)))
}
extern "C" fn api_perception_is_sense_enabled(ctx: Ctx, sense: u32) -> bool {
    with(ctx, |ctx| super::Sense::from_number(sense).is_some_and(|sense| ctx.perception().is_sense_enabled(sense)))
}
extern "C" fn api_perception_set_sight(ctx: Ctx, sight: NosSightSense) -> bool {
    with(ctx, |ctx| ctx.perception().set_sight(sight.into()))
}
extern "C" fn api_perception_sight(ctx: Ctx) -> NosSightSense {
    with(ctx, |ctx| ctx.perception().sight().into())
}
extern "C" fn api_perception_set_hearing(ctx: Ctx, hearing: NosHearingSense) -> bool {
    with(ctx, |ctx| ctx.perception().set_hearing(hearing.into()))
}
extern "C" fn api_perception_hearing(ctx: Ctx) -> NosHearingSense {
    with(ctx, |ctx| ctx.perception().hearing().into())
}
extern "C" fn api_perception_forget_all(ctx: Ctx) {
    with(ctx, |ctx| ctx.perception().forget_all())
}
extern "C" fn api_light_brightness_at(ctx: Ctx, at: NosVec3) -> f32 {
    with(ctx, |ctx| ctx.light().brightness_at(at.into()))
}

// seeing through objects, and sequences
extern "C" fn api_camera_see_through(ctx: Ctx, object: u64, seconds: f32, how: u32) {
    let how = Ease::from_index(how).unwrap_or_else(|| {
        warn!("camera: no ease {how}; linear instead");
        Ease::Linear
    });
    with(ctx, |ctx| ctx.camera().see_through(entity(object), seconds, how))
}
extern "C" fn api_camera_seen_through(ctx: Ctx) -> u64 {
    with(ctx, |ctx| bits(ctx.camera().seen_through()))
}
extern "C" fn api_sequences_play(ctx: Ctx, file: Text) -> u64 {
    with(ctx, |ctx| bits(ctx.sequences().play(text(file))))
}
extern "C" fn api_sequences_pause(ctx: Ctx, player: u64) {
    with(ctx, |ctx| entity(player).map(|p| ctx.sequences().pause(p)));
}
extern "C" fn api_sequences_resume(ctx: Ctx, player: u64) {
    with(ctx, |ctx| entity(player).map(|p| ctx.sequences().resume(p)));
}
extern "C" fn api_sequences_stop(ctx: Ctx, player: u64) {
    with(ctx, |ctx| entity(player).map(|p| ctx.sequences().stop(p)));
}
extern "C" fn api_sequences_skip_to_end(ctx: Ctx, player: u64) {
    with(ctx, |ctx| entity(player).map(|p| ctx.sequences().skip_to_end(p)));
}
extern "C" fn api_sequences_set_time(ctx: Ctx, player: u64, seconds: f32) {
    with(ctx, |ctx| entity(player).map(|p| ctx.sequences().set_time(p, seconds)));
}
extern "C" fn api_sequences_time(ctx: Ctx, player: u64) -> f32 {
    with(ctx, |ctx| entity(player).map_or(0.0, |p| ctx.sequences().time(p)))
}
extern "C" fn api_sequences_length(ctx: Ctx, player: u64) -> f32 {
    with(ctx, |ctx| entity(player).map_or(0.0, |p| ctx.sequences().length(p)))
}
extern "C" fn api_sequences_is_playing(ctx: Ctx, player: u64) -> bool {
    with(ctx, |ctx| entity(player).is_some_and(|p| ctx.sequences().is_playing(p)))
}
extern "C" fn api_sequences_is_paused(ctx: Ctx, player: u64) -> bool {
    with(ctx, |ctx| entity(player).is_some_and(|p| ctx.sequences().is_paused(p)))
}

// console
extern "C" fn api_console_add_command(ctx: Ctx, name: Text, help: Text) -> bool {
    with(ctx, |ctx| ctx.console().add_command_calling(text(name), text(help), None))
}
extern "C" fn api_console_remove_command(ctx: Ctx, name: Text) -> bool {
    with(ctx, |ctx| ctx.console().remove_command(text(name)))
}
extern "C" fn api_console_run(ctx: Ctx, line: Text) {
    with(ctx, |ctx| ctx.console().run(text(line)))
}

// files
/// C++'s text, "" for none; none if it isn't UTF-8 (so it names nothing, not
/// `assets/` itself).
fn text_or_none<'a>(p: Text) -> Option<&'a str> {
    if p.is_null() {
        return Some("");
    }
    // SAFETY: C++ passes NUL-terminated text that lives through the call.
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}
extern "C" fn api_files_load_text(ctx: Ctx, path: Text, out: *mut c_char, size: u32) -> u32 {
    let read = text_or_none(path).and_then(|path| with(ctx, |ctx| ctx.files().load_text(path)));
    // (One too long to say its length + 1 in a u32 can't be given.)
    match read.filter(|text| text.len() < u32::MAX as usize) {
        Some(text) => put_text(&text, out, size) + 1,
        None => 0,
    }
}
extern "C" fn api_files_find(ctx: Ctx, folder: Text, name: Text, subfolders: bool, out: *mut c_char, size: u32) -> u32 {
    let found = match (text_or_none(folder), text_or_none(name)) {
        (Some(folder), Some(name)) => with(ctx, |ctx| ctx.files().find(folder, name, subfolders)),
        _ => Vec::new(),
    };
    put_text(&found.join("\n"), out, size)
}

// particles
extern "C" fn api_particles_spawn_at(ctx: Ctx, system: Text, at: NosTransform) -> u64 {
    let Some(system) = text_or_none(system) else { return 0 };
    with(ctx, |ctx| bits(ctx.particles().spawn_at(system, at.into())))
}
extern "C" fn api_particles_spawn_attached(ctx: Ctx, system: Text, to: u64, point: Text, offset: NosTransform) -> u64 {
    let (Some(system), Some(point), Some(to)) = (text_or_none(system), text_or_none(point), entity(to)) else { return 0 };
    with(ctx, |ctx| bits(ctx.particles().spawn_attached(system, to, point, offset.into())))
}
extern "C" fn api_particles_activate(ctx: Ctx, particles: u64, reset: bool) {
    if let Some(particles) = entity(particles) {
        with(ctx, |ctx| ctx.particles().activate(particles, reset))
    }
}
extern "C" fn api_particles_deactivate(ctx: Ctx, particles: u64) {
    if let Some(particles) = entity(particles) {
        with(ctx, |ctx| ctx.particles().deactivate(particles))
    }
}
extern "C" fn api_particles_is_active(ctx: Ctx, particles: u64) -> bool {
    entity(particles).is_some_and(|particles| with(ctx, |ctx| ctx.particles().is_active(particles)))
}
extern "C" fn api_particles_spawn_at_with(ctx: Ctx, system: Text, at: NosTransform, auto_destroy: bool, auto_activate: bool) -> u64 {
    let Some(system) = text_or_none(system) else { return 0 };
    let options = crate::particles::ParticleSpawnOptions { auto_destroy, auto_activate };
    with(ctx, |ctx| bits(ctx.particles().spawn_at_with(system, at.into(), options)))
}
extern "C" fn api_particles_spawn_attached_with(ctx: Ctx, system: Text, to: u64, point: Text, offset: NosTransform, auto_destroy: bool, auto_activate: bool) -> u64 {
    let (Some(system), Some(point), Some(to)) = (text_or_none(system), text_or_none(point), entity(to)) else { return 0 };
    let options = crate::particles::ParticleSpawnOptions { auto_destroy, auto_activate };
    with(ctx, |ctx| bits(ctx.particles().spawn_attached_with(system, to, point, offset.into(), options)))
}
extern "C" fn api_particles_set_number(ctx: Ctx, particles: u64, name: Text, value: f32) {
    if let (Some(particles), Some(name)) = (entity(particles), text_or_none(name)) {
        with(ctx, |ctx| ctx.particles().set_number(particles, name, value))
    }
}
extern "C" fn api_particles_set_colour(ctx: Ctx, particles: u64, name: Text, colour: NosColour) {
    if let (Some(particles), Some(name)) = (entity(particles), text_or_none(name)) {
        with(ctx, |ctx| ctx.particles().set_colour(particles, name, colour.into()))
    }
}

// tables
extern "C" fn api_tables_row(ctx: Ctx, table: Text, kind: *const NosClass, row: Text) -> *const c_void {
    let (Some(table), Some(row)) = (text_or_none(table), text_or_none(row)) else { return std::ptr::null() };
    with(ctx, |ctx| {
        // SAFETY: a table of the calling library, or null.
        let kind_name = unsafe { kind.as_ref() }.map_or("", |kind| text(kind.name));
        super::tables::row_cpp(ctx, table, row, kind, kind_name).unwrap_or(std::ptr::null())
    })
}
extern "C" fn api_tables_has_row(ctx: Ctx, table: Text, row: Text) -> bool {
    let (Some(table), Some(row)) = (text_or_none(table), text_or_none(row)) else { return false };
    with(ctx, |ctx| ctx.tables().has_row(table, row))
}
extern "C" fn api_tables_row_names(ctx: Ctx, table: Text, out: *mut c_char, size: u32) -> u32 {
    let Some(table) = text_or_none(table) else { return put_text("", out, size) };
    put_text(&with(ctx, |ctx| ctx.tables().row_names(table)).join("\n"), out, size)
}

// curves
/// Writes `found` to `out` (when C++ gave one), and gives whether there was one.
fn put<T: Copy>(found: Option<T>, out: *mut T) -> bool {
    let Some(found) = found else { return false };
    if !out.is_null() {
        // SAFETY: C++ gives a writable value of the type, or null.
        unsafe { *out = found };
    }
    true
}
extern "C" fn api_curves_value(ctx: Ctx, curve: Text, time: f32, out: *mut f32) -> bool {
    let Some(curve) = text_or_none(curve) else { return false };
    put(with(ctx, |ctx| ctx.curves().value(curve, time)), out)
}
extern "C" fn api_curves_colour(ctx: Ctx, curve: Text, time: f32, out: *mut NosColour) -> bool {
    let Some(curve) = text_or_none(curve) else { return false };
    put(with(ctx, |ctx| ctx.curves().colour(curve, time)).map(NosColour::from), out)
}
extern "C" fn api_curves_vector(ctx: Ctx, curve: Text, time: f32, out: *mut NosVec3) -> bool {
    let Some(curve) = text_or_none(curve) else { return false };
    put(with(ctx, |ctx| ctx.curves().vector(curve, time)).map(NosVec3::from), out)
}
extern "C" fn api_curves_time_range(ctx: Ctx, curve: Text, first: *mut f32, last: *mut f32) -> bool {
    let Some(curve) = text_or_none(curve) else { return false };
    let Some((from, to)) = with(ctx, |ctx| ctx.curves().time_range(curve)) else { return false };
    put(Some(from), first) && put(Some(to), last)
}

// widgets
extern "C" fn api_widgets_create_on_screen(ctx: Ctx, z_order: i32) -> u64 {
    with(ctx, |ctx| ctx.widgets().create_on_screen(z_order).to_bits())
}
extern "C" fn api_widgets_add(ctx: Ctx, parent: u64, kind: u32, name: Text) -> u64 {
    let Some(kind) = WidgetType::from_index(kind) else {
        warn!("widgets.add: no widget type {kind}");
        return 0;
    };
    with(ctx, |ctx| bits(entity(parent).and_then(|p| ctx.widgets().add(p, kind, text(name)))))
}
extern "C" fn api_widgets_remove(ctx: Ctx, element: u64) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().remove(e)));
}
extern "C" fn api_widgets_find(ctx: Ctx, under: u64, name: Text) -> u64 {
    with(ctx, |ctx| bits(entity(under).and_then(|u| ctx.widgets().find(u, text(name)))))
}
extern "C" fn api_widgets_set_text(ctx: Ctx, element: u64, value: Text) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_text(e, text(value))));
}
extern "C" fn api_widgets_set_visible(ctx: Ctx, element: u64, visible: bool) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_visible(e, visible)));
}
extern "C" fn api_widgets_set_colour(ctx: Ctx, element: u64, colour: NosColour) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_colour(e, colour.into())));
}
extern "C" fn api_widgets_set_image(ctx: Ctx, element: u64, image: Text) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_image(e, text(image))));
}
extern "C" fn api_widgets_set_progress(ctx: Ctx, element: u64, value: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_progress(e, value)));
}
extern "C" fn api_widgets_set_anchor(ctx: Ctx, element: u64, anchor: u32) {
    let Some(anchor) = Anchor::from_index(anchor) else { return };
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_anchor(e, anchor)));
}
extern "C" fn api_widgets_set_position(ctx: Ctx, element: u64, x: f32, y: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_position(e, x, y)));
}
extern "C" fn api_widgets_set_size(ctx: Ctx, element: u64, width: f32, height: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_size(e, width, height)));
}
extern "C" fn api_widgets_set_alignment(ctx: Ctx, element: u64, across: u32, down: u32) {
    let (Some(across), Some(down)) = (Align::from_index(across), Align::from_index(down)) else { return };
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_alignment(e, across, down)));
}
extern "C" fn api_widgets_set_padding(ctx: Ctx, element: u64, left: f32, top: f32, right: f32, bottom: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_padding(e, left, top, right, bottom)));
}
extern "C" fn api_widgets_set_gap(ctx: Ctx, element: u64, across: f32, down: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_gap(e, across, down)));
}
extern "C" fn api_widgets_set_columns(ctx: Ctx, element: u64, columns: u32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_columns(e, columns)));
}
extern "C" fn api_widgets_set_font(ctx: Ctx, element: u64, font: Text, size: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_font(e, text(font), size)));
}
extern "C" fn api_widgets_set_text_alignment(ctx: Ctx, element: u64, align: u32) {
    let Some(align) = Align::from_index(align) else { return };
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_text_alignment(e, align)));
}
extern "C" fn api_widgets_set_shadow(ctx: Ctx, element: u64, x: f32, y: f32, colour: NosColour) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_shadow(e, x, y, colour.into())));
}
extern "C" fn api_widgets_on_clicked(ctx: Ctx, button: u64) -> bool {
    with(ctx, |ctx| {
        let me = ctx.me();
        entity(button).is_some_and(|b| crate::widget::element::bind_click(ctx.ecs, b, me, None))
    })
}
extern "C" fn api_widgets_create_on_panel(ctx: Ctx, panel: u64) -> u64 {
    with(ctx, |ctx| bits(entity(panel).and_then(|p| ctx.widgets().create_on_panel(p))))
}
extern "C" fn api_widgets_create_on_camera(ctx: Ctx, camera: u64) -> u64 {
    with(ctx, |ctx| bits(entity(camera).and_then(|c| ctx.widgets().create_on_camera(c))))
}
extern "C" fn api_widgets_aim_pointer(ctx: Ctx, start: NosVec3, end: NosVec3, ignore: *const u64, ignore_count: u32) -> u64 {
    let ignore = entities(ignore, ignore_count);
    with(ctx, |ctx| bits(ctx.widgets().aim_pointer(start.into(), end.into(), &ignore)))
}
extern "C" fn api_widgets_press_pointer(ctx: Ctx) {
    with(ctx, |ctx| ctx.widgets().press_pointer())
}
extern "C" fn api_widgets_release_pointer(ctx: Ctx) {
    with(ctx, |ctx| ctx.widgets().release_pointer())
}
extern "C" fn api_widgets_set_outline(ctx: Ctx, element: u64, size: f32, colour: NosColour) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_outline(e, size, colour.into())));
}
extern "C" fn api_widgets_set_edge(ctx: Ctx, element: u64, width: f32, colour: NosColour) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_edge(e, width, colour.into())));
}
extern "C" fn api_widgets_set_corners(ctx: Ctx, element: u64, radius: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_corners(e, radius)));
}
extern "C" fn api_widgets_set_button_colours(ctx: Ctx, button: u64, normal: NosColour, hovered: NosColour, pressed: NosColour) {
    with(ctx, |ctx| entity(button).map(|b| ctx.widgets().set_button_colours(b, normal.into(), hovered.into(), pressed.into())));
}
extern "C" fn api_widgets_set_checked(ctx: Ctx, check_box: u64, checked: bool) {
    with(ctx, |ctx| entity(check_box).map(|e| ctx.widgets().set_checked(e, checked)));
}
extern "C" fn api_widgets_is_checked(ctx: Ctx, check_box: u64) -> bool {
    with(ctx, |ctx| entity(check_box).is_some_and(|e| ctx.widgets().is_checked(e)))
}
extern "C" fn api_widgets_is_hovered(ctx: Ctx, element: u64) -> bool {
    with(ctx, |ctx| entity(element).is_some_and(|e| ctx.widgets().is_hovered(e)))
}
extern "C" fn api_widgets_set_value(ctx: Ctx, slider: u64, value: f32) {
    with(ctx, |ctx| entity(slider).map(|e| ctx.widgets().set_value(e, value)));
}
extern "C" fn api_widgets_value(ctx: Ctx, element: u64) -> f32 {
    with(ctx, |ctx| entity(element).map_or(0.0, |e| ctx.widgets().value(e)))
}
extern "C" fn api_widgets_set_range(ctx: Ctx, slider: u64, min: f32, max: f32, step: f32) {
    with(ctx, |ctx| entity(slider).map(|e| ctx.widgets().set_range(e, min, max, step)));
}
extern "C" fn api_widgets_set_hint(ctx: Ctx, text_box: u64, hint: Text) {
    with(ctx, |ctx| entity(text_box).map(|e| ctx.widgets().set_hint(e, text(hint))));
}
extern "C" fn api_widgets_set_max_length(ctx: Ctx, text_box: u64, letters: u32) {
    with(ctx, |ctx| entity(text_box).map(|e| ctx.widgets().set_max_length(e, letters)));
}
extern "C" fn api_widgets_text(ctx: Ctx, element: u64, out: *mut c_char, size: u32) -> u32 {
    let words = with(ctx, |ctx| entity(element).map(|e| ctx.widgets().text(e)).unwrap_or_default());
    put_text(&words, out, size)
}
extern "C" fn api_widgets_on_changed(ctx: Ctx, control: u64, what: u32) -> bool {
    let Some(listen) = Listen::from_index(what) else {
        warn!("widgets.on_changed: no kind of change {what}");
        return false;
    };
    with(ctx, |ctx| {
        let me = ctx.me();
        entity(control).is_some_and(|c| crate::widget::element::bind(ctx.ecs, c, me, listen, None))
    })
}
extern "C" fn api_widgets_set_opacity(ctx: Ctx, element: u64, opacity: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_opacity(e, opacity)));
}
extern "C" fn api_widgets_set_translation(ctx: Ctx, element: u64, x: f32, y: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_translation(e, x, y)));
}
extern "C" fn api_widgets_play_blink(ctx: Ctx, element: u64, every: f32, shown: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().play_blink(e, every, shown)));
}
fn ease(index: u32) -> Ease {
    Ease::from_index(index).unwrap_or_else(|| {
        warn!("widgets: no ease {index}; linear instead");
        Ease::Linear
    })
}
extern "C" fn api_widgets_play_fade(ctx: Ctx, element: u64, from: f32, to: f32, seconds: f32, how: u32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().play_fade(e, from, to, seconds, ease(how))));
}
#[allow(clippy::too_many_arguments)]
extern "C" fn api_widgets_play_move(ctx: Ctx, element: u64, from_x: f32, from_y: f32, to_x: f32, to_y: f32, seconds: f32, how: u32) {
    let (from, to) = (Vec2::new(from_x, from_y), Vec2::new(to_x, to_y));
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().play_move(e, from, to, seconds, ease(how))));
}
extern "C" fn api_widgets_stop_animations(ctx: Ctx, element: u64) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().stop_animations(e)));
}
extern "C" fn api_widgets_is_animating(ctx: Ctx, element: u64) -> bool {
    with(ctx, |ctx| entity(element).is_some_and(|e| ctx.widgets().is_animating(e)))
}
extern "C" fn api_widgets_set_model(ctx: Ctx, element: u64, model: Text) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model(e, text(model))));
}
extern "C" fn api_widgets_set_model_animation(ctx: Ctx, element: u64, clip: Text) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_animation(e, text(clip))));
}
extern "C" fn api_widgets_set_model_turn(ctx: Ctx, element: u64, yaw: f32, pitch: f32, roll: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_turn(e, yaw, pitch, roll)));
}
extern "C" fn api_widgets_model_turn(ctx: Ctx, element: u64) -> NosVec3 {
    with(ctx, |ctx| entity(element).map_or(Vec3::ZERO, |e| ctx.widgets().model_turn(e)).into())
}
extern "C" fn api_widgets_turn_model(ctx: Ctx, element: u64, yaw: f32, pitch: f32, roll: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().turn_model(e, yaw, pitch, roll)));
}
extern "C" fn api_widgets_set_model_spin(ctx: Ctx, element: u64, degrees_per_second: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_spin(e, degrees_per_second)));
}
extern "C" fn api_widgets_set_model_zoom(ctx: Ctx, element: u64, zoom: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_zoom(e, zoom)));
}
extern "C" fn api_widgets_model_zoom(ctx: Ctx, element: u64) -> f32 {
    with(ctx, |ctx| entity(element).map_or(0.0, |e| ctx.widgets().model_zoom(e)))
}
extern "C" fn api_widgets_set_model_view(ctx: Ctx, element: u64, around: f32, above: f32, lens: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_view(e, around, above, lens)));
}
extern "C" fn api_widgets_set_model_light(ctx: Ctx, element: u64, direction: NosVec3, colour: NosColour, strength: f32, ambient: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_light(e, direction.into(), colour.into(), strength, ambient)));
}
extern "C" fn api_widgets_set_model_mouse(ctx: Ctx, element: u64, turning: f32, zooming: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_mouse(e, turning, zooming)));
}
extern "C" fn api_widgets_set_model_limits(ctx: Ctx, element: u64, min_pitch: f32, max_pitch: f32, min_zoom: f32, max_zoom: f32) {
    with(ctx, |ctx| entity(element).map(|e| ctx.widgets().set_model_limits(e, min_pitch, max_pitch, min_zoom, max_zoom)));
}

// transform
extern "C" fn api_transform_get_of(ctx: Ctx, of: u64, out: *mut NosTransform) -> bool {
    let found = with(ctx, |ctx| entity(of).and_then(|e| ctx.transform().get_of(e)));
    match (found, out.is_null()) {
        (Some(transform), false) => {
            // SAFETY: C++ passes a pointer to its own NosTransform.
            unsafe { *out = transform.into() };
            true
        }
        (found, _) => found.is_some(),
    }
}
extern "C" fn api_transform_set_of(ctx: Ctx, of: u64, transform: NosTransform) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.transform().set_of(e, transform.into())))
}
extern "C" fn api_transform_teleport(ctx: Ctx, of: u64, to: NosTransform, keep_velocity: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.transform().teleport(e, to.into(), keep_velocity)))
}
extern "C" fn api_transform_distance_to(ctx: Ctx, to: u64) -> f32 {
    with(ctx, |ctx| entity(to).map_or(f32::INFINITY, |e| ctx.transform().distance_to(e)))
}
extern "C" fn api_transform_bounds_of(ctx: Ctx, of: u64, out: *mut NosBounds) -> bool {
    let Some(bounds) = with(ctx, |ctx| entity(of).and_then(|e| ctx.transform().bounds_of(e))) else { return false };
    if !out.is_null() {
        // SAFETY: C++ passes a pointer to its own NosBounds.
        unsafe { *out = NosBounds { center: bounds.center.into(), half_size: bounds.half_size.into() } };
    }
    true
}
extern "C" fn api_transform_attach(ctx: Ctx, child: u64, parent: u64, offset: NosTransform) {
    with(ctx, |ctx| {
        if let (Some(child), Some(parent)) = (entity(child), entity(parent)) {
            ctx.transform().attach(child, parent, offset.into());
        }
    });
}
extern "C" fn api_transform_detach(ctx: Ctx, child: u64) {
    with(ctx, |ctx| entity(child).map(|e| ctx.transform().detach(e)));
}
extern "C" fn api_transform_attach_to(ctx: Ctx, child: u64, parent: u64, point: Text, offset: NosTransform, rules: NosAttachRules) -> bool {
    with(ctx, |ctx| match (entity(child), entity(parent)) {
        (Some(child), Some(parent)) => ctx.transform().attach_to(child, parent, text(point), offset.into(), rules.into()),
        _ => false,
    })
}
extern "C" fn api_transform_attach_point_count(ctx: Ctx, of: u64) -> u32 {
    with(ctx, |ctx| entity(of).map_or(0, |e| ctx.transform().attach_points(e).len() as u32))
}
extern "C" fn api_transform_attach_point_at(ctx: Ctx, of: u64, index: u32, out: *mut c_char, size: u32) -> u32 {
    let name = with(ctx, |ctx| entity(of).and_then(|e| ctx.transform().attach_points(e).into_iter().nth(index as usize)));
    name.map_or(0, |name| put_text(&name, out, size))
}
extern "C" fn api_transform_attach_point(ctx: Ctx, of: u64, point: Text, out: *mut NosTransform) -> bool {
    let Some(place) = with(ctx, |ctx| entity(of).and_then(|e| ctx.transform().attach_point(e, text(point)))) else { return false };
    if !out.is_null() {
        // SAFETY: C++ passes a pointer to its own NosTransform.
        unsafe { *out = place.into() };
    }
    true
}
extern "C" fn api_transform_attach_parent(ctx: Ctx, child: u64) -> u64 {
    with(ctx, |ctx| entity(child).and_then(|e| ctx.transform().attach_parent(e)).map_or(0, Entity::to_bits))
}
extern "C" fn api_transform_attached_to(ctx: Ctx, parent: u64, out: *mut u64, max: u32) -> u32 {
    let found = with(ctx, |ctx| entity(parent).map(|e| ctx.transform().attached_to(e)).unwrap_or_default());
    put_entities(&found, out, max)
}
extern "C" fn api_transform_set_attach_lag(ctx: Ctx, child: u64, location_speed: f32, rotation_speed: f32) {
    with(ctx, |ctx| entity(child).map(|e| ctx.transform().set_attach_lag(e, location_speed, rotation_speed)));
}

// tags
extern "C" fn api_tags_has(ctx: Ctx, of: u64, tag: Text) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.tags().has(e, text(tag))))
}
extern "C" fn api_tags_count(ctx: Ctx, of: u64) -> u32 {
    with(ctx, |ctx| entity(of).map_or(0, |e| ctx.tags().all(e).len() as u32))
}
extern "C" fn api_tags_at(ctx: Ctx, of: u64, index: u32, out: *mut c_char, size: u32) -> u32 {
    let tag = with(ctx, |ctx| entity(of).and_then(|e| ctx.tags().all(e).into_iter().nth(index as usize)));
    let Some(tag) = tag else { return 0 };
    put_text(&tag, out, size)
}
extern "C" fn api_tags_add(ctx: Ctx, of: u64, tag: Text) {
    with(ctx, |ctx| entity(of).map(|e| ctx.tags().add(e, text(tag))));
}
extern "C" fn api_tags_remove(ctx: Ctx, of: u64, tag: Text) {
    with(ctx, |ctx| entity(of).map(|e| ctx.tags().remove(e, text(tag))));
}

// physics
#[allow(clippy::too_many_arguments)]
extern "C" fn api_physics_overlap_box(
    ctx: Ctx,
    center: NosVec3,
    half_size: NosVec3,
    rotation: NosQuat,
    ignore: *const u64,
    ignore_count: u32,
    out: *mut u64,
    max: u32,
) -> u32 {
    let ignore = entities(ignore, ignore_count);
    let found =
        with(ctx, |ctx| ctx.physics().overlap_box(center.into(), half_size.into(), rotation.into(), &ignore));
    put_entities(&found, out, max)
}
extern "C" fn api_physics_set_collision_enabled(ctx: Ctx, of: u64, enabled: bool) {
    with(ctx, |ctx| entity(of).map(|e| ctx.physics().set_collision_enabled(e, enabled)));
}
extern "C" fn api_physics_cast_ray(
    ctx: Ctx,
    start: NosVec3,
    end: NosVec3,
    ignore: *const u64,
    ignore_count: u32,
    out: *mut NosHit,
) -> bool {
    let ignore = entities(ignore, ignore_count);
    let hit = with(ctx, |ctx| ctx.physics().cast_ray(start.into(), end.into(), &ignore).map(|hit| NosHit::from(&hit)));
    let Some(hit) = hit else { return false };
    if !out.is_null() {
        // SAFETY: C++ passes a pointer to its own NosHit.
        unsafe { *out = hit };
    }
    true
}
#[allow(clippy::too_many_arguments)]
extern "C" fn api_physics_cast_ray_of_kind(
    ctx: Ctx,
    start: NosVec3,
    end: NosVec3,
    kind: Text,
    ignore: *const u64,
    ignore_count: u32,
    out: *mut NosHit,
) -> bool {
    let ignore = entities(ignore, ignore_count);
    let kind = match text(kind).trim() {
        "" => crate::collision::SIGHT,
        kind => kind,
    };
    let hit = with(ctx, |ctx| ctx.physics().cast_ray_of_kind(start.into(), end.into(), kind, &ignore).map(|hit| NosHit::from(&hit)));
    let Some(hit) = hit else { return false };
    if !out.is_null() {
        // SAFETY: C++ passes a pointer to its own NosHit.
        unsafe { *out = hit };
    }
    true
}
/// The path and surface type of the physics material numbered `number` for this play.
fn physics_material_named(ctx: &ActorContext, number: u32) -> (String, String) {
    let materials = ctx.ecs.get_resource::<crate::physics::material::PhysicsMaterials>();
    match materials.and_then(|materials| materials.get(number)) {
        Some((path, material)) => (path.to_owned(), material.surface_type().to_owned()),
        None => (String::new(), crate::physics::material::DEFAULT_SURFACE.to_owned()),
    }
}
extern "C" fn api_physics_material_path(ctx: Ctx, number: u32, out: *mut c_char, size: u32) -> u32 {
    put_text(&with(ctx, |ctx| physics_material_named(ctx, number).0), out, size)
}
extern "C" fn api_physics_material_surface(ctx: Ctx, number: u32, out: *mut c_char, size: u32) -> u32 {
    put_text(&with(ctx, |ctx| physics_material_named(ctx, number).1), out, size)
}
extern "C" fn api_physics_set_collision_filter(ctx: Ctx, of: u64, filter: Text) {
    with(ctx, |ctx| entity(of).map(|e| ctx.physics().set_collision_filter(e, text(filter))));
}
extern "C" fn api_physics_collision_filter_of(ctx: Ctx, of: u64, out: *mut c_char, size: u32) -> u32 {
    let name = with(ctx, |ctx| entity(of).map(|e| ctx.physics().collision_filter_of(e)).unwrap_or_default());
    put_text(&name, out, size)
}
extern "C" fn api_physics_set_collision_response(ctx: Ctx, of: u64, kind: Text, response: u32) {
    let Some(response) = CollisionResponse::from_index(response) else { return };
    with(ctx, |ctx| entity(of).map(|e| ctx.physics().set_collision_response(e, text(kind), response)));
}
extern "C" fn api_physics_collision_response_of(ctx: Ctx, of: u64, kind: Text) -> u32 {
    let response = with(ctx, |ctx| entity(of).map(|e| ctx.physics().collision_response_of(e, text(kind))));
    response.unwrap_or(CollisionResponse::Ignore).index()
}
extern "C" fn api_physics_set_overlap_events(ctx: Ctx, of: u64, on: bool) {
    with(ctx, |ctx| entity(of).map(|e| ctx.physics().set_overlap_events(e, on)));
}
extern "C" fn api_physics_overlap_events_of(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().overlap_events_of(e)))
}
extern "C" fn api_physics_set_hit_events(ctx: Ctx, of: u64, on: bool) {
    with(ctx, |ctx| entity(of).map(|e| ctx.physics().set_hit_events(e, on)));
}
extern "C" fn api_physics_hit_events_of(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().hit_events_of(e)))
}

extern "C" fn api_physics_set_volume(ctx: Ctx, of: u64, volume: *const NosVolume) {
    // SAFETY: C++ passes a pointer to its own NosVolume, or null.
    let Some(volume) = (unsafe { volume.as_ref() }).and_then(NosVolume::volume) else { return };
    with(ctx, |ctx| entity(of).map(|e| ctx.physics().set_volume(e, volume)));
}
extern "C" fn api_physics_remove_volume(ctx: Ctx, of: u64) {
    with(ctx, |ctx| entity(of).map(|e| ctx.physics().remove_volume(e)));
}
extern "C" fn api_physics_overlapping_of(ctx: Ctx, of: u64, out: *mut u64, max: u32) -> u32 {
    let found = with(ctx, |ctx| entity(of).map(|e| ctx.physics().overlapping_of(e)).unwrap_or_default());
    put_entities(&found, out, max)
}
extern "C" fn api_physics_is_overlapping_of(ctx: Ctx, of: u64, other: u64) -> bool {
    let (Some(of), Some(other)) = (entity(of), entity(other)) else { return false };
    with(ctx, |ctx| ctx.physics().overlapping_of(of).contains(&other))
}
extern "C" fn api_physics_add_force(ctx: Ctx, of: u64, force: NosVec3, accel_change: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().add_force(e, force.into(), accel_change)))
}
extern "C" fn api_physics_add_force_at(ctx: Ctx, of: u64, force: NosVec3, at: NosVec3) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().add_force_at(e, force.into(), at.into())))
}
extern "C" fn api_physics_add_impulse(ctx: Ctx, of: u64, impulse: NosVec3, velocity_change: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().add_impulse(e, impulse.into(), velocity_change)))
}
extern "C" fn api_physics_add_impulse_at(ctx: Ctx, of: u64, impulse: NosVec3, at: NosVec3) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().add_impulse_at(e, impulse.into(), at.into())))
}
extern "C" fn api_physics_add_torque(ctx: Ctx, of: u64, torque: NosVec3, accel_change: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().add_torque(e, torque.into(), accel_change)))
}
extern "C" fn api_physics_set_velocity(ctx: Ctx, of: u64, velocity: NosVec3) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().set_velocity(e, velocity.into())))
}
extern "C" fn api_physics_velocity(ctx: Ctx, of: u64) -> NosVec3 {
    with(ctx, |ctx| entity(of).map_or(Vec3::ZERO, |e| ctx.physics().velocity(e))).into()
}
extern "C" fn api_physics_set_simulating(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().set_simulating(e, on)))
}
extern "C" fn api_physics_is_simulating(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.physics().is_simulating(e)))
}

// camera
extern "C" fn api_camera_view_point(ctx: Ctx) -> NosTransform {
    with(ctx, |ctx| ctx.camera().view_point().into())
}
extern "C" fn api_camera_object(ctx: Ctx) -> u64 {
    with(ctx, |ctx| bits(ctx.camera().object()))
}
extern "C" fn api_camera_arm_object(ctx: Ctx) -> u64 {
    with(ctx, |ctx| bits(ctx.camera().arm_object()))
}
extern "C" fn api_camera_set_arm_length(ctx: Ctx, metres: f32) {
    with(ctx, |ctx| ctx.camera().set_arm_length(metres))
}
extern "C" fn api_camera_arm_length(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.camera().arm_length())
}
extern "C" fn api_camera_set_view_pitch_limits(ctx: Ctx, min: f32, max: f32) {
    with(ctx, |ctx| ctx.camera().set_view_pitch_limits(min, max))
}
extern "C" fn api_camera_view_pitch_min(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.camera().view_pitch_min())
}
extern "C" fn api_camera_view_pitch_max(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.camera().view_pitch_max())
}

// light
extern "C" fn api_light_add_spot_light(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().add_spot_light(e)))
}
extern "C" fn api_light_set_visible(ctx: Ctx, of: u64, visible: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_visible(e, visible)))
}
extern "C" fn api_light_is_visible(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().is_visible(e)))
}
extern "C" fn api_light_set_intensity(ctx: Ctx, of: u64, intensity: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_intensity(e, intensity)))
}
extern "C" fn api_light_intensity(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().intensity(e)))
}
extern "C" fn api_light_set_colour(ctx: Ctx, of: u64, colour: NosColour) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_colour(e, colour.into())))
}
extern "C" fn api_light_colour(ctx: Ctx, of: u64) -> NosColour {
    with(ctx, |ctx| entity(of).map_or(Color::NONE, |e| ctx.light().colour(e)).into())
}
extern "C" fn api_light_set_range(ctx: Ctx, of: u64, metres: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_range(e, metres)))
}
extern "C" fn api_light_range(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().range(e)))
}
extern "C" fn api_light_set_cone_angle(ctx: Ctx, of: u64, degrees: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_cone_angle(e, degrees)))
}
extern "C" fn api_light_cone_angle(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().cone_angle(e)))
}
extern "C" fn api_light_set_cast_shadows(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_cast_shadows(e, on)))
}
extern "C" fn api_light_casts_shadows(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().casts_shadows(e)))
}
extern "C" fn api_light_set_fog_glow(ctx: Ctx, of: u64, share: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_fog_glow(e, share)))
}
extern "C" fn api_light_fog_glow(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().fog_glow(e)))
}
extern "C" fn api_light_set_fades_evenly(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_fades_evenly(e, on)))
}
extern "C" fn api_light_fades_evenly(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().fades_evenly(e)))
}
extern "C" fn api_light_set_fade_curve(ctx: Ctx, of: u64, curve: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_fade_curve(e, curve)))
}
extern "C" fn api_light_fade_curve(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().fade_curve(e)))
}
extern "C" fn api_light_set_shine(ctx: Ctx, of: u64, share: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_shine(e, share)))
}
extern "C" fn api_light_shine(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().shine(e)))
}
extern "C" fn api_light_set_bounce(ctx: Ctx, of: u64, share: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_bounce(e, share)))
}
extern "C" fn api_light_bounce(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().bounce(e)))
}
extern "C" fn api_light_set_bulb_size(ctx: Ctx, of: u64, metres: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_bulb_size(e, metres)))
}
extern "C" fn api_light_bulb_size(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().bulb_size(e)))
}
extern "C" fn api_light_set_shadow_offset(ctx: Ctx, of: u64, metres: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_shadow_offset(e, metres)))
}
extern "C" fn api_light_shadow_offset(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().shadow_offset(e)))
}
extern "C" fn api_light_set_shadow_offset_on_slopes(ctx: Ctx, of: u64, pixels: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_shadow_offset_on_slopes(e, pixels)))
}
extern "C" fn api_light_shadow_offset_on_slopes(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().shadow_offset_on_slopes(e)))
}
extern "C" fn api_light_set_shadows_in_fog(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_shadows_in_fog(e, on)))
}
extern "C" fn api_light_shadows_in_fog(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().shadows_in_fog(e)))
}
extern "C" fn api_light_set_warmth(ctx: Ctx, of: u64, kelvin: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_warmth(e, kelvin)))
}
extern "C" fn api_light_warmth(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().warmth(e)))
}
extern "C" fn api_light_set_colour_from_warmth(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_colour_from_warmth(e, on)))
}
extern "C" fn api_light_colour_from_warmth(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().colour_from_warmth(e)))
}
extern "C" fn api_light_set_groups(ctx: Ctx, of: u64, one: bool, two: bool, three: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_groups(e, one, two, three)))
}
extern "C" fn api_light_in_group(ctx: Ctx, of: u64, group: i32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().in_group(e, group)))
}
extern "C" fn api_light_set_tube_length(ctx: Ctx, of: u64, metres: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|e| ctx.light().set_tube_length(e, metres)))
}
extern "C" fn api_light_tube_length(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |e| ctx.light().tube_length(e)))
}
extern "C" fn api_light_mobility(ctx: Ctx, of: u64) -> u32 {
    with(ctx, |ctx| entity(of).map_or(0, |e| ctx.light().mobility(e).index()))
}

// sky
extern "C" fn api_sky_set_time_of_day(ctx: Ctx, hours: f32) -> bool {
    with(ctx, |ctx| ctx.sky().set_time_of_day(hours))
}
extern "C" fn api_sky_time_of_day(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.sky().time_of_day().unwrap_or(-1.0))
}
extern "C" fn api_sky_set_wind_strength(ctx: Ctx, strength: f32) {
    with(ctx, |ctx| ctx.sky().set_wind_strength(strength))
}
extern "C" fn api_sky_wind_strength(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.sky().wind_strength())
}
extern "C" fn api_sky_set_wind_direction(ctx: Ctx, towards: NosVec3) -> bool {
    with(ctx, |ctx| ctx.sky().set_wind_direction(towards.into()))
}
extern "C" fn api_sky_wind_direction(ctx: Ctx) -> NosVec3 {
    with(ctx, |ctx| ctx.sky().wind_direction().into())
}

// screen
extern "C" fn api_screen_set_draw_mode(ctx: Ctx, mode: u32) {
    if let Some(mode) = DrawMode::from_index(mode) {
        with(ctx, |ctx| ctx.screen().set_draw_mode(mode));
    }
}
extern "C" fn api_screen_draw_mode(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.screen().draw_mode().index())
}
extern "C" fn api_screen_set_show_flag(ctx: Ctx, flag: u32, on: bool) {
    if let Some(flag) = ShowFlag::from_index(flag) {
        with(ctx, |ctx| ctx.screen().set_show_flag(flag, on));
    }
}
extern "C" fn api_screen_show_flag(ctx: Ctx, flag: u32) -> bool {
    ShowFlag::from_index(flag).is_some_and(|flag| with(ctx, |ctx| ctx.screen().show_flag(flag)))
}
extern "C" fn api_screen_add_effect(ctx: Ctx, camera: u64, shader: Text, weight: f32) -> bool {
    with(ctx, |ctx| entity(camera).is_some_and(|c| ctx.screen().add_effect(c, text(shader), weight)))
}
extern "C" fn api_screen_remove_effect(ctx: Ctx, camera: u64, shader: Text) -> bool {
    with(ctx, |ctx| entity(camera).is_some_and(|c| ctx.screen().remove_effect(c, text(shader))))
}
extern "C" fn api_screen_set_effect_value(ctx: Ctx, camera: u64, shader: Text, name: Text, value: f32) -> bool {
    with(ctx, |ctx| entity(camera).is_some_and(|c| ctx.screen().set_effect_value(c, text(shader), text(name), value)))
}
extern "C" fn api_screen_effect_value(ctx: Ctx, camera: u64, shader: Text, name: Text) -> f32 {
    with(ctx, |ctx| entity(camera).map_or(0.0, |c| ctx.screen().effect_value(c, text(shader), text(name))))
}
extern "C" fn api_screen_set_effect_vector(ctx: Ctx, camera: u64, shader: Text, name: Text, value: NosVec4) -> bool {
    with(ctx, |ctx| entity(camera).is_some_and(|c| ctx.screen().set_effect_vector(c, text(shader), text(name), value.into())))
}
extern "C" fn api_screen_effect_vector(ctx: Ctx, camera: u64, shader: Text, name: Text) -> NosVec4 {
    with(ctx, |ctx| entity(camera).map_or(Vec4::ZERO, |c| ctx.screen().effect_vector(c, text(shader), text(name))).into())
}
extern "C" fn api_screen_set_picture_value(ctx: Ctx, camera: u64, setting: u32, value: f32) -> bool {
    let Some(setting) = PictureSetting::from_index(setting) else { return false };
    with(ctx, |ctx| entity(camera).is_some_and(|c| ctx.screen().set_picture_value(c, setting, value)))
}
extern "C" fn api_screen_reset_picture_value(ctx: Ctx, camera: u64, setting: u32) -> bool {
    let Some(setting) = PictureSetting::from_index(setting) else { return false };
    with(ctx, |ctx| entity(camera).is_some_and(|c| ctx.screen().reset_picture_value(c, setting)))
}
extern "C" fn api_screen_picture_value(ctx: Ctx, camera: u64, setting: u32) -> f32 {
    let Some(setting) = PictureSetting::from_index(setting) else { return 0.0 };
    with(ctx, |ctx| entity(camera).map_or(0.0, |c| ctx.screen().picture_value(c, setting)))
}

// log
extern "C" fn api_log_write(ctx: Ctx, level: u32, message: Text) {
    let level = match level {
        0 => LogLevel::Info,
        1 => LogLevel::Warning,
        _ => LogLevel::Error,
    };
    with(ctx, |ctx| ctx.log().write(level, text(message)));
}

extern "C" fn api_motion_add_input(ctx: Ctx, direction: NosVec3, scale: f32) {
    with(ctx, |ctx| ctx.motion().add_input(direction.into(), scale))
}
extern "C" fn api_motion_control_rotation(ctx: Ctx) -> NosQuat {
    with(ctx, |ctx| ctx.motion().control_rotation().into())
}
extern "C" fn api_motion_add_yaw_input(ctx: Ctx, radians: f32) {
    with(ctx, |ctx| ctx.motion().add_yaw_input(radians))
}
extern "C" fn api_motion_add_pitch_input(ctx: Ctx, radians: f32) {
    with(ctx, |ctx| ctx.motion().add_pitch_input(radians))
}
extern "C" fn api_nav_move_to(ctx: Ctx, place: NosVec3, within: f32) -> u32 {
    with(ctx, |ctx| ctx.nav().move_to(place.into(), within) as u32)
}
extern "C" fn api_nav_move_to_object(ctx: Ctx, goal: u64, within: f32) -> u32 {
    with(ctx, |ctx| match entity(goal) {
        Some(goal) => ctx.nav().move_to_object(goal, within) as u32,
        None => MoveResult::Failed as u32,
    })
}
extern "C" fn api_nav_stop(ctx: Ctx) {
    with(ctx, |ctx| ctx.nav().stop())
}
extern "C" fn api_nav_find_path(ctx: Ctx, from: NosVec3, to: NosVec3, out: *mut NosVec3, max: u32) -> u32 {
    let path = with(ctx, |ctx| ctx.nav().find_path(from.into(), to.into()));
    if !out.is_null() && path.len() <= max as usize {
        for (i, point) in path.iter().enumerate() {
            // SAFETY: C++ gives room for `max` points at `out`.
            unsafe { *out.add(i) = (*point).into() };
        }
    }
    path.len() as u32
}
/// Puts `found` in `out` (if it's given): whether there was one.
fn put_point(found: Option<Vec3>, out: *mut NosVec3) -> bool {
    let Some(found) = found else { return false };
    if !out.is_null() {
        // SAFETY: C++ gives a writable NosVec3.
        unsafe { *out = found.into() };
    }
    true
}
extern "C" fn api_nav_project_point(ctx: Ctx, point: NosVec3, extent: NosVec3, out: *mut NosVec3) -> bool {
    put_point(with(ctx, |ctx| ctx.nav().project_point(point.into(), extent.into())), out)
}
extern "C" fn api_nav_random_point(ctx: Ctx, origin: NosVec3, radius: f32, out: *mut NosVec3) -> bool {
    put_point(with(ctx, |ctx| ctx.nav().random_point(origin.into(), radius)), out)
}
extern "C" fn api_nav_is_building(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.nav().is_building())
}
extern "C" fn api_nav_set_affects_navigation(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.nav().set_affects_navigation(of, on)))
}
extern "C" fn api_nav_affects_navigation(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.nav().affects_navigation(of)))
}
extern "C" fn api_nav_pause(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.nav().pause())
}
extern "C" fn api_nav_resume(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.nav().resume())
}
extern "C" fn api_nav_move_status(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.nav().move_status() as u32)
}
extern "C" fn api_nav_set_navigation_link(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.nav().set_navigation_link(of, on)))
}
extern "C" fn api_nav_is_navigation_link(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.nav().is_navigation_link(of)))
}
extern "C" fn api_nav_links_on_path(ctx: Ctx, from: NosVec3, to: NosVec3, out: *mut u64, max: u32) -> u32 {
    let links = with(ctx, |ctx| ctx.nav().links_on_path(from.into(), to.into()));
    if !out.is_null() && links.len() <= max as usize {
        for (i, link) in links.iter().enumerate() {
            // SAFETY: C++ gives room for `max` entities at `out`.
            unsafe { *out.add(i) = link.to_bits() };
        }
    }
    links.len() as u32
}
extern "C" fn api_movement_max_walk_speed_of(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |of| ctx.movement().max_walk_speed_of(of)))
}
extern "C" fn api_movement_set_max_walk_speed_of(ctx: Ctx, of: u64, speed: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.movement().set_max_walk_speed_of(of, speed)))
}
extern "C" fn api_movement_velocity_of(ctx: Ctx, of: u64) -> NosVec3 {
    with(ctx, |ctx| entity(of).map_or(Vec3::ZERO, |of| ctx.movement().velocity_of(of))).into()
}
extern "C" fn api_movement_floor_of(ctx: Ctx, of: u64, out: *mut NosHit) -> bool {
    let floor = with(ctx, |ctx| entity(of).and_then(|of| ctx.movement().floor_of(of)).map(|floor| NosHit::from(&floor)));
    let Some(floor) = floor else { return false };
    if !out.is_null() {
        // SAFETY: C++ passes a pointer to its own NosHit.
        unsafe { *out = floor };
    }
    true
}
extern "C" fn api_movement_jump(ctx: Ctx) {
    with(ctx, |ctx| ctx.movement().jump())
}
extern "C" fn api_movement_stop_jumping(ctx: Ctx) {
    with(ctx, |ctx| ctx.movement().stop_jumping())
}
extern "C" fn api_movement_set_orient_to_movement(ctx: Ctx, on: bool) {
    with(ctx, |ctx| ctx.movement().set_orient_to_movement(on))
}
extern "C" fn api_movement_orient_to_movement(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.movement().orient_to_movement())
}
extern "C" fn api_sight_has_line_to(ctx: Ctx, target: u64) -> bool {
    with(ctx, |ctx| entity(target).is_some_and(|t| ctx.sight().has_line_to(t)))
}
extern "C" fn api_sight_has_line_from(ctx: Ctx, from: NosVec3, target: u64) -> bool {
    with(ctx, |ctx| entity(target).is_some_and(|t| ctx.sight().has_line_from(from.into(), t)))
}
extern "C" fn api_hearing_emit(ctx: Ctx, maker: u64, at: NosVec3, loudness: f32, max_range: f32, tag: Text) {
    with(ctx, |ctx| {
        let maker = entity(maker).unwrap_or(ctx.me());
        ctx.hearing().emit_by(maker, at.into(), loudness, max_range, text(tag));
    })
}
extern "C" fn api_hearing_set_range(ctx: Ctx, of: u64, range: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.hearing().set_range(of, range)))
}
extern "C" fn api_hearing_range(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |of| ctx.hearing().range(of)))
}
extern "C" fn api_hearing_set_through_walls(ctx: Ctx, of: u64, amount: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.hearing().set_through_walls(of, amount)))
}
extern "C" fn api_hearing_through_walls(ctx: Ctx, of: u64) -> f32 {
    with(ctx, |ctx| entity(of).map_or(1.0, |of| ctx.hearing().through_walls(of)))
}
extern "C" fn api_rendering_was_drawn_of(ctx: Ctx, of: u64, within: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().was_drawn_of(of, within)))
}
extern "C" fn api_rendering_set_cast_shadows(ctx: Ctx, of: u64, on: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().set_cast_shadows(of, on)))
}
extern "C" fn api_rendering_casts_shadows(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().casts_shadows(of)))
}
extern "C" fn api_rendering_set_visible(ctx: Ctx, of: u64, visible: bool, with_attached: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().set_visible(of, visible, with_attached)))
}
extern "C" fn api_rendering_is_visible(ctx: Ctx, of: u64) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().is_visible(of)))
}
extern "C" fn api_rendering_set_light_groups(ctx: Ctx, of: u64, one: bool, two: bool, three: bool) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().set_light_groups(of, one, two, three)))
}
extern "C" fn api_rendering_in_light_group(ctx: Ctx, of: u64, group: i32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().in_light_group(of, group)))
}
extern "C" fn api_rendering_set_material(ctx: Ctx, of: u64, slot: Text, material: Text) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().set_material(of, &text(slot), &text(material))))
}
extern "C" fn api_rendering_material_of(ctx: Ctx, of: u64, slot: Text, out: *mut c_char, size: u32) -> u32 {
    let material = with(ctx, |ctx| entity(of).map(|of| ctx.rendering().material_of(of, &text(slot))).unwrap_or_default());
    put_text(&material, out, size)
}
extern "C" fn api_rendering_material_slot_at(ctx: Ctx, of: u64, index: u32, out: *mut c_char, size: u32) -> u32 {
    let slot = with(ctx, |ctx| entity(of).and_then(|of| ctx.rendering().material_slots(of).into_iter().nth(index as usize)));
    let Some(slot) = slot else { return 0 };
    put_text(&slot, out, size)
}
extern "C" fn api_rendering_set_material_number(ctx: Ctx, of: u64, slot: Text, name: Text, value: f32) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().set_material_number(of, &text(slot), &text(name), value)))
}
extern "C" fn api_rendering_material_number(ctx: Ctx, of: u64, slot: Text, name: Text) -> f32 {
    with(ctx, |ctx| entity(of).map_or(0.0, |of| ctx.rendering().material_number(of, &text(slot), &text(name))))
}
extern "C" fn api_rendering_set_material_colour(ctx: Ctx, of: u64, slot: Text, name: Text, colour: NosColour) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().set_material_colour(of, &text(slot), &text(name), colour.into())))
}
extern "C" fn api_rendering_material_colour(ctx: Ctx, of: u64, slot: Text, name: Text) -> NosColour {
    with(ctx, |ctx| entity(of).map_or(Color::NONE, |of| ctx.rendering().material_colour(of, &text(slot), &text(name))).into())
}
extern "C" fn api_rendering_set_material_texture(ctx: Ctx, of: u64, slot: Text, name: Text, texture: Text) -> bool {
    with(ctx, |ctx| entity(of).is_some_and(|of| ctx.rendering().set_material_texture(of, &text(slot), &text(name), &text(texture))))
}
extern "C" fn api_rendering_material_texture(ctx: Ctx, of: u64, slot: Text, name: Text, out: *mut c_char, size: u32) -> u32 {
    let texture = with(ctx, |ctx| entity(of).map(|of| ctx.rendering().material_texture(of, &text(slot), &text(name))).unwrap_or_default());
    put_text(&texture, out, size)
}

// timers: the C++ header keeps each timer's function and is told its handle
// in the class's `on_timer`.
extern "C" fn api_timers_after(ctx: Ctx, seconds: f32) -> u64 {
    with(ctx, |ctx| ctx.timers().set(seconds, false, None).0)
}
extern "C" fn api_timers_every(ctx: Ctx, seconds: f32) -> u64 {
    with(ctx, |ctx| ctx.timers().set(seconds, true, None).0)
}
extern "C" fn api_timers_cancel(ctx: Ctx, handle: u64) {
    with(ctx, |ctx| ctx.timers().cancel(TimerHandle(handle)))
}
extern "C" fn api_timers_is_active(ctx: Ctx, handle: u64) -> bool {
    with(ctx, |ctx| ctx.timers().is_active(TimerHandle(handle)))
}
extern "C" fn api_timers_remaining(ctx: Ctx, handle: u64) -> f32 {
    with(ctx, |ctx| ctx.timers().remaining(TimerHandle(handle)).unwrap_or(-1.0))
}

// routines: the C++ header keeps each step's function and is told the
// routine's handle and the step's number in the class's `on_routine_step`.
extern "C" fn api_routines_start(ctx: Ctx, steps: *const NosRoutineStep, count: u32) -> u64 {
    with(ctx, |ctx| {
        let kinds: Option<Vec<StepKind>> = slice(steps, count).iter().map(NosRoutineStep::kind).collect();
        match kinds {
            Some(kinds) => ctx.routines().start_steps(kinds, None).0,
            None => {
                ctx.log().warning("routines.start: a step of a kind there's none of; not started");
                0
            }
        }
    })
}
extern "C" fn api_routines_cancel(ctx: Ctx, handle: u64) {
    with(ctx, |ctx| ctx.routines().cancel(RoutineHandle(handle)))
}
extern "C" fn api_routines_cancel_all(ctx: Ctx) {
    with(ctx, |ctx| ctx.routines().cancel_all())
}
extern "C" fn api_routines_is_active(ctx: Ctx, handle: u64) -> bool {
    with(ctx, |ctx| ctx.routines().is_active(RoutineHandle(handle)))
}

// settings
extern "C" fn api_settings_set_screen_resolution(ctx: Ctx, size: NosUVec2) {
    with(ctx, |ctx| ctx.settings().set_screen_resolution(size.into()))
}
extern "C" fn api_settings_screen_resolution(ctx: Ctx) -> NosUVec2 {
    with(ctx, |ctx| ctx.settings().screen_resolution().into())
}
extern "C" fn api_settings_desktop_resolution(ctx: Ctx) -> NosUVec2 {
    with(ctx, |ctx| ctx.settings().desktop_resolution().into())
}
extern "C" fn api_settings_supported_resolutions(ctx: Ctx, out: *mut NosUVec2, max: u32) -> u32 {
    let found = with(ctx, |ctx| ctx.settings().supported_resolutions());
    if !out.is_null() {
        for (i, size) in found.iter().take(max as usize).enumerate() {
            // SAFETY: C++ gives room for `max` sizes at `out`.
            unsafe { *out.add(i) = (*size).into() };
        }
    }
    found.len() as u32
}
extern "C" fn api_settings_set_window_mode(ctx: Ctx, mode: u32) {
    if let Some(mode) = WindowMode::from_index(mode) {
        with(ctx, |ctx| ctx.settings().set_window_mode(mode))
    }
}
extern "C" fn api_settings_window_mode(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.settings().window_mode().index())
}
extern "C" fn api_settings_set_frame_rate_limit(ctx: Ctx, fps: f32) {
    with(ctx, |ctx| ctx.settings().set_frame_rate_limit(fps))
}
extern "C" fn api_settings_frame_rate_limit(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.settings().frame_rate_limit())
}
extern "C" fn api_settings_set_vsync_enabled(ctx: Ctx, on: bool) {
    with(ctx, |ctx| ctx.settings().set_vsync_enabled(on))
}
extern "C" fn api_settings_vsync_enabled(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.settings().vsync_enabled())
}
extern "C" fn api_settings_set_render_scale(ctx: Ctx, scale: f32) {
    with(ctx, |ctx| ctx.settings().set_render_scale(scale))
}
extern "C" fn api_settings_render_scale(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.settings().render_scale())
}
extern "C" fn api_settings_set_tone_mapping_enabled(ctx: Ctx, on: bool) {
    with(ctx, |ctx| ctx.settings().set_tone_mapping_enabled(on))
}
extern "C" fn api_settings_tone_mapping_enabled(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.settings().tone_mapping_enabled())
}
extern "C" fn api_settings_set_bloom_quality(ctx: Ctx, quality: u32) {
    if let Some(quality) = EffectQuality::from_index(quality) {
        with(ctx, |ctx| ctx.settings().set_bloom_quality(quality))
    }
}
extern "C" fn api_settings_bloom_quality(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.settings().bloom_quality().index())
}
extern "C" fn api_settings_set_ambient_occlusion_quality(ctx: Ctx, quality: u32) {
    if let Some(quality) = EffectQuality::from_index(quality) {
        with(ctx, |ctx| ctx.settings().set_ambient_occlusion_quality(quality))
    }
}
extern "C" fn api_settings_ambient_occlusion_quality(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.settings().ambient_occlusion_quality().index())
}
extern "C" fn api_settings_set_volumetric_fog_quality(ctx: Ctx, quality: u32) {
    if let Some(quality) = EffectQuality::from_index(quality) {
        with(ctx, |ctx| ctx.settings().set_volumetric_fog_quality(quality))
    }
}
extern "C" fn api_settings_volumetric_fog_quality(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.settings().volumetric_fog_quality().index())
}
extern "C" fn api_settings_set_material_quality(ctx: Ctx, quality: u32) {
    if let Some(quality) = MaterialQuality::from_index(quality) {
        with(ctx, |ctx| ctx.settings().set_material_quality(quality))
    }
}
extern "C" fn api_settings_material_quality(ctx: Ctx) -> u32 {
    with(ctx, |ctx| ctx.settings().material_quality().index())
}
extern "C" fn api_settings_apply(ctx: Ctx) {
    with(ctx, |ctx| ctx.settings().apply())
}
extern "C" fn api_settings_save(ctx: Ctx) -> bool {
    with(ctx, |ctx| ctx.settings().save())
}
extern "C" fn api_settings_reset_to_defaults(ctx: Ctx) {
    with(ctx, |ctx| ctx.settings().reset_to_defaults())
}
extern "C" fn api_settings_set_master_volume(ctx: Ctx, volume: f32) {
    with(ctx, |ctx| ctx.settings().set_master_volume(volume))
}
extern "C" fn api_settings_master_volume(ctx: Ctx) -> f32 {
    with(ctx, |ctx| ctx.settings().master_volume())
}
extern "C" fn api_settings_set_sound_group_volume(ctx: Ctx, group: Text, volume: f32) {
    with(ctx, |ctx| ctx.settings().set_sound_group_volume(text(group), volume))
}
extern "C" fn api_settings_sound_group_volume(ctx: Ctx, group: Text) -> f32 {
    with(ctx, |ctx| ctx.settings().sound_group_volume(text(group)))
}
extern "C" fn api_settings_set_number(ctx: Ctx, name: Text, value: f32) {
    with(ctx, |ctx| ctx.settings().set_number(text(name), value))
}
extern "C" fn api_settings_number(ctx: Ctx, name: Text, default: f32) -> f32 {
    with(ctx, |ctx| ctx.settings().number(text(name), default))
}
extern "C" fn api_settings_set_flag(ctx: Ctx, name: Text, on: bool) {
    with(ctx, |ctx| ctx.settings().set_flag(text(name), on))
}
extern "C" fn api_settings_flag(ctx: Ctx, name: Text, default: bool) -> bool {
    with(ctx, |ctx| ctx.settings().flag(text(name), default))
}
extern "C" fn api_settings_set_text(ctx: Ctx, name: Text, value: Text) {
    with(ctx, |ctx| ctx.settings().set_text(text(name), text(value)))
}
extern "C" fn api_settings_text(ctx: Ctx, name: Text, default: Text, out: *mut c_char, size: u32) -> u32 {
    put_text(&with(ctx, |ctx| ctx.settings().text(text(name), text(default))), out, size)
}

/// Gives C++ the data asset at `path` of the kind `kind`: its values in `data`,
/// its path in `out`.
fn put_data(ctx: &ActorContext, kind: *const NosClass, path: &str, data: *mut *const c_void, out: *mut c_char, size: u32) -> u32 {
    let found = ctx.ecs.get_resource::<super::DataAssets>().and_then(|assets| assets.cpp_data(path, kind));
    if !data.is_null() {
        // SAFETY: C++ gives room for one pointer at `data`.
        unsafe { *data = found.unwrap_or(std::ptr::null()) };
    }
    put_text(if found.is_some() { path } else { "" }, out, size)
}

extern "C" fn api_data_get(ctx: Ctx, kind: *const NosClass, name: Text, data: *mut *const c_void, out: *mut c_char, size: u32) -> u32 {
    with(ctx, |ctx| {
        // SAFETY: a table of the calling library, or null.
        let kind_name = unsafe { kind.as_ref() }.map_or("", |kind| text(kind.name));
        let path = super::data::find_cpp(ctx, text(name), kind, kind_name);
        put_data(ctx, kind, &path, data, out, size)
    })
}

extern "C" fn api_data_count(ctx: Ctx, kind: *const NosClass) -> u32 {
    with(ctx, |ctx| super::data::all_cpp(ctx, kind).count() as u32)
}

extern "C" fn api_data_at(ctx: Ctx, kind: *const NosClass, index: u32, data: *mut *const c_void, out: *mut c_char, size: u32) -> u32 {
    with(ctx, |ctx| {
        let path = super::data::all_cpp(ctx, kind).nth(index as usize).cloned().unwrap_or_default();
        put_data(ctx, kind, &path, data, out, size)
    })
}

// components
extern "C" fn api_components_get(ctx: Ctx, of: u64, its_class: *mut *const NosClass) -> *const c_void {
    with(ctx, |ctx| {
        // Only of the same library: another's classes are built apart, and may not
        // lie in memory as the asking one thinks.
        let asking = ctx.ecs.get::<CppActor>(ctx.entity).map(|asking| &asking.0.class);
        let found = entity(of).and_then(|of| ctx.ecs.get::<CppActor>(of));
        let found = found.filter(|found| asking.is_some_and(|asking| asking.same_library(&found.0.class)));
        if !its_class.is_null() {
            // SAFETY: C++ gives room for one pointer at `its_class`.
            unsafe { *its_class = found.map_or(std::ptr::null(), |found| found.0.class.table) };
        }
        found.map_or(std::ptr::null(), |found| found.0.ptr)
    })
}

extern "C" fn api_components_find(ctx: Ctx, of: u64, name: Text) -> u64 {
    with(ctx, |ctx| bits(entity(of).and_then(|of| ctx.components().find(of, text(name)))))
}
extern "C" fn api_components_list(ctx: Ctx, of: u64, out: *mut u64, max: u32) -> u32 {
    let found = with(ctx, |ctx| entity(of).map(|of| ctx.components().list(of)).unwrap_or_default());
    put_entities(&found, out, max)
}
extern "C" fn api_components_owner_of(ctx: Ctx, component: u64) -> u64 {
    with(ctx, |ctx| bits(entity(component).and_then(|component| ctx.components().owner_of(component))))
}
extern "C" fn api_components_name_of(ctx: Ctx, component: u64, out: *mut c_char, size: u32) -> u32 {
    let name = with(ctx, |ctx| entity(component).map(|component| ctx.components().name_of(component)).unwrap_or_default());
    put_text(&name, out, size)
}
extern "C" fn api_components_add(ctx: Ctx, of: u64, kind: Text, name: Text, at: NosTransform) -> u64 {
    with(ctx, |ctx| bits(entity(of).and_then(|of| ctx.components().add(of, text(kind), text(name), at.into()))))
}
extern "C" fn api_components_remove(ctx: Ctx, component: u64) -> bool {
    with(ctx, |ctx| entity(component).is_some_and(|component| ctx.components().remove(component)))
}
extern "C" fn api_components_attach_to(ctx: Ctx, component: u64, parent: u64, point: Text, offset: NosTransform, rules: NosAttachRules) -> bool {
    with(ctx, |ctx| match (entity(component), entity(parent)) {
        (Some(component), Some(parent)) => ctx.components().attach_to(component, parent, text(point), offset.into(), rules.into()),
        _ => false,
    })
}
extern "C" fn api_components_detach(ctx: Ctx, component: u64) {
    with(ctx, |ctx| entity(component).map(|component| ctx.components().detach(component)));
}
extern "C" fn api_components_attach_parent(ctx: Ctx, component: u64) -> u64 {
    with(ctx, |ctx| bits(entity(component).and_then(|component| ctx.components().attach_parent(component))))
}

// game and saves
extern "C" fn api_game_set_flag(ctx: Ctx, name: Text, on: bool) {
    with(ctx, |ctx| ctx.game().set_flag(text(name), on))
}
extern "C" fn api_game_flag(ctx: Ctx, name: Text) -> bool {
    with(ctx, |ctx| ctx.game().flag(text(name)))
}
extern "C" fn api_game_set_count(ctx: Ctx, name: Text, value: i32) {
    with(ctx, |ctx| ctx.game().set_count(text(name), value))
}
extern "C" fn api_game_count(ctx: Ctx, name: Text) -> i32 {
    with(ctx, |ctx| ctx.game().count(text(name)))
}
extern "C" fn api_game_add_to_count(ctx: Ctx, name: Text, amount: i32) -> i32 {
    with(ctx, |ctx| ctx.game().add_to_count(text(name), amount))
}
extern "C" fn api_game_clear(ctx: Ctx) {
    with(ctx, |ctx| ctx.game().clear())
}
extern "C" fn api_game_set_number(ctx: Ctx, name: Text, value: f32) {
    with(ctx, |ctx| ctx.game().set_number(text(name), value))
}
extern "C" fn api_game_number(ctx: Ctx, name: Text) -> f32 {
    with(ctx, |ctx| ctx.game().number(text(name)))
}
extern "C" fn api_game_set_text(ctx: Ctx, name: Text, value: Text) {
    with(ctx, |ctx| ctx.game().set_text(text(name), text(value)))
}
extern "C" fn api_game_text(ctx: Ctx, name: Text, out: *mut c_char, size: u32) -> u32 {
    put_text(&with(ctx, |ctx| ctx.game().text(text(name))), out, size)
}
extern "C" fn api_saves_save(ctx: Ctx, slot: Text) -> bool {
    with(ctx, |ctx| ctx.saves().save(text(slot)))
}
extern "C" fn api_saves_load(ctx: Ctx, slot: Text) -> bool {
    with(ctx, |ctx| ctx.saves().load(text(slot)))
}
extern "C" fn api_saves_exists(ctx: Ctx, slot: Text) -> bool {
    with(ctx, |ctx| ctx.saves().exists(text(slot)))
}
extern "C" fn api_saves_remove(ctx: Ctx, slot: Text) -> bool {
    with(ctx, |ctx| ctx.saves().remove(text(slot)))
}

// animation
extern "C" fn api_animation_set_states(ctx: Ctx, model: u64, file: Text) -> bool {
    // (Not "", which takes them off.)
    // SAFETY: C++ passes NUL-terminated text that lives through the call.
    let file = if file.is_null() { Some("") } else { unsafe { CStr::from_ptr(file) }.to_str().ok() };
    with(ctx, |ctx| match (entity(model), file) {
        (Some(model), Some(file)) => ctx.animation().set_states(model, file),
        _ => false,
    })
}
extern "C" fn api_animation_states(ctx: Ctx, model: u64, out: *mut c_char, size: u32) -> u32 {
    let file = with(ctx, |ctx| entity(model).map(|model| ctx.animation().states(model)).unwrap_or_default());
    put_text(&file, out, size)
}
extern "C" fn api_animation_state(ctx: Ctx, model: u64, out: *mut c_char, size: u32) -> u32 {
    let state = with(ctx, |ctx| entity(model).map(|model| ctx.animation().state(model)).unwrap_or_default());
    put_text(&state, out, size)
}
extern "C" fn api_animation_time_in_state(ctx: Ctx, model: u64) -> f32 {
    with(ctx, |ctx| entity(model).map_or(0.0, |model| ctx.animation().time_in_state(model)))
}
extern "C" fn api_animation_set_number(ctx: Ctx, model: u64, name: Text, value: f32) {
    with(ctx, |ctx| entity(model).map(|model| ctx.animation().set_number(model, text(name), value)));
}
extern "C" fn api_animation_number(ctx: Ctx, model: u64, name: Text) -> f32 {
    with(ctx, |ctx| entity(model).map_or(0.0, |model| ctx.animation().number(model, text(name))))
}
extern "C" fn api_animation_set_flag(ctx: Ctx, model: u64, name: Text, on: bool) {
    with(ctx, |ctx| entity(model).map(|model| ctx.animation().set_flag(model, text(name), on)));
}
extern "C" fn api_animation_flag(ctx: Ctx, model: u64, name: Text) -> bool {
    with(ctx, |ctx| entity(model).is_some_and(|model| ctx.animation().flag(model, text(name))))
}

static API: NosApi = NosApi {
    version: NOS_API_VERSION,
    self_entity: api_self_entity,
    world_delta_seconds: api_world_delta_seconds,
    world_time_seconds: api_world_time_seconds,
    world_set_paused: api_world_set_paused,
    world_is_paused: api_world_is_paused,
    world_set_gravity: api_world_set_gravity,
    world_gravity: api_world_gravity,
    world_set_time_scale: api_world_set_time_scale,
    world_time_scale: api_world_time_scale,
    world_find: api_world_find,
    world_player_pawn: api_world_player_pawn,
    world_game_rules: api_world_game_rules,
    world_hud: api_world_hud,
    world_name_of: api_world_name_of,
    world_load_level: api_world_load_level,
    world_level: api_world_level,
    world_start_level: api_world_start_level,
    world_quit: api_world_quit,
    world_keep_across_levels: api_world_keep_across_levels,
    world_is_kept_across_levels: api_world_is_kept_across_levels,
    world_is_loading_level: api_world_is_loading_level,
    world_level_loading_progress: api_world_level_loading_progress,
    world_despawn: api_world_despawn,
    world_all_with_tag: api_world_all_with_tag,
    world_spawn: api_world_spawn,
    world_spawn_prefab: api_world_spawn_prefab,
    input_is_down: api_input_is_down,
    input_just_pressed: api_input_just_pressed,
    input_set_mode: api_input_set_mode,
    input_mode: api_input_mode,
    input_set_mouse_cursor_visible: api_input_set_mouse_cursor_visible,
    input_is_mouse_cursor_visible: api_input_is_mouse_cursor_visible,
    input_release_held_keys: api_input_release_held_keys,
    input_bind_key: api_input_bind_key,
    input_unbind_key: api_input_unbind_key,
    input_unbind_action: api_input_unbind_action,
    input_add_context: api_input_add_context,
    input_remove_context: api_input_remove_context,
    input_has_context: api_input_has_context,
    input_action_value: api_input_action_value,
    input_is_action_down: api_input_is_action_down,
    input_action_started: api_input_action_started,
    input_action_completed: api_input_action_completed,
    input_key_count_for_action: api_input_key_count_for_action,
    input_key_for_action: api_input_key_for_action,
    input_binding_value: api_input_binding_value,
    input_bind_player_key: api_input_bind_player_key,
    input_unbind_player_key: api_input_unbind_player_key,
    input_reset_player_key: api_input_reset_player_key,
    input_reset_player_keys: api_input_reset_player_keys,
    input_set_mouse_captured: api_input_set_mouse_captured,
    input_is_mouse_captured: api_input_is_mouse_captured,
    input_key_count_just_pressed: api_input_key_count_just_pressed,
    input_key_just_pressed: api_input_key_just_pressed,
    events_send: api_events_send,
    events_answered_count: api_events_answered_count,
    events_answered_at: api_events_answered_at,
    sound_play: api_sound_play,
    sound_start: api_sound_start,
    sound_fade_out: api_sound_fade_out,
    sound_play_with: api_sound_play_with,
    widgets_create_on_screen: api_widgets_create_on_screen,
    widgets_add: api_widgets_add,
    widgets_remove: api_widgets_remove,
    widgets_find: api_widgets_find,
    widgets_set_text: api_widgets_set_text,
    widgets_set_visible: api_widgets_set_visible,
    widgets_set_colour: api_widgets_set_colour,
    widgets_set_image: api_widgets_set_image,
    widgets_set_progress: api_widgets_set_progress,
    widgets_set_anchor: api_widgets_set_anchor,
    widgets_set_position: api_widgets_set_position,
    widgets_set_size: api_widgets_set_size,
    widgets_set_alignment: api_widgets_set_alignment,
    widgets_set_padding: api_widgets_set_padding,
    widgets_set_gap: api_widgets_set_gap,
    widgets_set_columns: api_widgets_set_columns,
    widgets_set_font: api_widgets_set_font,
    widgets_set_shadow: api_widgets_set_shadow,
    widgets_set_text_alignment: api_widgets_set_text_alignment,
    widgets_on_clicked: api_widgets_on_clicked,
    widgets_create_on_panel: api_widgets_create_on_panel,
    widgets_create_on_camera: api_widgets_create_on_camera,
    widgets_aim_pointer: api_widgets_aim_pointer,
    widgets_press_pointer: api_widgets_press_pointer,
    widgets_release_pointer: api_widgets_release_pointer,
    widgets_set_outline: api_widgets_set_outline,
    widgets_set_edge: api_widgets_set_edge,
    widgets_set_corners: api_widgets_set_corners,
    widgets_set_button_colours: api_widgets_set_button_colours,
    widgets_set_checked: api_widgets_set_checked,
    widgets_is_checked: api_widgets_is_checked,
    widgets_is_hovered: api_widgets_is_hovered,
    widgets_set_value: api_widgets_set_value,
    widgets_value: api_widgets_value,
    widgets_set_range: api_widgets_set_range,
    widgets_set_hint: api_widgets_set_hint,
    widgets_set_max_length: api_widgets_set_max_length,
    widgets_text: api_widgets_text,
    widgets_on_changed: api_widgets_on_changed,
    widgets_set_opacity: api_widgets_set_opacity,
    widgets_set_translation: api_widgets_set_translation,
    widgets_play_blink: api_widgets_play_blink,
    widgets_play_fade: api_widgets_play_fade,
    widgets_play_move: api_widgets_play_move,
    widgets_stop_animations: api_widgets_stop_animations,
    widgets_is_animating: api_widgets_is_animating,
    widgets_set_model: api_widgets_set_model,
    widgets_set_model_animation: api_widgets_set_model_animation,
    widgets_set_model_turn: api_widgets_set_model_turn,
    widgets_model_turn: api_widgets_model_turn,
    widgets_turn_model: api_widgets_turn_model,
    widgets_set_model_spin: api_widgets_set_model_spin,
    widgets_set_model_zoom: api_widgets_set_model_zoom,
    widgets_model_zoom: api_widgets_model_zoom,
    widgets_set_model_view: api_widgets_set_model_view,
    widgets_set_model_light: api_widgets_set_model_light,
    widgets_set_model_mouse: api_widgets_set_model_mouse,
    widgets_set_model_limits: api_widgets_set_model_limits,
    transform_get_of: api_transform_get_of,
    transform_set_of: api_transform_set_of,
    transform_teleport: api_transform_teleport,
    transform_distance_to: api_transform_distance_to,
    transform_bounds_of: api_transform_bounds_of,
    transform_attach: api_transform_attach,
    transform_detach: api_transform_detach,
    transform_attach_to: api_transform_attach_to,
    transform_attach_point_count: api_transform_attach_point_count,
    transform_attach_point_at: api_transform_attach_point_at,
    transform_attach_point: api_transform_attach_point,
    transform_attach_parent: api_transform_attach_parent,
    transform_attached_to: api_transform_attached_to,
    transform_set_attach_lag: api_transform_set_attach_lag,
    tags_has: api_tags_has,
    tags_count: api_tags_count,
    tags_at: api_tags_at,
    tags_add: api_tags_add,
    tags_remove: api_tags_remove,
    physics_overlap_box: api_physics_overlap_box,
    physics_set_collision_enabled: api_physics_set_collision_enabled,
    physics_cast_ray: api_physics_cast_ray,
    physics_cast_ray_of_kind: api_physics_cast_ray_of_kind,
    physics_set_collision_filter: api_physics_set_collision_filter,
    physics_collision_filter_of: api_physics_collision_filter_of,
    physics_set_collision_response: api_physics_set_collision_response,
    physics_collision_response_of: api_physics_collision_response_of,
    physics_set_overlap_events: api_physics_set_overlap_events,
    physics_overlap_events_of: api_physics_overlap_events_of,
    physics_set_hit_events: api_physics_set_hit_events,
    physics_hit_events_of: api_physics_hit_events_of,
    physics_set_volume: api_physics_set_volume,
    physics_remove_volume: api_physics_remove_volume,
    physics_overlapping_of: api_physics_overlapping_of,
    physics_is_overlapping_of: api_physics_is_overlapping_of,
    physics_add_force: api_physics_add_force,
    physics_add_force_at: api_physics_add_force_at,
    physics_add_impulse: api_physics_add_impulse,
    physics_add_impulse_at: api_physics_add_impulse_at,
    physics_add_torque: api_physics_add_torque,
    physics_set_velocity: api_physics_set_velocity,
    physics_velocity: api_physics_velocity,
    physics_is_simulating: api_physics_is_simulating,
    physics_set_simulating: api_physics_set_simulating,
    camera_view_point: api_camera_view_point,
    camera_object: api_camera_object,
    camera_arm_object: api_camera_arm_object,
    camera_set_arm_length: api_camera_set_arm_length,
    camera_arm_length: api_camera_arm_length,
    camera_set_view_pitch_limits: api_camera_set_view_pitch_limits,
    camera_view_pitch_min: api_camera_view_pitch_min,
    camera_view_pitch_max: api_camera_view_pitch_max,
    light_add_spot_light: api_light_add_spot_light,
    light_set_visible: api_light_set_visible,
    light_is_visible: api_light_is_visible,
    light_set_intensity: api_light_set_intensity,
    light_intensity: api_light_intensity,
    light_set_colour: api_light_set_colour,
    light_colour: api_light_colour,
    light_set_range: api_light_set_range,
    light_range: api_light_range,
    light_set_cone_angle: api_light_set_cone_angle,
    light_cone_angle: api_light_cone_angle,
    light_set_cast_shadows: api_light_set_cast_shadows,
    light_casts_shadows: api_light_casts_shadows,
    light_set_fog_glow: api_light_set_fog_glow,
    light_fog_glow: api_light_fog_glow,
    light_set_fades_evenly: api_light_set_fades_evenly,
    light_fades_evenly: api_light_fades_evenly,
    light_set_fade_curve: api_light_set_fade_curve,
    light_fade_curve: api_light_fade_curve,
    light_set_shine: api_light_set_shine,
    light_shine: api_light_shine,
    light_set_bounce: api_light_set_bounce,
    light_bounce: api_light_bounce,
    light_set_bulb_size: api_light_set_bulb_size,
    light_bulb_size: api_light_bulb_size,
    light_set_shadow_offset: api_light_set_shadow_offset,
    light_shadow_offset: api_light_shadow_offset,
    light_set_shadow_offset_on_slopes: api_light_set_shadow_offset_on_slopes,
    light_shadow_offset_on_slopes: api_light_shadow_offset_on_slopes,
    light_set_shadows_in_fog: api_light_set_shadows_in_fog,
    light_shadows_in_fog: api_light_shadows_in_fog,
    light_set_warmth: api_light_set_warmth,
    light_warmth: api_light_warmth,
    light_set_colour_from_warmth: api_light_set_colour_from_warmth,
    light_colour_from_warmth: api_light_colour_from_warmth,
    light_set_groups: api_light_set_groups,
    light_in_group: api_light_in_group,
    light_set_tube_length: api_light_set_tube_length,
    light_tube_length: api_light_tube_length,
    light_mobility: api_light_mobility,
    sky_set_time_of_day: api_sky_set_time_of_day,
    sky_time_of_day: api_sky_time_of_day,
    sky_set_wind_strength: api_sky_set_wind_strength,
    sky_wind_strength: api_sky_wind_strength,
    sky_set_wind_direction: api_sky_set_wind_direction,
    sky_wind_direction: api_sky_wind_direction,
    screen_set_draw_mode: api_screen_set_draw_mode,
    screen_draw_mode: api_screen_draw_mode,
    screen_set_show_flag: api_screen_set_show_flag,
    screen_show_flag: api_screen_show_flag,
    screen_add_effect: api_screen_add_effect,
    screen_remove_effect: api_screen_remove_effect,
    screen_set_effect_value: api_screen_set_effect_value,
    screen_effect_value: api_screen_effect_value,
    screen_set_effect_vector: api_screen_set_effect_vector,
    screen_effect_vector: api_screen_effect_vector,
    screen_set_picture_value: api_screen_set_picture_value,
    screen_reset_picture_value: api_screen_reset_picture_value,
    screen_picture_value: api_screen_picture_value,
    log_write: api_log_write,
    motion_add_input: api_motion_add_input,
    motion_control_rotation: api_motion_control_rotation,
    motion_add_yaw_input: api_motion_add_yaw_input,
    motion_add_pitch_input: api_motion_add_pitch_input,
    nav_move_to: api_nav_move_to,
    nav_move_to_object: api_nav_move_to_object,
    nav_stop: api_nav_stop,
    nav_find_path: api_nav_find_path,
    nav_project_point: api_nav_project_point,
    nav_random_point: api_nav_random_point,
    nav_is_building: api_nav_is_building,
    nav_set_affects_navigation: api_nav_set_affects_navigation,
    nav_affects_navigation: api_nav_affects_navigation,
    nav_pause: api_nav_pause,
    nav_resume: api_nav_resume,
    nav_move_status: api_nav_move_status,
    nav_set_navigation_link: api_nav_set_navigation_link,
    nav_is_navigation_link: api_nav_is_navigation_link,
    nav_links_on_path: api_nav_links_on_path,
    movement_max_walk_speed_of: api_movement_max_walk_speed_of,
    movement_set_max_walk_speed_of: api_movement_set_max_walk_speed_of,
    movement_velocity_of: api_movement_velocity_of,
    movement_jump: api_movement_jump,
    movement_stop_jumping: api_movement_stop_jumping,
    movement_set_orient_to_movement: api_movement_set_orient_to_movement,
    movement_orient_to_movement: api_movement_orient_to_movement,
    sight_has_line_to: api_sight_has_line_to,
    sight_has_line_from: api_sight_has_line_from,
    rendering_was_drawn_of: api_rendering_was_drawn_of,
    rendering_set_cast_shadows: api_rendering_set_cast_shadows,
    rendering_casts_shadows: api_rendering_casts_shadows,
    rendering_set_visible: api_rendering_set_visible,
    rendering_is_visible: api_rendering_is_visible,
    rendering_set_light_groups: api_rendering_set_light_groups,
    rendering_in_light_group: api_rendering_in_light_group,
    rendering_set_material: api_rendering_set_material,
    rendering_material_of: api_rendering_material_of,
    rendering_material_slot_at: api_rendering_material_slot_at,
    rendering_set_material_number: api_rendering_set_material_number,
    rendering_material_number: api_rendering_material_number,
    rendering_set_material_colour: api_rendering_set_material_colour,
    rendering_material_colour: api_rendering_material_colour,
    rendering_set_material_texture: api_rendering_set_material_texture,
    rendering_material_texture: api_rendering_material_texture,
    timers_after: api_timers_after,
    timers_every: api_timers_every,
    timers_cancel: api_timers_cancel,
    timers_is_active: api_timers_is_active,
    timers_remaining: api_timers_remaining,
    routines_start: api_routines_start,
    routines_cancel: api_routines_cancel,
    routines_cancel_all: api_routines_cancel_all,
    routines_is_active: api_routines_is_active,
    settings_set_screen_resolution: api_settings_set_screen_resolution,
    settings_screen_resolution: api_settings_screen_resolution,
    settings_desktop_resolution: api_settings_desktop_resolution,
    settings_supported_resolutions: api_settings_supported_resolutions,
    settings_set_window_mode: api_settings_set_window_mode,
    settings_window_mode: api_settings_window_mode,
    settings_set_frame_rate_limit: api_settings_set_frame_rate_limit,
    settings_frame_rate_limit: api_settings_frame_rate_limit,
    settings_set_vsync_enabled: api_settings_set_vsync_enabled,
    settings_vsync_enabled: api_settings_vsync_enabled,
    settings_set_render_scale: api_settings_set_render_scale,
    settings_render_scale: api_settings_render_scale,
    settings_set_tone_mapping_enabled: api_settings_set_tone_mapping_enabled,
    settings_tone_mapping_enabled: api_settings_tone_mapping_enabled,
    settings_set_bloom_quality: api_settings_set_bloom_quality,
    settings_bloom_quality: api_settings_bloom_quality,
    settings_set_ambient_occlusion_quality: api_settings_set_ambient_occlusion_quality,
    settings_ambient_occlusion_quality: api_settings_ambient_occlusion_quality,
    settings_set_volumetric_fog_quality: api_settings_set_volumetric_fog_quality,
    settings_volumetric_fog_quality: api_settings_volumetric_fog_quality,
    settings_set_material_quality: api_settings_set_material_quality,
    settings_material_quality: api_settings_material_quality,
    settings_apply: api_settings_apply,
    settings_save: api_settings_save,
    settings_reset_to_defaults: api_settings_reset_to_defaults,
    settings_set_master_volume: api_settings_set_master_volume,
    settings_master_volume: api_settings_master_volume,
    settings_set_sound_group_volume: api_settings_set_sound_group_volume,
    settings_sound_group_volume: api_settings_sound_group_volume,
    settings_set_number: api_settings_set_number,
    settings_number: api_settings_number,
    settings_set_flag: api_settings_set_flag,
    settings_flag: api_settings_flag,
    settings_set_text: api_settings_set_text,
    settings_text: api_settings_text,
    data_get: api_data_get,
    data_count: api_data_count,
    data_at: api_data_at,
    components_get: api_components_get,
    components_find: api_components_find,
    components_list: api_components_list,
    components_owner_of: api_components_owner_of,
    components_name_of: api_components_name_of,
    components_add: api_components_add,
    components_remove: api_components_remove,
    components_attach_to: api_components_attach_to,
    components_detach: api_components_detach,
    components_attach_parent: api_components_attach_parent,
    game_set_flag: api_game_set_flag,
    game_flag: api_game_flag,
    game_set_count: api_game_set_count,
    game_count: api_game_count,
    game_add_to_count: api_game_add_to_count,
    game_clear: api_game_clear,
    game_set_number: api_game_set_number,
    game_number: api_game_number,
    game_set_text: api_game_set_text,
    game_text: api_game_text,
    saves_save: api_saves_save,
    saves_load: api_saves_load,
    saves_exists: api_saves_exists,
    saves_remove: api_saves_remove,
    animation_set_states: api_animation_set_states,
    animation_states: api_animation_states,
    animation_state: api_animation_state,
    animation_time_in_state: api_animation_time_in_state,
    animation_set_number: api_animation_set_number,
    animation_number: api_animation_number,
    animation_set_flag: api_animation_set_flag,
    animation_flag: api_animation_flag,
    hearing_emit: api_hearing_emit,
    hearing_set_range: api_hearing_set_range,
    hearing_range: api_hearing_range,
    hearing_set_through_walls: api_hearing_set_through_walls,
    hearing_through_walls: api_hearing_through_walls,
    sound_play_from: api_sound_play_from,
    sound_set_volume: api_sound_set_volume,
    sound_is_playing: api_sound_is_playing,
    sound_time: api_sound_time,
    sound_set_group_volume: api_sound_set_group_volume,
    sound_group_volume: api_sound_group_volume,
    perception_perceived: api_perception_perceived,
    perception_stimulus_of: api_perception_stimulus_of,
    perception_set_sense_enabled: api_perception_set_sense_enabled,
    perception_is_sense_enabled: api_perception_is_sense_enabled,
    perception_set_sight: api_perception_set_sight,
    perception_sight: api_perception_sight,
    perception_set_hearing: api_perception_set_hearing,
    perception_hearing: api_perception_hearing,
    perception_forget_all: api_perception_forget_all,
    light_brightness_at: api_light_brightness_at,
    camera_see_through: api_camera_see_through,
    camera_seen_through: api_camera_seen_through,
    sequences_play: api_sequences_play,
    sequences_pause: api_sequences_pause,
    sequences_resume: api_sequences_resume,
    sequences_stop: api_sequences_stop,
    sequences_skip_to_end: api_sequences_skip_to_end,
    sequences_set_time: api_sequences_set_time,
    sequences_time: api_sequences_time,
    sequences_length: api_sequences_length,
    sequences_is_playing: api_sequences_is_playing,
    sequences_is_paused: api_sequences_is_paused,
    console_add_command: api_console_add_command,
    console_remove_command: api_console_remove_command,
    console_run: api_console_run,
    files_load_text: api_files_load_text,
    files_find: api_files_find,
    particles_spawn_at: api_particles_spawn_at,
    particles_spawn_attached: api_particles_spawn_attached,
    particles_activate: api_particles_activate,
    particles_deactivate: api_particles_deactivate,
    particles_is_active: api_particles_is_active,
    particles_spawn_at_with: api_particles_spawn_at_with,
    particles_spawn_attached_with: api_particles_spawn_attached_with,
    particles_set_number: api_particles_set_number,
    particles_set_colour: api_particles_set_colour,
    tables_row: api_tables_row,
    tables_has_row: api_tables_has_row,
    tables_row_names: api_tables_row_names,
    curves_value: api_curves_value,
    curves_colour: api_curves_colour,
    curves_vector: api_curves_vector,
    curves_time_range: api_curves_time_range,
    physics_material_path: api_physics_material_path,
    physics_material_surface: api_physics_material_surface,
    movement_floor_of: api_movement_floor_of,
};

// --- C++ objects in the world ---

/// A class table from C++, and the library it's in, kept loaded by this (none
/// for classes built into the program, which live as long as it).
#[derive(Clone)]
pub(crate) struct ClassRef {
    table: *const NosClass,
    library: Option<Arc<super::cpp_game::OpenLibrary>>,
}

// SAFETY: a class table is constant data and functions, kept alive by `library`.
unsafe impl Send for ClassRef {}
unsafe impl Sync for ClassRef {}

impl ClassRef {
    fn get(&self) -> &NosClass {
        // SAFETY: a table the game handed over, alive while its library is,
        // which `self` keeps loaded.
        unsafe { &*self.table }
    }

    /// Both in one game library, or both built into the program.
    fn same_library(&self, other: &Self) -> bool {
        match (&self.library, &other.library) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        }
    }
}

/// One C++ object, deleted with its last handle.
struct Object {
    class: ClassRef,
    ptr: *mut c_void,
}

// SAFETY: actors only run in exclusive systems, one call at a time.
unsafe impl Send for Object {}
unsafe impl Sync for Object {}

impl Drop for Object {
    fn drop(&mut self) {
        // Before `class` lets its library go.
        (self.class.get().destroy)(self.ptr);
    }
}

/// The values of one data asset whose kind is C++: an object of the kind's
/// struct, which the game's code reads where it is.
pub(crate) struct CppData(Object);

impl CppData {
    /// One with the kind's defaults.
    pub(crate) fn new(kind: &ClassRef) -> Result<Self, String> {
        let ptr = (kind.get().create)();
        if ptr.is_null() {
            return Err("its C++ constructor threw an exception".to_string());
        }
        Ok(Self(Object { class: kind.clone(), ptr }))
    }

    /// The table of its kind.
    pub(crate) fn table(&self) -> *const NosClass {
        self.0.class.table
    }

    pub(crate) fn ptr(&self) -> *const c_void {
        self.0.ptr
    }

    /// Gives each of its fields its value in `values`, else its default in `list`.
    pub(crate) fn fill(&self, list: &super::FieldList, values: &std::collections::BTreeMap<String, Value>, assets: &super::DataAssets) {
        let table = self.0.class.get();
        for (i, field) in fields(table).iter().enumerate() {
            let name = text(field.name);
            let Some(value) = values.get(name).or_else(|| list.default_of(name)) else { continue };
            if let Err(why) = set_field(table, self.0.ptr, i, value, Some(assets)) {
                warn!("{}: {why}", text(table.name));
            }
        }
    }
}

/// The C++ object of an actor whose class is C++.
#[derive(Component, Clone)]
pub struct CppActor(Arc<Object>);

impl CppActor {
    /// The class's name.
    pub fn class(&self) -> &str {
        text(self.0.class.get().name)
    }
}

fn call_cpp(world: &mut World, e: Entity, call: Call) {
    if world.get_entity(e).map_or(true, |e| e.contains::<Disabled>()) {
        return;
    }
    // A handle of its own, so the object stays alive even if the call
    // removes it from the entity.
    let Some(object) = world.get::<CppActor>(e).map(|a| a.0.clone()) else {
        return;
    };
    let class = object.class.get();
    let mut actor_ctx = ActorContext { ecs: world, entity: e };
    let mut ctx = NosContext {
        api: &API,
        inner: &mut actor_ctx as *mut ActorContext as *mut c_void,
    };
    let (ptr, ctx) = (object.ptr, &mut ctx as *mut NosContext);
    match call {
        Call::Begin => (class.on_begin)(ptr, ctx),
        Call::Event(name, from) => {
            let name = CString::new(name).unwrap_or_default();
            (class.on_event)(ptr, ctx, name.as_ptr(), from.to_bits());
        }
        Call::Tick(dt) => (class.on_tick)(ptr, ctx, dt),
        Call::End => (class.on_end)(ptr, ctx),
        Call::MoveDone(how) => (class.on_move_done)(ptr, ctx, how as u32),
        Call::MoveReachedLink(link) => (class.on_move_reached_link)(ptr, ctx, link.to_bits()),
        Call::Timer(handle, _) => (class.on_timer)(ptr, ctx, handle.0),
        Call::OverlapBegin(other) => (class.on_overlap_begin)(ptr, ctx, other.to_bits()),
        Call::OverlapEnd(other) => (class.on_overlap_end)(ptr, ctx, other.to_bits()),
        Call::ComponentOverlapBegin(component, other) => (class.on_component_overlap_begin)(ptr, ctx, component.to_bits(), other.to_bits()),
        Call::ComponentOverlapEnd(component, other) => (class.on_component_overlap_end)(ptr, ctx, component.to_bits(), other.to_bits()),
        Call::Hit { other, hit, impulse } => (class.on_hit)(ptr, ctx, other.to_bits(), &NosHit::from(hit), impulse),
        Call::FellOutOfLevel => (class.on_fell_out_of_level)(ptr, ctx),
        Call::NoiseHeard(noise) => {
            let tag = CString::new(noise.tag.as_str()).unwrap_or_default();
            let heard = NosNoise { at: noise.at.into(), loudness: noise.loudness, maker: noise.maker.to_bits(), tag: tag.as_ptr() };
            (class.on_noise_heard)(ptr, ctx, &heard);
        }
        Call::PerceptionChanged(stimulus) => {
            let tag = CString::new(stimulus.tag.as_str()).unwrap_or_default();
            (class.on_perception_changed)(ptr, ctx, &NosStimulus::of(stimulus, tag.as_ptr()));
        }
        Call::SequenceFinished(player) => (class.on_sequence_finished)(ptr, ctx, player.to_bits()),
        Call::Subtitle(line) => {
            let words = CString::new(line.text.as_str()).unwrap_or_default();
            let told = NosSubtitle { text: words.as_ptr(), seconds: line.seconds, voice: bits(line.voice), speaker: bits(line.speaker) };
            (class.on_subtitle)(ptr, ctx, &told);
        }
        Call::Clicked(button, _) => (class.on_clicked)(ptr, ctx, button.to_bits()),
        Call::ConsoleCommand(name, words, _) => {
            let name = CString::new(name).unwrap_or_default();
            let words: Vec<CString> = words.iter().map(|w| CString::new(w.as_str()).unwrap_or_default()).collect();
            let pointers: Vec<*const c_char> = words.iter().map(|w| w.as_ptr()).collect();
            (class.on_console_command)(ptr, ctx, name.as_ptr(), pointers.as_ptr(), pointers.len() as u32);
        }
        Call::RoutineStep(handle, index, _, done) => done.set((class.on_routine_step)(ptr, ctx, handle.0, index as u32)),
        Call::Changed(control, says, _) => {
            let (what, number, words, how) = match says {
                WidgetSays::Changed(WidgetValue::Checked(checked)) => (0, if *checked { 1.0 } else { 0.0 }, "", 0),
                WidgetSays::Changed(WidgetValue::Number(value)) => (1, *value, "", 0),
                WidgetSays::Changed(WidgetValue::Text(text)) => (2, 0.0, text.as_str(), 0),
                WidgetSays::Committed(text, how) => (3, 0.0, text.as_str(), *how as u32),
                WidgetSays::Clicked => return,
            };
            let words = CString::new(words).unwrap_or_default();
            (class.on_changed)(ptr, ctx, control.to_bits(), what, number, words.as_ptr(), how);
        }
    }
}

const DRIVER: Driver = Driver {
    call: call_cpp,
    ticks: |world, e| world.get::<CppActor>(e).is_some_and(|a| a.0.class.get().ticks),
    ticks_when_paused: |world, e| world.get::<CppActor>(e).is_some_and(|a| a.0.class.get().ticks_when_paused),
    remove: |entity| {
        entity.remove::<CppActor>();
    },
};

fn run_cpp_actors(world: &mut World, actors: &mut QueryState<(Entity, Has<Begun>), With<CppActor>>) {
    let actors: Vec<_> = actors.iter(world).collect();
    for (e, has_begun) in actors {
        run_actor(world, e, has_begun, &DRIVER);
    }
}

fn end_cpp_actor(world: &mut World, e: Entity) {
    end_actor_with(world, e, &DRIVER);
}

fn end_all_cpp_actors(world: &mut World, actors: &mut QueryState<Entity, With<CppActor>>) {
    let actors: Vec<Entity> = actors.iter(world).collect();
    for e in actors {
        end_cpp_actor(world, e);
    }
}

// --- Fields ---

fn fields(class: &NosClass) -> &[NosField] {
    if class.fields.is_null() || class.field_count == 0 {
        return &[];
    }
    // SAFETY: the table says how many fields it points to.
    unsafe { std::slice::from_raw_parts(class.fields, class.field_count as usize) }
}

fn get_field(class: &NosClass, object: *mut c_void, index: usize) -> Value {
    let mut value = NosValue::NONE;
    (class.get_field)(object, index as u32, &mut value);
    let kind = fields(class)[index].kind;
    if kind & NOS_ARRAY == 0 {
        return value_of(kind, &value);
    }
    let items = if value.items.is_null() || value.count == 0 {
        &[][..]
    } else {
        // SAFETY: C++ gives `count` values at `items`, kept until its next call.
        unsafe { std::slice::from_raw_parts(value.items, value.count as usize) }
    };
    Value::Seq(items.iter().map(|item| value_of(kind & !NOS_ARRAY, item)).collect())
}

/// One value of `kind` (not an array) as levels save it.
fn value_of(kind: u32, value: &NosValue) -> Value {
    match kind {
        // As Rust saves an f32: 0.1, not 0.10000000149.
        NOS_FLOAT => Value::Number(Number::new(
            format!("{:?}", value.number as f32).parse::<f64>().unwrap_or(0.0),
        )),
        NOS_INT => Value::Number(Number::Integer(value.number as i64)),
        NOS_BOOL => Value::Bool(value.boolean),
        // C++ keeps the object, not its name: a class's default is none.
        NOS_OBJECT => Value::String(String::new()),
        // The same: no object's name, but the event.
        NOS_EVENT_CALL => super::event_call::saved("", text(value.text)),
        NOS_ROW_REF => super::row_ref::saved(text(value.text), text(value.row)),
        _ => Value::String(text(value.text).to_owned()),
    }
}

/// The kind of a field's elements, if it's an array of a kind the engine knows.
fn array_kind(kind: u32) -> Option<super::FieldKind> {
    use super::FieldKind;
    match kind {
        k if k == NOS_ARRAY | NOS_FLOAT => Some(FieldKind::Float),
        k if k == NOS_ARRAY | NOS_INT => Some(FieldKind::Int),
        k if k == NOS_ARRAY | NOS_BOOL => Some(FieldKind::Bool),
        k if k == NOS_ARRAY | NOS_TEXT => Some(FieldKind::Text),
        k if k == NOS_ARRAY | NOS_OBJECT => Some(FieldKind::Object),
        k if k == NOS_ARRAY | NOS_DATA_REF => Some(FieldKind::Data),
        k if k == NOS_ARRAY | NOS_EVENT_CALL => Some(FieldKind::EventCall),
        k if k == NOS_ARRAY | NOS_ROW_REF => Some(FieldKind::Row),
        _ => None,
    }
}

fn set_field(
    class: &NosClass,
    object: *mut c_void,
    index: usize,
    value: &Value,
    assets: Option<&super::DataAssets>,
) -> Result<(), String> {
    let field = &fields(class)[index];
    let name = text(field.name);
    let wrong = || format!("{name}: {value:?} is the wrong kind of value");
    // The texts handed over, alive until C++ has copied them.
    let mut held = Vec::new();
    let mut out = NosValue::NONE;
    let items;
    // A data asset by its path: its values, if it's of the field's kind.
    let data = |path: &str| assets?.cpp_data(path, field.data_kind()?);
    if field.kind & NOS_ARRAY != 0 {
        let Value::Seq(values) = value else { return Err(wrong()) };
        let kind = field.kind & !NOS_ARRAY;
        items = values
            .iter()
            .map(|item| value_for(kind, item, &mut held, &data).ok_or_else(wrong))
            .collect::<Result<Vec<_>, _>>()?;
        (out.items, out.count) = (items.as_ptr(), items.len() as u32);
    } else {
        out = value_for(field.kind, value, &mut held, &data).ok_or_else(wrong)?;
    }
    (class.set_field)(object, index as u32, &out);
    Ok(())
}

/// `value` as one value of `kind` (not an array) for C++, a text kept in `held`;
/// `data` finding a data asset's values by its path; nothing if it's the wrong kind.
fn value_for(
    kind: u32,
    value: &Value,
    held: &mut Vec<CString>,
    data: &dyn Fn(&str) -> Option<*const c_void>,
) -> Option<NosValue> {
    let mut out = NosValue::NONE;
    match (kind, value) {
        (NOS_FLOAT | NOS_INT, Value::Number(n)) => out.number = n.into_f64(),
        (NOS_BOOL, Value::Bool(b)) => out.boolean = *b,
        (NOS_TEXT, Value::String(s)) => {
            // Moving a CString keeps its bytes where they are.
            held.push(CString::new(s.as_str()).ok()?);
            out.text = held.last()?.as_ptr();
        }
        (NOS_DATA_REF, Value::String(path)) => {
            held.push(CString::new(path.as_str()).ok()?);
            out.text = held.last()?.as_ptr();
            out.data = data(path).unwrap_or(std::ptr::null());
        }
        // A name, as levels save it (not looked for: none), or the object the
        // engine found for it (`object_ref::find_objects`).
        (NOS_OBJECT, Value::String(_) | Value::Map(_)) => {
            let found: super::ObjectRef = value.clone().into_rust().ok()?;
            held.push(CString::new(found.name()).ok()?);
            out.text = held.last()?.as_ptr();
            out.entity = found.get().map_or(0, Entity::to_bits);
        }
        // Its object as the engine found it (or none), and the event's name.
        (NOS_EVENT_CALL, Value::Map(_)) => {
            let call: super::EventCall = value.clone().into_rust().ok()?;
            held.push(CString::new(call.event).ok()?);
            out.text = held.last()?.as_ptr();
            out.entity = call.object.get().map_or(0, Entity::to_bits);
        }
        // The table's path and the row's name, C++ reading the row with `tables.row`.
        (NOS_ROW_REF, Value::Map(_)) => {
            let at: super::RowRef = super::RowRef::read(value)?;
            held.push(CString::new(at.table).ok()?);
            out.text = held.last()?.as_ptr();
            held.push(CString::new(at.row).ok()?);
            out.row = held.last()?.as_ptr();
        }
        _ => return None,
    }
    Some(out)
}

// --- Registering ---

/// What a C++ game hands the engine: its classes. Made by `NOS_GAME_CLASSES`
/// in `actor.hpp`.
pub type CppGameEntry = unsafe extern "C" fn(count: *mut u32) -> *const *const NosClass;

pub trait CppAppExt {
    /// Makes every class of a C++ game available to levels and the editor,
    /// like [`super::ActorAppExt::add_actor`] does for one Rust class.
    fn add_cpp_game(&mut self, entry: CppGameEntry) -> &mut Self;

    /// Loads a C++ game's library (`Binaries/Name.dll`, [`cpp_game_file`]) and
    /// adds its classes as [`add_cpp_game`](Self::add_cpp_game) does; what went
    /// wrong, if it can't (not built, built for another API version...), is
    /// logged and kept in [`CppGameLibraries`] for the editor to show. Unreal:
    /// `FModuleManager::LoadModule`.
    fn load_cpp_game(&mut self, file: impl AsRef<std::path::Path>) -> &mut Self;
}

impl CppAppExt for App {
    fn add_cpp_game(&mut self, entry: CppGameEntry) -> &mut Self {
        add_cpp_systems(self);
        // SAFETY: `entry` is the game's NOS_GAME_CLASSES function, built into
        // the program, whose class tables live as long as it.
        for table in unsafe { class_tables(entry) } {
            let _ = add_class(self.world_mut(), ClassRef { table, library: None });
        }
        self
    }

    fn load_cpp_game(&mut self, file: impl AsRef<std::path::Path>) -> &mut Self {
        add_cpp_systems(self);
        let file = file.as_ref();
        let loaded = load_cpp_game_library(file);
        let mut added = Added::default();
        match &loaded {
            Ok(game) => {
                info!("Loaded the game's C++ from {} ({} classes)", game.file.display(), game.classes.len());
                if let Some(note) = &game.note {
                    warn!("{}: {note}", game.file.display());
                }
                added = add_library(self.world_mut(), game);
            }
            Err(error) => error!("{error}"),
        }
        super::hot_reload::add(self, file, added);
        self.init_resource::<CppGameLibraries>();
        self.world_mut().resource_mut::<CppGameLibraries>().0.push(loaded.map(|game| game.told()));
        self
    }
}

#[derive(Resource, Default)]
struct CppSystems;

/// One set of systems runs every C++ class, however many games add theirs.
fn add_cpp_systems(app: &mut App) {
    app.init_resource::<ActorRegistry>();
    if app.world().contains_resource::<CppSystems>() {
        return;
    }
    app.init_resource::<CppSystems>()
        .add_systems(Update, run_cpp_actors.in_set(PlaySet::Actors))
        .add_systems(OnExit(EngineMode::Playing), end_all_cpp_actors.in_set(StopSet::EndPlay));
}

/// The class tables `entry` gives.
///
/// # Safety
/// `entry` is a game's NOS_GAME_CLASSES function, of this API version; the
/// tables are used only while it's loaded.
unsafe fn class_tables(entry: CppGameEntry) -> Vec<*const NosClass> {
    let mut count = 0u32;
    let list = unsafe { entry(&mut count) };
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: it gives `count` pointers to class tables.
    unsafe { std::slice::from_raw_parts(list, count as usize) }.iter().copied().filter(|class| !class.is_null()).collect()
}

/// What of a library is in the registries, by name.
#[derive(Clone, Default)]
pub(crate) struct Added {
    pub(crate) classes: Vec<String>,
    /// Kinds of data.
    pub(crate) data: Vec<String>,
    /// Classes and kinds of data whose constructor threw.
    pub(crate) left_out: Vec<String>,
}

/// Adds every class and kind of data of a loaded library to the registries, each
/// keeping the library loaded.
pub(crate) fn add_library(world: &mut World, game: &CppGameLibrary) -> Added {
    let Some(code) = &game.code else { return Added::default() };
    // SAFETY: the library's own NOS_GAME_CLASSES, checked to be of this API
    // version; each table is kept with the library (`ClassRef`).
    let tables = unsafe { class_tables(code.entry) };
    let mut added = Added::default();
    for table in tables {
        let class = ClassRef { table, library: Some(code.library.clone()) };
        let data = class.get().data;
        match add_class(world, class) {
            Ok(name) if data => added.data.push(name),
            Ok(name) => added.classes.push(name),
            Err(name) => added.left_out.push(name),
        }
    }
    added
}

/// Registers one C++ class or kind of data; gives its name, or, if its constructor threw (so
/// it's left out), its name as the error.
fn add_class(world: &mut World, class: ClassRef) -> Result<String, String> {
    let table = class.get();
    let name = text(table.name).to_owned();

    // Null: its constructor threw (`actor.hpp` catches it), so it's left out.
    let ptr = (table.create)();
    if ptr.is_null() {
        error!("C++ class {name}: its constructor threw an exception, so it's left out");
        return Err(name);
    }
    let mut defaults: Vec<(String, Value)> =
        fields(table).iter().enumerate().map(|(i, field)| (text(field.name).to_owned(), get_field(table, ptr, i))).collect();
    defaults.sort_by(|a, b| a.0.cmp(&b.0));
    (table.destroy)(ptr);
    let arrays = fields(table)
        .iter()
        .filter_map(|field| Some((text(field.name).to_owned(), array_kind(field.kind)?)))
        .collect();
    let objects = fields(table)
        .iter()
        .filter(|field| field.kind & !NOS_ARRAY == NOS_OBJECT)
        .map(|field| (text(field.name).to_owned(), text(field.object_class).to_owned()))
        .collect();
    let calls = fields(table)
        .iter()
        .filter(|field| field.kind & !NOS_ARRAY == NOS_EVENT_CALL)
        .map(|field| text(field.name).to_owned())
        .collect();
    let mut data = std::collections::BTreeMap::new();
    for field in fields(table).iter().filter(|field| field.kind & !NOS_ARRAY == NOS_DATA_REF) {
        let (field_name, kind) = (text(field.name), field.data_kind().map_or("", |kind| text(kind.name)));
        if kind.is_empty() {
            error!("C++ class {name}: \"{field_name}\" takes a kind of data the game doesn't list: add its NOS_DATA(...) to NOS_GAME_CLASSES");
        }
        data.insert(field_name.to_owned(), kind.to_owned());
    }
    let mut rows = std::collections::BTreeMap::new();
    for field in fields(table).iter().filter(|field| field.kind & !NOS_ARRAY == NOS_ROW_REF) {
        // Null itself: rows of any kind; null in it: a kind the game didn't list.
        let (field_name, kind) = (text(field.name), field.data_kind().map_or("", |kind| text(kind.name)));
        if kind.is_empty() && !field.data_kind.is_null() {
            error!("C++ class {name}: \"{field_name}\" takes rows of a kind of data the game doesn't list: add its NOS_DATA(...) to NOS_GAME_CLASSES");
        }
        rows.insert(field_name.to_owned(), kind.to_owned());
    }
    // Only fields something is said about.
    let info = fields(table)
        .iter()
        .map(|field| (text(field.name).to_owned(), field.info(&name)))
        .filter(|(_, info)| *info != FieldInfo::NONE)
        .collect();
    let mut list = super::FieldList { defaults, arrays, objects, data, calls, rows, info };
    super::field_info::check(&name, &mut list);
    if table.data {
        super::data::leave_out_objects(&name, &mut list);
        let kind = super::DataKind { fields: list, make: super::data::Make::Cpp(class) };
        super::data::add_kind(world, name.clone(), kind);
        return Ok(name);
    }

    let events = class_events(table, &name);
    let component = text(table.base) == "Component";
    let pawn = matches!(text(table.base), "Pawn" | "Character");
    let insert = Arc::new(move |entity: &mut EntityWorldMut, data: &super::ActorData| {
        let table = class.get();
        match text(table.base) {
            // A component's class: nothing comes with it (`ActorClass::component`).
            "" | "Component" => {}
            // Like `#[require(Pawn)]` on a Rust class.
            "Pawn" => {
                if !entity.contains::<Pawn>() {
                    entity.insert(Pawn::default());
                }
            }
            // Like `#[require(Character)]`, which brings a Pawn too.
            "Character" => {
                if !entity.contains::<Character>() {
                    entity.insert(Character::default());
                }
            }
            other => return Err(format!("can't be built on \"{other}\"; only on Pawn, Character or Component")),
        }
        let ptr = (table.create)();
        if ptr.is_null() {
            return Err("its C++ constructor threw an exception".to_string());
        }
        let object = Object { class: class.clone(), ptr };
        let assets = entity.world().get_resource::<super::DataAssets>();
        for (i, field) in fields(table).iter().enumerate() {
            // Fields the level doesn't mention keep their default; fields the
            // class no longer has are ignored (Rust classes ignore those too);
            // a value of another kind (the field's kind changed since the
            // level was saved) is skipped with a warning, as Unreal skips a
            // property whose type changed (a Rust class refuses the object).
            if let Some(value) = data.fields.get(text(field.name)) {
                match set_field(table, object.ptr, i, value, assets) {
                    Ok(()) => continue,
                    Err(why) => {
                        warn!("{}: {why}; the class's default is used (the field's kind changed?)", text(table.name));
                    }
                }
            }
            if field.kind & !NOS_ARRAY == NOS_DATA_REF {
                // Its default may name a data asset: its values now.
                let default = get_field(table, object.ptr, i);
                if let Err(why) = set_field(table, object.ptr, i, &default, assets) {
                    warn!("{}: {why}", text(table.name));
                }
            }
        }
        entity.insert(CppActor(Arc::new(object)));
        Ok(())
    });
    let actor = ActorClass {
        fields: list,
        events,
        component,
        pawn,
        insert,
        end: end_cpp_actor,
        call: call_cpp,
        begin: |world, e| super::begin_actor(world, e, &DRIVER),
    };
    super::add_class(world, name.clone(), actor);
    Ok(name)
}

/// The events a C++ class says it answers (`static void answers(nos::EventList&)`).
fn class_events(table: &NosClass, class: &str) -> Vec<super::EventInfo> {
    if table.events.is_null() || table.event_count == 0 {
        return Vec::new();
    }
    // SAFETY: the table says how many events it points to, alive with the library.
    let events = unsafe { std::slice::from_raw_parts(table.events, table.event_count as usize) };
    let mut list = super::EventList::default();
    for event in events {
        let name = text(event.name);
        if name.is_empty() {
            warn!("C++ class {class}: an event without a name, left out");
            continue;
        }
        list.add(name, text(event.tooltip));
    }
    list.list
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::{
        actor::{send_event, ActorData},
        nav::MoveEnd,
        level::{spawn_object, LevelObjectData, ObjectKind},
        player::PlayerCamera,
        testing::{run, stop, test_app},
    };

    /// What the fake class's callbacks were called with.
    static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn log(line: String) {
        LOG.lock().unwrap().push(line);
    }

    /// A class made the way `actor.hpp` makes one, but in Rust, so the engine
    /// is checked without a C++ compiler.
    struct Fake {
        speed: f32,
        count: i32,
        on: bool,
        label: CString,
    }

    const NAMES: [&CStr; 4] = [c"speed", c"count", c"on", c"label"];
    static FIELDS: [NosField; 4] = [
        // What Details shows about them, as `f.add(...).tooltip(...)...` gives it.
        NosField {
            tooltip: c"Metres per second.".as_ptr(),
            units: 6,
            flags: NOS_FIELD_CLAMP_MIN | NOS_FIELD_CLAMP_MAX,
            clamp_min: 0.0,
            clamp_max: 10.0,
            ..NosField::new(NAMES[0].as_ptr(), NOS_FLOAT)
        },
        NosField { units: 99, ..NosField::new(NAMES[1].as_ptr(), NOS_INT) },
        // `f.add(...).display_name(...)`.
        NosField { display_name: c"Switched On".as_ptr(), ..NosField::new(NAMES[2].as_ptr(), NOS_BOOL) },
        NosField {
            asset: 2,
            edit_condition: c"!on".as_ptr(),
            flags: NOS_FIELD_EDIT_CONDITION_HIDES,
            ..NosField::new(NAMES[3].as_ptr(), NOS_TEXT)
        },
    ];

    fn fake<'a>(o: *mut c_void) -> &'a mut Fake {
        unsafe { &mut *(o as *mut Fake) }
    }
    fn api<'a>(c: *mut NosContext) -> (&'a NosApi, Ctx) {
        let c = unsafe { &*c };
        (unsafe { &*c.api }, c.inner)
    }

    extern "C" fn create() -> *mut c_void {
        let fake = Fake { speed: 0.5, count: 3, on: false, label: c"x".into() };
        Box::into_raw(Box::new(fake)) as *mut c_void
    }
    extern "C" fn destroy(o: *mut c_void) {
        drop(unsafe { Box::from_raw(o as *mut Fake) });
    }
    extern "C" fn get_field(o: *mut c_void, i: u32, out: *mut NosValue) {
        let (f, out) = (fake(o), unsafe { &mut *out });
        match i {
            0 => out.number = f.speed as f64,
            1 => out.number = f.count as f64,
            2 => out.boolean = f.on,
            _ => out.text = f.label.as_ptr(),
        }
    }
    extern "C" fn set_field(o: *mut c_void, i: u32, v: *const NosValue) {
        let (f, v) = (fake(o), unsafe { &*v });
        match i {
            0 => f.speed = v.number as f32,
            1 => f.count = v.number as i32,
            2 => f.on = v.boolean,
            _ => f.label = CString::from(unsafe { CStr::from_ptr(v.text) }),
        }
    }
    extern "C" fn on_begin(o: *mut c_void, c: *mut NosContext) {
        let (api, ctx) = api(c);
        let f = fake(o);
        let label = f.label.to_str().unwrap();
        log(format!("begin {label} {} {} {}", f.speed, f.count, f.on));
        let ring = (api.timers_after)(ctx, 0.2);
        assert!(ring != 0 && (api.timers_is_active)(ctx, ring));
        assert!(((api.timers_remaining)(ctx, ring) - 0.2).abs() < 1e-6);
        let never = (api.timers_after)(ctx, 0.1);
        (api.timers_cancel)(ctx, never);
        assert!(!(api.timers_is_active)(ctx, never) && (api.timers_remaining)(ctx, never) == -1.0);
        assert_eq!((api.timers_every)(ctx, 0.0), 0, "every frame is on_tick's job");
        assert!(!(api.timers_is_active)(ctx, 0));

        // A routine: step 0 called at once, then until "poke" comes, then step
        // 2 asked each frame until its third time, then step 3.
        let step = |kind, event: &CStr| NosRoutineStep { kind, seconds: 0.0, event: event.as_ptr() };
        let steps = [
            step(NOS_ROUTINE_CALL, c""),
            step(NOS_ROUTINE_WAIT_FOR_EVENT, c"poke"),
            step(NOS_ROUTINE_WAIT_UNTIL, c""),
            step(NOS_ROUTINE_CALL, c""),
        ];
        let routine = (api.routines_start)(ctx, steps.as_ptr(), steps.len() as u32);
        assert!(routine != 0 && (api.routines_is_active)(ctx, routine));
        let never = (api.routines_start)(ctx, steps.as_ptr(), 1);
        (api.routines_cancel)(ctx, never);
        assert!(!(api.routines_is_active)(ctx, never));
        assert_eq!((api.routines_start)(ctx, steps.as_ptr(), 0), 0, "no steps");
        assert_eq!((api.routines_start)(ctx, std::ptr::null(), 3), 0, "none given");
        let odd = [step(NOS_ROUTINE_CALL, c""), step(7, c"")];
        assert_eq!((api.routines_start)(ctx, odd.as_ptr(), 2), 0, "a kind there's none of");
    }
    /// How often the routine's condition was asked.
    static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    extern "C" fn on_routine_step(_: *mut c_void, c: *mut NosContext, routine: u64, step: u32) -> bool {
        let (api, ctx) = api(c);
        assert!((api.routines_is_active)(ctx, routine));
        if step == 2 {
            return ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1 >= 3;
        }
        log(format!("routine {routine} step {step}"));
        true
    }
    extern "C" fn on_tick(o: *mut c_void, c: *mut NosContext, dt: f32) {
        let (api, ctx) = api(c);
        assert_eq!(dt, (api.world_delta_seconds)(ctx));
        let me = (api.self_entity)(ctx);
        let mut t = NosTransform::from(Transform::IDENTITY);
        assert!((api.transform_get_of)(ctx, me, &mut t));
        t.translation.x += fake(o).speed * dt / 2.0;
        assert!((api.transform_set_of)(ctx, me, t));
        t.translation.x += fake(o).speed * dt / 2.0;
        assert!((api.transform_teleport)(ctx, me, t, true) && !(api.transform_teleport)(ctx, u64::MAX, t, true));
    }
    extern "C" fn on_event(_: *mut c_void, _: *mut NosContext, event: *const c_char, _: u64) {
        log(format!("event {}", text(event)));
    }
    extern "C" fn on_end(_: *mut c_void, _: *mut NosContext) {
        log("end".into());
    }
    extern "C" fn on_move_done(_: *mut c_void, _: *mut NosContext, how: u32) {
        log(format!("move done {how}"));
    }
    extern "C" fn on_fell(_: *mut c_void, _: *mut NosContext) {
        log("fell out".into());
    }
    extern "C" fn on_other(_: *mut c_void, _: *mut NosContext, _: u64) {}
    extern "C" fn on_two(_: *mut c_void, _: *mut NosContext, _: u64, _: u64) {}
    extern "C" fn on_hit(_: *mut c_void, _: *mut NosContext, _: u64, _: *const NosHit, _: f32) {}
    extern "C" fn on_noise_heard(_: *mut c_void, _: *mut NosContext, _: *const NosNoise) {}
    extern "C" fn on_subtitle(_: *mut c_void, _: *mut NosContext, _: *const NosSubtitle) {}
    extern "C" fn on_console_command(_: *mut c_void, _: *mut NosContext, _: *const c_char, _: *const *const c_char, _: u32) {}
    extern "C" fn on_perception_changed(_: *mut c_void, _: *mut NosContext, _: *const NosStimulus) {}
    extern "C" fn on_changed(_: *mut c_void, _: *mut NosContext, _: u64, _: u32, _: f32, _: *const c_char, _: u32) {}
    extern "C" fn on_timer(_: *mut c_void, c: *mut NosContext, handle: u64) {
        let (api, ctx) = api(c);
        assert!(!(api.timers_is_active)(ctx, handle), "a one-off timer is done while it runs");
        log(format!("timer {handle}"));
    }

    static CLASS: NosClass = NosClass {
        name: c"Fake".as_ptr(),
        fields: FIELDS.as_ptr(),
        field_count: 4,
        ticks: true,
        ticks_when_paused: false,
        data: false,
        base: c"Character".as_ptr(),
        create,
        destroy,
        get_field,
        set_field,
        on_begin,
        on_tick,
        on_event,
        on_end,
        on_move_done,
        on_timer,
        on_overlap_begin: on_other,
        on_overlap_end: on_other,
        on_component_overlap_begin: on_two,
        on_component_overlap_end: on_two,
        on_clicked: on_other,
        on_changed,
        on_routine_step,
        on_hit,
        on_fell_out_of_level: on_fell,
        on_noise_heard,
        on_perception_changed,
        on_move_reached_link: on_other,
        on_sequence_finished: on_other,
        on_subtitle,
        on_console_command,
        events: std::ptr::null(),
        event_count: 0,
    };

    /// The same class built on Pawn instead.
    static PAWN_CLASS: NosClass = NosClass { name: c"FakePawn".as_ptr(), base: c"Pawn".as_ptr(), ..CLASS };
    /// And on something there's no such class for.
    static ODD_CLASS: NosClass = NosClass { name: c"FakeOdd".as_ptr(), base: c"Vehicle".as_ptr(), ..CLASS };

    struct List([*const NosClass; 3]);
    unsafe impl Sync for List {}
    static LIST: List = List([&CLASS, &PAWN_CLASS, &ODD_CLASS]);

    unsafe extern "C" fn game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 3 };
        LIST.0.as_ptr()
    }

    #[test]
    fn cpp_classes_work_like_rust_ones() {
        let mut app = test_app(60.0);
        app.add_cpp_game(game).add_cpp_game(game); // twice changes nothing

        // The editor sees the fields, sorted, with the class's defaults.
        let registry = app.world().resource::<ActorRegistry>();
        let defaults = &registry.0["Fake"].defaults;
        let names: Vec<_> = defaults.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["count", "label", "on", "speed"]);
        assert_eq!(defaults[3].1, Value::Number(Number::new(0.5)));
        assert_eq!(defaults[0].1, Value::Number(Number::Integer(3)));
        // And what Details shows about them.
        let class = &registry.0["Fake"];
        let speed = class.info("speed");
        assert_eq!(speed.tooltip, "Metres per second.");
        assert_eq!((speed.units, speed.clamp_min, speed.clamp_max), (Some(Unit::MetresPerSecond), Some(0.0), Some(10.0)));
        assert_eq!(*class.info("count"), FieldInfo::NONE, "a unit it doesn't know: none");
        let label = class.info("label");
        assert_eq!((label.asset, label.condition(), label.edit_condition_hides), (Some(AssetKind::Texture), Some(("on", false)), true));
        assert_eq!(class.info.len(), 3, "only fields something is said about");
        // Names as Details shows them: as C++ says, else made from the name.
        assert_eq!((class.display_name("on"), class.display_name("speed")), ("Switched On".into(), "Speed".into()));
        // Which become pawns as play starts (left out of the navigation mesh while editing).
        assert!(class.pawn && registry.0["FakePawn"].pawn && !registry.0["FakeOdd"].pawn);

        let mut actor = ActorData::new("Fake");
        actor.set("speed", "2").unwrap(); // a whole number for a decimal field
        actor.set("label", "\"a\"").unwrap();
        let data = LevelObjectData::new("a", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor);
        let a = spawn_object(app.world_mut(), &data);
        run(&mut app, 0.1);
        assert!(app.world().get::<Character>(a).is_some(), "built on Character");
        send_event(app.world_mut(), a, "poke");
        run(&mut app, 0.9);
        let x = app.world().get::<Transform>(a).unwrap().translation.x;
        assert!((x - 2.0).abs() < 0.1, "ticked at its speed: {x}");

        stop(&mut app);
        assert!(app.world().get::<CppActor>(a).is_none());
        assert!(app.world().get::<Character>(a).is_none(), "Stop takes off what came with it");
        let log = LOG.lock().unwrap().clone();
        assert_eq!(log, ["begin a 2 3 false", "routine 1 step 0", "event poke", "routine 1 step 3", "timer 1", "end"]);
        assert_eq!(ASKED.load(std::sync::atomic::Ordering::Relaxed), 3, "asked once a frame until true");

        // A value of another kind (the field's kind changed since the level
        // was saved, by a Hot Reload) is skipped with a warning, the class's
        // default used: the object is still made, as Unreal skips a property
        // whose type changed. The fields that fit are set.
        let mut wrong = ActorData::new("Fake");
        wrong.set("on", "\"yes\"").unwrap();
        wrong.set("count", "7").unwrap();
        let insert = app.world().resource::<ActorRegistry>().0["Fake"].insert.clone();
        let e = app.world_mut().spawn_empty().id();
        assert!(insert(&mut app.world_mut().entity_mut(e), &wrong).is_ok(), "made");
        let made = fake(app.world().get::<CppActor>(e).expect("made").0.ptr);
        assert_eq!((made.count, made.on), (7, false), "count set, on its default");
    }

    /// What the watcher class was told.
    static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
    extern "C" fn quiet(_: *mut c_void, _: *mut NosContext) {}
    extern "C" fn quiet_event(_: *mut c_void, _: *mut NosContext, _: *const c_char, _: u64) {}
    extern "C" fn watcher_finished(_: *mut c_void, _: *mut NosContext, player: u64) {
        TOLD.lock().unwrap().push(format!("finished {player}"));
    }
    extern "C" fn watcher_subtitle(_: *mut c_void, _: *mut NosContext, line: *const NosSubtitle) {
        // SAFETY: the engine gives a subtitle and its text, alive through the call.
        let line = unsafe { &*line };
        let words = unsafe { CStr::from_ptr(line.text) }.to_str().unwrap();
        TOLD.lock().unwrap().push(format!("subtitle {words:?} {} {} {}", line.seconds, line.voice, line.speaker));
    }
    /// Writes down the sequences it played that ended, and the subtitles it's told.
    static WATCHER_CLASS: NosClass = NosClass {
        name: c"FakeWatcher".as_ptr(),
        base: std::ptr::null(),
        ticks: false,
        on_begin: quiet,
        on_end: quiet,
        on_event: quiet_event,
        on_sequence_finished: watcher_finished,
        on_subtitle: watcher_subtitle,
        ..CLASS
    };
    struct Watchers([*const NosClass; 1]);
    unsafe impl Sync for Watchers {}
    static WATCHERS: Watchers = Watchers([&WATCHER_CLASS]);
    unsafe extern "C" fn watcher_game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 1 };
        WATCHERS.0.as_ptr()
    }

    #[test]
    fn seeing_through_sequences_and_subtitles_from_cpp() {
        use crate::{anim::sequence::{Sequence, SubtitleKey}, cctv::SecurityCamera, testing::{floor, player_camera}};
        let mut app = test_app(10.0);
        app.add_cpp_game(watcher_game);
        spawn_object(app.world_mut(), &floor());
        spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        app.world_mut().spawn(player_camera());
        let shot = LevelObjectData::new("Shot", Transform::from_xyz(0.0, 2.0, 5.0), ObjectKind::Camera(SecurityCamera::default()));
        let shot = spawn_object(app.world_mut(), &shot);
        let watcher = LevelObjectData::new("Watcher", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("FakeWatcher"));
        let watcher = spawn_object(app.world_mut(), &watcher);
        run(&mut app, 0.2);
        let player = {
            let mut actx = ActorContext { ecs: app.world_mut(), entity: watcher };
            let ctx = &mut actx as *mut ActorContext as Ctx;
            (API.camera_see_through)(ctx, shot.to_bits(), 0.0, 3);
            assert_eq!((API.camera_seen_through)(ctx), shot.to_bits());
            (API.camera_see_through)(ctx, 0, 1.0, 99);
            assert_eq!((API.camera_seen_through)(ctx), 0, "the player's own; no such ease: linear");
            assert_eq!((API.sequences_play)(ctx, c"sequences/no such sequence.ron".as_ptr()), 0, "no file");
            assert_eq!((API.sequences_play)(ctx, std::ptr::null()), 0);
            assert!(!(API.sequences_is_playing)(ctx, 0) && (API.sequences_time)(ctx, 0) == 0.0, "no player");
            let line = SubtitleKey { time: 0.0, text: "Who's there?".into(), seconds: 1.0 };
            let sequence = Sequence { length: 0.5, subtitles: vec![line], ..default() };
            super::super::sequences::play(app.world_mut(), sequence, watcher, "test")
        };
        app.update();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: watcher };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let p = player.to_bits();
        assert!((API.sequences_is_playing)(ctx, p) && !(API.sequences_is_paused)(ctx, p));
        assert_eq!(((API.sequences_time)(ctx, p), (API.sequences_length)(ctx, p)), (0.0, 0.5));
        (API.sequences_pause)(ctx, p);
        assert!((API.sequences_is_paused)(ctx, p) && !(API.sequences_is_playing)(ctx, p));
        (API.sequences_set_time)(ctx, p, 0.25);
        assert_eq!((API.sequences_time)(ctx, p), 0.25);
        (API.sequences_resume)(ctx, p);
        assert!((API.sequences_is_playing)(ctx, p));
        (API.sequences_skip_to_end)(ctx, p);
        assert!(!(API.sequences_is_playing)(ctx, p) && (API.sequences_length)(ctx, p) == 0.0, "ended");
        (API.sequences_stop)(ctx, p);
        app.update();
        let told = TOLD.lock().unwrap().clone();
        assert_eq!(told, [r#"subtitle "Who's there?" 1 0 0"#.to_owned(), r#"subtitle "" 0 0 0"#.to_owned(), format!("finished {p}")]);
    }

    /// What the commander class's commands were called with.
    static COMMANDED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    extern "C" fn commander_command(_: *mut c_void, _: *mut NosContext, name: *const c_char, words: *const *const c_char, count: u32) {
        // SAFETY: the engine gives the name and `count` words, alive through the call.
        let name = unsafe { CStr::from_ptr(name) }.to_str().unwrap();
        let words: Vec<&str> = (0..count as usize).map(|i| unsafe { CStr::from_ptr(*words.add(i)) }.to_str().unwrap()).collect();
        COMMANDED.lock().unwrap().push(format!("{name} {words:?}"));
    }
    static COMMANDER_CLASS: NosClass = NosClass {
        name: c"FakeCommander".as_ptr(),
        base: std::ptr::null(),
        ticks: false,
        on_begin: quiet,
        on_end: quiet,
        on_event: quiet_event,
        on_console_command: commander_command,
        ..CLASS
    };
    struct Commanders([*const NosClass; 1]);
    unsafe impl Sync for Commanders {}
    static COMMANDERS: Commanders = Commanders([&COMMANDER_CLASS]);
    unsafe extern "C" fn commander_game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 1 };
        COMMANDERS.0.as_ptr()
    }

    #[test]
    fn console_commands_from_cpp() {
        use crate::console::{ConsoleCommands, ConsoleInput};
        let mut app = test_app(10.0);
        app.add_cpp_game(commander_game);
        let data = |name: &str| LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("FakeCommander"));
        let (one, two) = (spawn_object(app.world_mut(), &data("One")), spawn_object(app.world_mut(), &data("Two")));
        run(&mut app, 0.2);
        let with_ctx = |app: &mut App, e: Entity, f: &dyn Fn(Ctx)| {
            let mut actx = ActorContext { ecs: app.world_mut(), entity: e };
            f(&mut actx as *mut ActorContext as Ctx);
        };
        with_ctx(&mut app, one, &|ctx| {
            assert!((API.console_add_command)(ctx, c"Ring".as_ptr(), c"Rings the bell: ring 3".as_ptr()));
            assert!(!(API.console_add_command)(ctx, c"two words".as_ptr(), std::ptr::null()), "one word");
            assert!(!(API.console_add_command)(ctx, std::ptr::null(), std::ptr::null()), "no name");
            (API.console_run)(ctx, c"RING 3 \"loud bell\"".as_ptr());
        });
        with_ctx(&mut app, two, &|ctx| {
            assert!(!(API.console_add_command)(ctx, c"ring".as_ptr(), c"".as_ptr()), "One's");
            assert!(!(API.console_remove_command)(ctx, c"ring".as_ptr()), "not Two's to take away");
        });
        assert_eq!(app.world().resource::<ConsoleCommands>().find("ring").map(|c| (c.owner(), c.help.as_str())), Some((Some(one), "Rings the bell: ring 3")));
        app.update();
        assert_eq!(*COMMANDED.lock().unwrap(), [r#"Ring ["3", "loud bell"]"#.to_owned()]);
        // Gone with its actor.
        ActorContext { ecs: app.world_mut(), entity: two }.world().despawn(one);
        app.update();
        app.world_mut().resource_mut::<ConsoleInput>().run("ring");
        app.update();
        assert!(app.world().resource::<ConsoleCommands>().find("ring").is_none());
        assert_eq!(COMMANDED.lock().unwrap().len(), 1, "not called once it's gone");
        with_ctx(&mut app, two, &|ctx| {
            assert!((API.console_add_command)(ctx, c"ring".as_ptr(), c"".as_ptr()), "free again");
            assert!((API.console_remove_command)(ctx, c"ring".as_ptr()));
        });
    }

    #[test]
    fn cpp_classes_build_on_pawn_or_character() {
        let mut app = test_app(60.0);
        app.add_cpp_game(game);
        let registry = app.world().resource::<ActorRegistry>();
        let (pawn, odd) = (registry.0["FakePawn"].insert.clone(), registry.0["FakeOdd"].insert.clone());
        let e = app.world_mut().spawn_empty().id();
        pawn(&mut app.world_mut().entity_mut(e), &ActorData::new("FakePawn")).unwrap();
        let entity = app.world().entity(e);
        assert!(entity.contains::<Pawn>() && !entity.contains::<Character>(), "a pawn, not a character");
        let e = app.world_mut().spawn_empty().id();
        assert!(odd(&mut app.world_mut().entity_mut(e), &ActorData::new("FakeOdd")).is_err());
    }

    /// A class with arrays, as `actor.hpp` hands them over: its elements in a
    /// list of values it keeps until the next call.
    #[derive(Default)]
    struct Lists {
        delays: Vec<f32>,
        names: Vec<CString>,
        given: Vec<NosValue>,
    }

    static LIST_NAMES: [&CStr; 3] = [c"delays", c"names", c"odd"];
    static LIST_FIELDS: [NosField; 3] = [
        // Limits that can't be (a most below the least): left out, not a crash.
        NosField {
            flags: NOS_FIELD_CLAMP_MIN | NOS_FIELD_CLAMP_MAX,
            clamp_min: 5.0,
            clamp_max: 1.0,
            ..NosField::new(LIST_NAMES[0].as_ptr(), NOS_ARRAY | NOS_FLOAT)
        },
        // A limit that isn't a number: left out.
        NosField { flags: NOS_FIELD_CLAMP_MIN, clamp_min: f64::NAN, ..NosField::new(LIST_NAMES[1].as_ptr(), NOS_ARRAY | NOS_TEXT) },
        // An array of a kind there's none of: saved, not shown as an array.
        NosField::new(LIST_NAMES[2].as_ptr(), NOS_ARRAY | 9),
    ];
    /// What the last Lists made had, after its fields were set.
    static LISTS_SET: Mutex<Option<(Vec<f32>, Vec<String>)>> = Mutex::new(None);

    extern "C" fn lists_create() -> *mut c_void {
        let lists = Lists { delays: vec![0.1, 2.5], ..default() };
        Box::into_raw(Box::new(lists)) as *mut c_void
    }
    extern "C" fn lists_destroy(o: *mut c_void) {
        drop(unsafe { Box::from_raw(o as *mut Lists) });
    }
    extern "C" fn lists_get(o: *mut c_void, i: u32, out: *mut NosValue) {
        let (l, out) = (unsafe { &mut *(o as *mut Lists) }, unsafe { &mut *out });
        l.given = match i {
            0 => l.delays.iter().map(|d| NosValue { number: *d as f64, ..NosValue::NONE }).collect(),
            1 => l.names.iter().map(|n| NosValue { text: n.as_ptr(), ..NosValue::NONE }).collect(),
            _ => Vec::new(),
        };
        (out.items, out.count) = (l.given.as_ptr(), l.given.len() as u32);
    }
    extern "C" fn lists_set(o: *mut c_void, i: u32, v: *const NosValue) {
        let (l, v) = (unsafe { &mut *(o as *mut Lists) }, unsafe { &*v });
        let items = unsafe { std::slice::from_raw_parts(v.items, v.count as usize) };
        match i {
            0 => l.delays = items.iter().map(|x| x.number as f32).collect(),
            1 => l.names = items.iter().map(|x| CString::from(unsafe { CStr::from_ptr(x.text) })).collect(),
            _ => {}
        }
        let names = l.names.iter().map(|n| n.to_str().unwrap().to_owned()).collect();
        *LISTS_SET.lock().unwrap() = Some((l.delays.clone(), names));
    }

    static LISTS_CLASS: NosClass = NosClass {
        name: c"FakeLists".as_ptr(),
        fields: LIST_FIELDS.as_ptr(),
        field_count: 3,
        ticks: false,
        ticks_when_paused: false,
        base: std::ptr::null(),
        create: lists_create,
        destroy: lists_destroy,
        get_field: lists_get,
        set_field: lists_set,
        ..CLASS
    };
    static LISTS_LIST: List = List([&LISTS_CLASS, &LISTS_CLASS, &LISTS_CLASS]);
    unsafe extern "C" fn lists_game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 1 };
        LISTS_LIST.0.as_ptr()
    }

    #[test]
    fn cpp_array_fields_cross_both_ways() {
        let mut app = test_app(60.0);
        app.add_cpp_game(lists_game);
        let registry = app.world().resource::<ActorRegistry>();
        let class = &registry.0["FakeLists"];
        let float = |x: f64| Value::Number(Number::new(x));
        let defaults: Vec<_> = class.defaults.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
        assert_eq!(defaults[0], ("delays", Value::Seq(vec![float(0.1), float(2.5)])), "as Rust saves f32s");
        assert_eq!(defaults[1], ("names", Value::Seq(vec![])), "an empty default");
        let kinds: Vec<_> = class.arrays.iter().map(|(n, k)| (n.as_str(), *k)).collect();
        assert_eq!(kinds, [("delays", super::super::FieldKind::Float), ("names", super::super::FieldKind::Text)]);
        let delays = class.info("delays");
        assert_eq!((delays.clamp_min, delays.clamp_max), (None, None), "reversed limits left out");
        assert_eq!(class.info("names").clamp_min, None, "a NaN limit left out");

        let mut actor = ActorData::new("FakeLists");
        actor.set("delays", "[1, 0.5]").unwrap(); // whole numbers too
        actor.set("names", r#"["Hall", "", "Hall"]"#).unwrap(); // empty and repeated kept
        let insert = class.insert.clone();
        let e = app.world_mut().spawn_empty().id();
        insert(&mut app.world_mut().entity_mut(e), &actor).unwrap();
        let set = LISTS_SET.lock().unwrap().clone().unwrap();
        assert_eq!(set, (vec![1.0, 0.5], vec!["Hall".into(), "".into(), "Hall".into()]));

        // Not a list, or a list of another kind: skipped, the default kept
        // (the class isn't given it), the object made.
        for (field, value) in [("delays", "2.0"), ("names", "[1]"), ("delays", r#"["x"]"#)] {
            *LISTS_SET.lock().unwrap() = None;
            let mut wrong = ActorData::new("FakeLists");
            wrong.set(field, value).unwrap();
            let e = app.world_mut().spawn_empty().id();
            assert!(insert(&mut app.world_mut().entity_mut(e), &wrong).is_ok(), "{field} = {value}");
            assert!(LISTS_SET.lock().unwrap().is_none(), "not set: {field} = {value}");
        }
    }

    /// How the moves of the goer below ended. Its own log: tests run at once.
    static MOVE_ENDS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

    extern "C" fn goer_begin(_: *mut c_void, c: *mut NosContext) {
        let (api, ctx) = api(c);
        let me = (api.self_entity)(ctx);
        assert!((api.movement_set_max_walk_speed_of)(ctx, me, 2.0));
        assert_eq!((api.movement_max_walk_speed_of)(ctx, me), 2.0);
        assert!(!(api.movement_set_max_walk_speed_of)(ctx, 0, 2.0), "no such character");
        assert_eq!((api.movement_max_walk_speed_of)(ctx, 0), 0.0);
        let mut floor = NosHit { physics_material: 7, ..Default::default() };
        assert!(!(api.movement_floor_of)(ctx, 0, &mut floor), "no such character");
        assert!(!(api.movement_floor_of)(ctx, me, std::ptr::null_mut()), "it hasn't moved yet; no room for it is fine");
        assert_eq!(floor.physics_material, 7, "left as it was");
        let place = NosVec3 { x: 1.5, y: 0.0, z: 0.0 };
        assert_eq!((api.nav_move_to)(ctx, place, 0.2), MoveResult::Done as u32);
        assert_eq!((api.nav_move_to_object)(ctx, 0, 0.2), MoveResult::Failed as u32, "no such object");
    }
    extern "C" fn goer_move_done(_: *mut c_void, _: *mut NosContext, how: u32) {
        MOVE_ENDS.lock().unwrap().push(how);
    }

    /// Goes somewhere when it begins.
    static GOER_CLASS: NosClass = NosClass {
        name: c"FakeGoer".as_ptr(),
        ticks: false,
        ticks_when_paused: false,
        on_begin: goer_begin,
        on_move_done: goer_move_done,
        ..CLASS
    };
    struct Goers([*const NosClass; 1]);
    unsafe impl Sync for Goers {}
    static GOERS: Goers = Goers([&GOER_CLASS]);

    unsafe extern "C" fn goer_game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 1 };
        GOERS.0.as_ptr()
    }

    /// Perception through the C table: what it sees, what it knows with its tag
    /// written apart (the whole length + 1, 0 if not known), its senses set and read
    /// back, brightness.
    #[test]
    fn perception_from_c() {
        use crate::actor::{Perception, SightSense};
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &crate::testing::floor());
        let mut placed = LevelObjectData::new("Eyes", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty);
        placed.perception = Perception { sight: Some(SightSense::default()), hearing: None };
        let eyes = spawn_object(app.world_mut(), &placed);
        let pawn = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, -5.0), ObjectKind::Player));
        run(&mut app, 0.1);
        let none = || NosStimulus { what: 0, sense: 9, sensed: false, at: NosVec3::default(), strength: 0.0, age: 0.0, tag: c"x".as_ptr() };
        let (mut known, mut tag) = (none(), [1 as c_char; 4]);
        {
            let mut actx = ActorContext { ecs: app.world_mut(), entity: eyes };
            let ctx = &mut actx as *mut ActorContext as Ctx;
            let mut seen = [0u64; 2];
            assert_eq!((API.perception_perceived)(ctx, 0, seen.as_mut_ptr(), 2), 1);
            assert_eq!(seen[0], pawn.to_bits());
            assert_eq!((API.perception_perceived)(ctx, 1, std::ptr::null_mut(), 0), 0, "it doesn't hear");
            assert_eq!((API.perception_perceived)(ctx, 7, std::ptr::null_mut(), 0), 0, "no such sense");
            assert_eq!((API.perception_stimulus_of)(ctx, pawn.to_bits(), 0, &mut known, tag.as_mut_ptr(), 4), 1, "no tag: 0 + 1");
            assert!(known.sensed && known.what == pawn.to_bits() && known.sense == 0 && known.tag.is_null() && tag[0] == 0);
            assert_eq!((API.perception_stimulus_of)(ctx, 0, 0, &mut known, tag.as_mut_ptr(), 4), 0, "nothing");
            assert_eq!((API.perception_stimulus_of)(ctx, pawn.to_bits(), 5, std::ptr::null_mut(), std::ptr::null_mut(), 0), 0);
            // Its senses.
            assert!((API.perception_is_sense_enabled)(ctx, 0) && !(API.perception_is_sense_enabled)(ctx, 1));
            assert!(!(API.perception_set_sense_enabled)(ctx, 3, true), "no such sense");
            let wide = NosSightSense { angle: 300.0, ..NosSightSense::from(SightSense::default()) };
            assert!((API.perception_set_sight)(ctx, wide));
            assert_eq!((API.perception_sight)(ctx), NosSightSense { angle: 180.0, ..wide });
            let ears = NosHearingSense { range: 7.0, through_walls: 0.25, remember_for: 1.5 };
            assert!((API.perception_set_hearing)(ctx, ears) && (API.perception_set_sense_enabled)(ctx, 1, true));
            assert_eq!((API.perception_hearing)(ctx), ears);
            assert_eq!((API.hearing_range)(ctx, eyes.to_bits()), 7.0);
            (API.hearing_emit)(ctx, pawn.to_bits(), NosVec3 { x: 0.0, y: 1.0, z: -5.0 }, 1.0, 0.0, c"a long tag".as_ptr());
            assert_eq!((API.light_brightness_at)(ctx, NosVec3 { x: f32::NAN, y: 0.0, z: 0.0 }), 0.0);
            assert!((API.light_brightness_at)(ctx, NosVec3 { x: 0.0, y: 1.0, z: 0.0 }) > 0.0, "the test level's sun and sky");
        }
        app.update();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: eyes };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.perception_stimulus_of)(ctx, pawn.to_bits(), 1, &mut known, tag.as_mut_ptr(), 4), 11, "its whole length + 1");
        assert_eq!(text(tag.as_ptr()), "a l", "cut short");
        assert!(known.sensed && known.sense == 1 && known.strength == 1.0);
        (API.perception_forget_all)(ctx);
        assert_eq!((API.perception_perceived)(ctx, 0, std::ptr::null_mut(), 0), 0, "forgotten");
    }

    #[test]
    fn moves_from_cpp() {
        let mut app = test_app(60.0);
        app.add_cpp_game(goer_game);
        spawn_object(app.world_mut(), &crate::testing::floor());
        let data = LevelObjectData::new("g", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("FakeGoer"));
        let g = spawn_object(app.world_mut(), &data);
        run(&mut app, 0.4);
        // On its way: as fast as it walks, toward +X.
        let mut actx = ActorContext { ecs: app.world_mut(), entity: g };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let going = Vec3::from((API.movement_velocity_of)(ctx, g.to_bits()));
        assert!(going.abs_diff_eq(Vec3::X * 2.0, 0.05), "{going}");
        assert_eq!(Vec3::from((API.movement_velocity_of)(ctx, 0)), Vec3::ZERO, "no such character");
        run(&mut app, 1.6);
        let at = app.world().get::<Transform>(g).unwrap().translation;
        assert!((at.x - 1.3).abs() < 0.05, "within 0.2 m of 1.5: {at}");
        assert_eq!(*MOVE_ENDS.lock().unwrap(), [MoveEnd::Arrived as u32]);
        assert_eq!(app.world().get::<Character>(g).unwrap().walk_speed, 2.0);

        let mut actx = ActorContext { ecs: app.world_mut(), entity: g };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        (API.motion_add_input)(ctx, NosVec3 { x: 0.0, y: 0.0, z: -1.0 }, 0.5);
        (API.motion_add_input)(ctx, NosVec3 { x: 1.0, y: 0.0, z: 0.0 }, 0.5);
        assert_eq!(app.world().get::<Pawn>(g).unwrap().movement, Vec3::new(0.5, 0.0, -0.5), "inputs add up");
        let mut actx = ActorContext { ecs: app.world_mut(), entity: g };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.nav_move_to)(ctx, NosVec3 { x: 1.3, y: 0.0, z: 0.0 }, 0.5), MoveResult::AtGoal as u32);
        (API.nav_stop)(ctx); // nothing under way
        run(&mut app, 0.1);
        assert_eq!(app.world().get::<Pawn>(g).unwrap().movement, Vec3::ZERO, "used up");
        let moved = app.world().get::<Transform>(g).unwrap().translation;
        assert!(moved.x > at.x && moved.z < at.z, "for one frame: {moved}");
        assert_eq!(*MOVE_ENDS.lock().unwrap(), [MoveEnd::Arrived as u32; 2], "AtGoal reports arriving too");
    }

    /// The links the link goer below came to.
    static LINKS_REACHED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    extern "C" fn link_goer_begin(_: *mut c_void, c: *mut NosContext) {
        let (api, ctx) = api(c);
        assert_eq!((api.nav_move_status)(ctx), crate::nav::MoveStatus::Idle as u32);
        assert!(!(api.nav_pause)(ctx) && !(api.nav_resume)(ctx), "no move under way");
        assert_eq!((api.nav_move_to)(ctx, NosVec3 { x: 0.0, y: 0.0, z: -5.0 }, 0.2), MoveResult::Done as u32);
        assert_eq!((api.nav_move_status)(ctx), crate::nav::MoveStatus::Moving as u32);
    }
    extern "C" fn link_goer_reached(_: *mut c_void, c: *mut NosContext, link: u64) {
        let (api, ctx) = api(c);
        LINKS_REACHED.lock().unwrap().push(link);
        assert!((api.nav_pause)(ctx));
        assert_eq!((api.nav_move_status)(ctx), crate::nav::MoveStatus::Paused as u32);
    }
    /// Goes to z -5 when it begins, and pauses at the links it comes to.
    static LINK_GOER_CLASS: NosClass = NosClass {
        name: c"FakeLinkGoer".as_ptr(),
        ticks: false,
        on_begin: link_goer_begin,
        on_move_reached_link: link_goer_reached,
        ..CLASS
    };
    static LINK_GOERS: Goers = Goers([&LINK_GOER_CLASS]);
    unsafe extern "C" fn link_goer_game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 1 };
        LINK_GOERS.0.as_ptr()
    }

    /// Navigation Links through the C table: set and read back, on the way, told to
    /// the class, which pauses there; resumed.
    #[test]
    fn navigation_links_from_cpp() {
        let mut app = test_app(60.0);
        app.add_cpp_game(link_goer_game);
        spawn_object(app.world_mut(), &crate::testing::floor());
        let mut curtain = crate::testing::solid(crate::level::Shape::Cuboid { size: [1.6, 2.0, 0.1] }, Transform::from_xyz(0.0, 1.0, -2.0));
        curtain.collision.filter = "No Collision".into();
        let link = spawn_object(app.world_mut(), &curtain);
        let data = LevelObjectData::new("g", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("FakeLinkGoer"));
        let g = spawn_object(app.world_mut(), &data);
        {
            let mut actx = ActorContext { ecs: app.world_mut(), entity: g };
            let ctx = &mut actx as *mut ActorContext as Ctx;
            assert!(!(API.nav_is_navigation_link)(ctx, link.to_bits()));
            assert!((API.nav_set_navigation_link)(ctx, link.to_bits(), true) && (API.nav_is_navigation_link)(ctx, link.to_bits()));
            assert!(!(API.nav_set_navigation_link)(ctx, 0, true) && !(API.nav_is_navigation_link)(ctx, 0), "none");
        }
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: g };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let (from, to) = (NosVec3 { x: 0.0, y: 0.0, z: 0.0 }, NosVec3 { x: 0.0, y: 0.0, z: -5.0 });
        assert_eq!((API.nav_links_on_path)(ctx, from, to, std::ptr::null_mut(), 0), 1, "how many, with no room");
        let mut out = [0u64; 2];
        assert_eq!((API.nav_links_on_path)(ctx, from, to, out.as_mut_ptr(), 2), 1);
        assert_eq!(out[0], link.to_bits());
        run(&mut app, 2.0);
        assert_eq!(*LINKS_REACHED.lock().unwrap(), [link.to_bits()]);
        let z = app.world().get::<Transform>(g).unwrap().translation.z;
        assert!(z > -1.6 && z < -0.5, "paused before it: {z}");
        let mut actx = ActorContext { ecs: app.world_mut(), entity: g };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.nav_resume)(ctx));
        run(&mut app, 2.0);
        assert!(app.world().get::<Transform>(g).unwrap().translation.z < -4.5, "went on");
    }

    /// What the listener heard: its tag, loudness, maker and place.
    static HEARD: Mutex<Vec<(String, f32, u64, [f32; 3])>> = Mutex::new(Vec::new());
    extern "C" fn listener_begin(_: *mut c_void, c: *mut NosContext) {
        let (api, ctx) = api(c);
        let me = (api.self_entity)(ctx);
        assert!((api.hearing_set_range)(ctx, me, 10.0) && (api.hearing_set_through_walls)(ctx, me, 0.5));
        assert!(!(api.hearing_set_range)(ctx, 0, 3.0) && !(api.hearing_set_through_walls)(ctx, 0, 0.0), "none");
    }
    extern "C" fn listener_heard(_: *mut c_void, _: *mut NosContext, noise: *const NosNoise) {
        // SAFETY: the engine passes a noise that lives through the call.
        let noise = unsafe { &*noise };
        HEARD.lock().unwrap().push((text(noise.tag).to_owned(), noise.loudness, noise.maker, [noise.at.x, noise.at.y, noise.at.z]));
    }
    /// Listens from when it begins.
    static LISTENER_CLASS: NosClass = NosClass {
        name: c"FakeListener".as_ptr(),
        base: std::ptr::null(),
        ticks: false,
        on_begin: listener_begin,
        on_noise_heard: listener_heard,
        ..CLASS
    };
    struct Listeners([*const NosClass; 1]);
    unsafe impl Sync for Listeners {}
    static LISTENERS: Listeners = Listeners([&LISTENER_CLASS]);
    unsafe extern "C" fn listener_game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 1 };
        LISTENERS.0.as_ptr()
    }

    #[test]
    fn noises_are_made_and_heard_from_c() {
        let mut app = test_app(60.0);
        app.add_cpp_game(listener_game);
        let data = LevelObjectData::new("Ears", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("FakeListener"));
        let listener = spawn_object(app.world_mut(), &data);
        let maker = spawn_object(app.world_mut(), &LevelObjectData::new("Maker", Transform::from_xyz(3.0, 0.0, 0.0), ObjectKind::Empty));
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: maker };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!(((API.hearing_range)(ctx, listener.to_bits()), (API.hearing_through_walls)(ctx, listener.to_bits())), (10.0, 0.5));
        assert_eq!(((API.hearing_range)(ctx, 0), (API.hearing_through_walls)(ctx, 0)), (0.0, 1.0), "none");
        let x = |x: f32| NosVec3 { x, y: 0.0, z: 0.0 };
        (API.hearing_emit)(ctx, 0, x(3.0), 1.0, 0.0, c"steps".as_ptr());
        (API.hearing_emit)(ctx, listener.to_bits(), x(1.0), 1.0, 0.0, c"its own".as_ptr());
        (API.hearing_emit)(ctx, 0, x(20.0), 1.0, 0.0, c"far".as_ptr());
        (API.hearing_emit)(ctx, 0, x(20.0), 2.5, 0.0, c"loud".as_ptr());
        (API.hearing_emit)(ctx, 0, x(3.0), 1.0, 2.0, c"short".as_ptr());
        (API.hearing_emit)(ctx, 0, x(3.0), 1.0, 0.0, std::ptr::null());
        app.update();
        let maker = maker.to_bits();
        let heard = std::mem::take(&mut *HEARD.lock().unwrap());
        assert_eq!(
            heard,
            [("steps".to_owned(), 1.0, maker, [3.0, 0.0, 0.0]), ("loud".to_owned(), 2.5, maker, [20.0, 0.0, 0.0]), (String::new(), 1.0, maker, [3.0, 0.0, 0.0])]
        );
    }

    #[test]
    fn sounds_are_faded_and_asked_from_c() {
        use crate::sound::{SoundData, SoundFile, SoundGroupLevels, Voice};
        use kira::{sound::static_sound::{StaticSoundData, StaticSoundSettings}, Frame};
        let mut app = test_app(60.0);
        let frames = (0..22_050).map(|i| Frame::from_mono((i as f32 * 0.06).sin() * 0.5)).collect();
        let data = StaticSoundData { sample_rate: 22_050, frames, settings: StaticSoundSettings::default(), slice: None };
        let file: Handle<SoundFile> = app.world().resource::<AssetServer>().load("layer.wav");
        app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&file, SoundFile::from(SoundData::Decoded(data)));
        let me = spawn_object(app.world_mut(), &LevelObjectData::new("Music", Transform::IDENTITY, ObjectKind::Empty));
        app.update(); // into Play
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let source = NosSoundSource {
            sound: c"layer.wav".as_ptr(),
            volume: 1.0,
            pitch: 1.0,
            vary_volume: 0.0,
            vary_pitch: 0.0,
            looping: true,
            pause_min: 0.0,
            pause_max: 0.0,
            fade: 0.0,
            group: c"Music".as_ptr(),
            has_attenuation: false,
            attenuation: NosAttenuation { shape: 0, radius: 1.0, size: NosVec3 { x: 1.0, y: 1.0, z: 1.0 }, falloff: 1.0, curve: 0, through_walls: 0.0 },
        };
        let everywhere = NosSoundPlace { kind: NOS_SOUND_EVERYWHERE, at: NosVec3 { x: 0.0, y: 0.0, z: 0.0 }, on: 0 };
        let voice = (API.sound_play_from)(ctx, &source, everywhere, 0.4);
        assert_ne!(voice, 0);
        assert_eq!((API.sound_play_from)(ctx, std::ptr::null(), everywhere, 0.0), 0, "no sound");
        (API.sound_set_volume)(ctx, voice, 0.0, 0.5);
        (API.sound_set_group_volume)(ctx, c"Music".as_ptr(), 0.5, 0.0);
        app.update();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.sound_is_playing)(ctx, voice) && !(API.sound_is_playing)(ctx, 0));
        let at = (API.sound_time)(ctx, voice);
        assert!((0.4..0.45).contains(&at), "from where it was started: {at}");
        assert_eq!(((API.sound_time)(ctx, 0), (API.sound_group_volume)(ctx, c"Music".as_ptr())), (0.0, 0.5));
        assert_eq!((API.sound_group_volume)(ctx, std::ptr::null()), 1.0, "none set for the default group");
        run(&mut app, 0.6);
        let voice = Entity::from_bits(voice);
        assert_eq!(app.world().get::<Voice>(voice).unwrap().volume(), 0.0, "brought down over half a second");
        assert_eq!(app.world().resource::<SoundGroupLevels>().of("Music"), 0.5);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        (API.sound_fade_out)(ctx, voice.to_bits(), 0.0);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!(!(API.sound_is_playing)(ctx, voice.to_bits()), "gone");
    }

    #[test]
    fn the_navigation_mesh_is_asked_from_c() {
        use crate::{
            level::Shape,
            nav::NavigationBounds,
            testing::{floor, solid},
        };
        let mut app = test_app(60.0);
        let bounds = ObjectKind::NavigationBounds(NavigationBounds { size: [10.0, 4.0, 10.0] });
        let wall = solid(Shape::Cuboid { size: [6.0, 2.0, 0.2] }, Transform::from_xyz(-1.0, 1.0, -1.5));
        for object in [floor(), LevelObjectData::new("Bounds", Transform::from_xyz(0.0, 2.0, 0.0), bounds)] {
            spawn_object(app.world_mut(), &object);
        }
        let wall = spawn_object(app.world_mut(), &wall);
        let thing = spawn_object(app.world_mut(), &LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty));
        let building = |app: &mut App| {
            let mut actx = ActorContext { ecs: app.world_mut(), entity: thing };
            (API.nav_is_building)(&mut actx as *mut ActorContext as Ctx)
        };
        assert!(building(&mut app));
        for _ in 0..300 {
            if !building(&mut app) {
                break;
            }
            app.update();
        }
        let mut actx = ActorContext { ecs: app.world_mut(), entity: thing };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!(!(API.nav_is_building)(ctx), "built");
        let (from, to) = (NosVec3::default(), NosVec3 { x: 0.0, y: 0.0, z: -4.0 });
        let count = (API.nav_find_path)(ctx, from, to, std::ptr::null_mut(), 0);
        assert!(count >= 3, "round the wall: {count}");
        let mut out = vec![NosVec3::default(); count as usize];
        assert_eq!((API.nav_find_path)(ctx, from, to, out.as_mut_ptr(), count - 1), count, "too little room");
        assert!(out.iter().all(|p| *p == NosVec3::default()), "none given then");
        assert_eq!((API.nav_find_path)(ctx, from, to, out.as_mut_ptr(), count), count);
        assert!(out.iter().any(|p| p.x > 2.0) && (out[count as usize - 1].z + 4.0).abs() < 0.01, "{out:?}");
        assert_eq!((API.nav_find_path)(ctx, from, NosVec3 { x: 50.0, y: 0.0, z: 0.0 }, out.as_mut_ptr(), count), 0, "off it");

        let mut on = NosVec3::default();
        assert!((API.nav_project_point)(ctx, NosVec3 { x: 1.0, y: 1.0, z: 1.0 }, NosVec3::default(), &mut on));
        assert!((on.x - 1.0).abs() < 0.01 && (on.z - 1.0).abs() < 0.01 && on.y.abs() < 0.2, "{on:?}");
        assert!(!(API.nav_project_point)(ctx, NosVec3 { x: 50.0, y: 0.0, z: 0.0 }, NosVec3::default(), &mut on));
        assert!((API.nav_project_point)(ctx, NosVec3 { x: 1.0, y: 0.0, z: 1.0 }, NosVec3::default(), std::ptr::null_mut()));
        assert!((API.nav_random_point)(ctx, from, 2.0, &mut on));
        assert!((on.x * on.x + on.z * on.z).sqrt() <= 2.001, "{on:?}");
        assert!(!(API.nav_random_point)(ctx, NosVec3 { x: 50.0, y: 0.0, z: 0.0 }, 2.0, std::ptr::null_mut()));

        // The wall set not to affect navigation: the mesh is built again without it.
        assert!((API.nav_affects_navigation)(ctx, wall.to_bits()));
        assert!((API.nav_set_affects_navigation)(ctx, wall.to_bits(), false));
        assert!(!(API.nav_affects_navigation)(ctx, wall.to_bits()));
        assert!((API.nav_is_building)(ctx), "built again");
        assert!(!(API.nav_set_affects_navigation)(ctx, 0, false) && !(API.nav_affects_navigation)(ctx, 0), "none");
        for _ in 0..300 {
            if !building(&mut app) {
                break;
            }
            app.update();
        }
        let mut actx = ActorContext { ecs: app.world_mut(), entity: thing };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.nav_find_path)(ctx, from, to, std::ptr::null_mut(), 0), 2, "straight through where it is");
    }

    /// A C++ class's `static void answers(nos::EventList&)` as its library gives it:
    /// one with a tooltip, a name longer than `actor.hpp`'s first buffer (64
    /// bytes), one without a name (left out) and one of the engine's own.
    struct Events([NosEvent; 4]);
    unsafe impl Sync for Events {}
    const LONG_EVENT: &CStr = c"open_the_trap_door_under_the_rug_slowly_while_the_lights_flicker_twice";
    static EVENTS: Events = Events([
        NosEvent { name: c"open".as_ptr(), tooltip: c"Opens it".as_ptr() },
        NosEvent { name: LONG_EVENT.as_ptr(), tooltip: std::ptr::null() },
        NosEvent { name: c"".as_ptr(), tooltip: std::ptr::null() },
        NosEvent { name: c"hide".as_ptr(), tooltip: c"Goes to its hiding place".as_ptr() },
    ]);
    static TELLER_CLASS: NosClass =
        NosClass { name: c"FakeTeller".as_ptr(), base: c"Actor".as_ptr(), events: EVENTS.0.as_ptr(), event_count: 4, ..CLASS };
    struct Tellers([*const NosClass; 1]);
    unsafe impl Sync for Tellers {}
    static TELLERS: Tellers = Tellers([&TELLER_CLASS]);
    unsafe extern "C" fn teller_game(count: *mut u32) -> *const *const NosClass {
        unsafe { *count = 1 };
        TELLERS.0.as_ptr()
    }

    #[test]
    fn the_events_an_object_answers_are_read_from_and_given_through_the_c_table() {
        let mut app = test_app(60.0);
        app.add_cpp_game(teller_game);
        let long = LONG_EVENT.to_str().unwrap();
        assert!(long.len() >= 64, "past actor.hpp's first buffer");
        // The class's, as its table says them; the one without a name left out.
        let class = &app.world().resource::<ActorRegistry>().0["FakeTeller"];
        let said: Vec<_> = class.events.iter().map(|e| (e.name.as_str(), e.tooltip.as_str())).collect();
        assert_eq!(said, [("open", "Opens it"), (long, ""), ("hide", "Goes to its hiding place")]);

        let lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
        let lamp = spawn_object(app.world_mut(), &lamp);
        let teller = LevelObjectData::new("Teller", Transform::IDENTITY, ObjectKind::Empty);
        let teller = spawn_object(app.world_mut(), &teller);
        run(&mut app, 0.1);
        // Its class named, not made: only what it says it answers is read.
        app.world_mut().entity_mut(teller).insert(ActorData::new("FakeTeller"));
        let gone = app.world_mut().spawn_empty().id();
        app.world_mut().despawn(gone);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: lamp };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.light_add_spot_light)(ctx, lamp.to_bits()));
        let names = |ctx: Ctx, of: Entity| -> Vec<String> {
            let count = (API.events_answered_count)(ctx, of.to_bits());
            (0..count)
                .map(|i| {
                    let mut out = [0 as c_char; 128];
                    let length = (API.events_answered_at)(ctx, of.to_bits(), i, out.as_mut_ptr(), 128);
                    let name = unsafe { CStr::from_ptr(out.as_ptr()) }.to_str().unwrap().to_owned();
                    assert_eq!(length as usize, name.len());
                    name
                })
                .collect()
        };
        assert_eq!(names(ctx, lamp), ["turn_on", "turn_off", "toggle", "show", "hide"]);
        assert_eq!(names(ctx, teller), ["open", long, "hide", "show"], "its own hide, then the engine's show");
        assert_eq!((API.events_answered_count)(ctx, 0), 0, "nothing");
        assert_eq!((API.events_answered_count)(ctx, gone.to_bits()), 0, "gone");
        let mut out = [7 as c_char; 8];
        assert_eq!((API.events_answered_at)(ctx, lamp.to_bits(), 5, out.as_mut_ptr(), 8), 0, "past the end");
        assert_eq!((API.events_answered_at)(ctx, gone.to_bits(), 0, out.as_mut_ptr(), 8), 0);
        assert_eq!(out[0], 7, "nothing written");
        // A buffer too small (actor.hpp's first try): cut short, ended, the whole length given.
        let length = (API.events_answered_at)(ctx, teller.to_bits(), 1, out.as_mut_ptr(), 8);
        assert_eq!(length as usize, long.len());
        assert_eq!(unsafe { CStr::from_ptr(out.as_ptr()) }.to_str().unwrap(), &long[..7]);
        assert_eq!((API.events_answered_at)(ctx, teller.to_bits(), 1, std::ptr::null_mut(), 0) as usize, long.len(), "only asked how long");
    }

    #[test]
    fn flags_counts_and_saves_through_the_c_table() {
        let folder = std::env::temp_dir().join(format!("nos_engine_cpp_saves_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut app = test_app(60.0);
        app.insert_resource(crate::saves::SaveFolder(Some(folder.clone())));
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        // Not UTF-8, or none: no name.
        let not_utf8 = [0xff_u8 as c_char, 0x41, 0];
        (API.game_set_flag)(ctx, not_utf8.as_ptr(), true);
        (API.game_set_flag)(ctx, std::ptr::null(), true);
        assert_eq!((API.game_add_to_count)(ctx, not_utf8.as_ptr(), 3), 0);
        assert!(!(API.game_flag)(ctx, not_utf8.as_ptr()) && !(API.game_flag)(ctx, std::ptr::null()));
        (API.game_set_flag)(ctx, c"tape taken".as_ptr(), true);
        (API.game_set_count)(ctx, c"cold spots".as_ptr(), 2);
        assert_eq!((API.game_add_to_count)(ctx, c"cold spots".as_ptr(), -5), -3);
        assert!((API.game_flag)(ctx, c"tape taken".as_ptr()));
        assert_eq!((API.game_count)(ctx, c"cold spots".as_ptr()), -3);
        assert!((API.saves_save)(ctx, c"Slot 1".as_ptr()));
        assert!(!(API.saves_save)(ctx, c"../Slot 1".as_ptr()) && !(API.saves_save)(ctx, not_utf8.as_ptr()));
        assert!(!(API.saves_save)(ctx, std::ptr::null()));
        (API.game_clear)(ctx);
        assert!(!(API.game_flag)(ctx, c"tape taken".as_ptr()));
        assert!((API.saves_exists)(ctx, c"Slot 1".as_ptr()) && (API.saves_load)(ctx, c"Slot 1".as_ptr()));
        assert!((API.game_flag)(ctx, c"tape taken".as_ptr()));
        assert_eq!((API.game_count)(ctx, c"cold spots".as_ptr()), -3);
        assert!((API.saves_remove)(ctx, c"Slot 1".as_ptr()) && !(API.saves_exists)(ctx, c"Slot 1".as_ptr()));
        assert!(!(API.saves_load)(ctx, c"Slot 1".as_ptr()));
        let left = std::fs::read_dir(&folder).unwrap().count();
        assert_eq!(left, 0, "nothing written but the slot");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The files group through the C table: nothing read or found for no path, one
    /// that isn't UTF-8 or one out of assets/, and a length of 0 then (a file that's
    /// there gives its length + 1: the Apartment's credits test reads one).
    #[test]
    fn files_through_the_c_table_read_nothing_out_of_assets() {
        let mut app = test_app(60.0);
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let not_utf8 = [0xff_u8 as c_char, 0x41, 0];
        let mut out = [1 as c_char; 8];
        for path in [std::ptr::null(), not_utf8.as_ptr(), c"".as_ptr(), c"../Cargo.toml".as_ptr(), c"no such file.txt".as_ptr()] {
            assert_eq!((API.files_load_text)(ctx, path, out.as_mut_ptr(), out.len() as u32), 0);
        }
        assert_eq!((API.files_load_text)(ctx, c"../Cargo.toml".as_ptr(), std::ptr::null_mut(), 0), 0);
        assert_eq!((API.files_find)(ctx, c"..".as_ptr(), c"*".as_ptr(), true, out.as_mut_ptr(), out.len() as u32), 0, "nothing out of assets/");
        assert_eq!(out[0], 0, "an empty text written");
        assert_eq!((API.files_find)(ctx, not_utf8.as_ptr(), c"*".as_ptr(), true, std::ptr::null_mut(), 0), 0);
        assert_eq!((API.files_find)(ctx, c"".as_ptr(), not_utf8.as_ptr(), true, std::ptr::null_mut(), 0), 0);
    }

    /// The tables group through the C table: rows' names one a line, cut to the room
    /// given with their whole length; a row found in any case; no row for a kind that
    /// isn't C++'s (here a Rust one, with no table), none for text that isn't UTF-8 or
    /// none given. (The Apartment's tests read rows from C++: DataProbe.cpp, Notice.)
    #[test]
    fn tables_through_the_c_table_give_row_names_and_nothing_for_what_isnt_there() {
        use crate::actor::{ClassFields, DataAppExt, DataAssets, GameData};
        #[derive(Default, serde::Serialize, serde::Deserialize, ClassFields)]
        #[serde(default)]
        struct Line {
            text: String,
        }
        impl GameData for Line {}
        let folder = std::env::temp_dir().join(format!("nos_c_tables_{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Text")).unwrap();
        let rows = r#"(kind: "Line", rows: [(name: "Hello"), (name: "Good Night", fields: {"text": "Bye"})])"#;
        std::fs::write(folder.join("Text/Lines.table.ron"), rows).unwrap();
        let mut app = test_app(60.0);
        app.add_data::<Line>();
        app.world_mut().resource_mut::<DataAssets>().read_from(&folder);
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let not_utf8 = [0xff_u8 as c_char, 0x41, 0];
        let mut out = [1 as c_char; 8];
        let whole = "Hello\nGood Night";
        assert_eq!((API.tables_row_names)(ctx, c"Lines".as_ptr(), out.as_mut_ptr(), out.len() as u32), whole.len() as u32);
        // SAFETY: the engine ended the text with a 0 in the room given.
        assert_eq!(unsafe { CStr::from_ptr(out.as_ptr()) }.to_str().unwrap(), &whole[..7], "cut to the room given");
        assert_eq!((API.tables_row_names)(ctx, c"Text/Lines.table.ron".as_ptr(), std::ptr::null_mut(), 0), whole.len() as u32);
        for none in [std::ptr::null(), not_utf8.as_ptr(), c"Nowhere".as_ptr()] {
            assert_eq!((API.tables_row_names)(ctx, none, out.as_mut_ptr(), out.len() as u32), 0);
            assert_eq!(out[0], 0, "an empty text written");
            assert!(!(API.tables_has_row)(ctx, none, c"Hello".as_ptr()));
        }
        assert!((API.tables_has_row)(ctx, c"Lines".as_ptr(), c"good night".as_ptr()), "in any case");
        assert!(!(API.tables_has_row)(ctx, c"Lines".as_ptr(), not_utf8.as_ptr()) && !(API.tables_has_row)(ctx, c"Lines".as_ptr(), std::ptr::null()));
        assert!((API.tables_row)(ctx, c"Lines".as_ptr(), std::ptr::null(), c"Hello".as_ptr()).is_null(), "a Rust kind's rows aren't C++ objects");
        assert!((API.tables_row)(ctx, not_utf8.as_ptr(), std::ptr::null(), c"Hello".as_ptr()).is_null());
        assert!((API.tables_row)(ctx, c"Lines".as_ptr(), std::ptr::null(), not_utf8.as_ptr()).is_null());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The curves group through the C table: a number, a colour (sRGB, as set) and a
    /// vector at a time, and a curve's time range, each written where C++ says (or
    /// only answered, given nowhere); false, and nothing written, for a curve that isn't
    /// there, is of another kind, or text that isn't UTF-8.
    #[test]
    fn curves_through_the_c_table_give_values_and_nothing_for_what_isnt_there() {
        use crate::actor::DataAssets;
        let folder = std::env::temp_dir().join(format!("nos_c_curves_{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Data")).unwrap();
        let lamp = "(kind: Number, channels: [(keys: [(time: 1.0, value: 0.0, interpolation: Linear), (time: 3.0, value: 2.0)])])";
        std::fs::write(folder.join("Data/Lamp.curve.ron"), lamp).unwrap();
        let tint = "(kind: Colour, channels: [(keys: [(time: 0.0, value: 0.5)]), (keys: [(time: 0.0, value: 0.25)]), (), (keys: [(time: 0.0, value: 0.75)])])";
        std::fs::write(folder.join("Data/Tint.curve.ron"), tint).unwrap();
        std::fs::write(folder.join("Data/Path.curve.ron"), "(kind: Vector, channels: [(), (), (keys: [(time: 0.0, value: -2.0)])])").unwrap();
        let mut app = test_app(60.0);
        app.world_mut().resource_mut::<DataAssets>().read_from(&folder);
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let not_utf8 = [0xff_u8 as c_char, 0x41, 0];

        let mut value = -1.0;
        assert!((API.curves_value)(ctx, c"Lamp".as_ptr(), 2.0, &mut value) && value == 1.0, "{value}");
        assert!((API.curves_value)(ctx, c"Data/Lamp.curve.ron".as_ptr(), 0.0, std::ptr::null_mut()), "answered, written nowhere");
        let mut colour = NosColour::default();
        assert!((API.curves_colour)(ctx, c"Tint".as_ptr(), 5.0, &mut colour));
        assert_eq!(colour, NosColour { r: 0.5, g: 0.25, b: 0.0, a: 0.75 });
        let mut point = NosVec3::default();
        assert!((API.curves_vector)(ctx, c"Path".as_ptr(), 0.0, &mut point) && point == NosVec3 { x: 0.0, y: 0.0, z: -2.0 });
        let (mut first, mut last) = (-1.0, -1.0);
        assert!((API.curves_time_range)(ctx, c"Lamp".as_ptr(), &mut first, &mut last) && (first, last) == (1.0, 3.0));
        assert!((API.curves_time_range)(ctx, c"Tint".as_ptr(), std::ptr::null_mut(), std::ptr::null_mut()));

        for none in [std::ptr::null(), not_utf8.as_ptr(), c"Nowhere".as_ptr(), c"Tint".as_ptr()] {
            let mut value = 9.0;
            assert!(!(API.curves_value)(ctx, none, 0.0, &mut value) && value == 9.0, "nothing written");
        }
        assert!(!(API.curves_colour)(ctx, c"Lamp".as_ptr(), 0.0, &mut colour) && !(API.curves_vector)(ctx, c"Tint".as_ptr(), 0.0, &mut point), "another kind");
        assert!(!(API.curves_time_range)(ctx, not_utf8.as_ptr(), &mut first, &mut last) && !(API.curves_time_range)(ctx, c"Nowhere".as_ptr(), &mut first, &mut last));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The particles group through the C table: no system, one that isn't UTF-8 or
    /// isn't there plays nothing (0); nothing attached to no object or with a point
    /// that isn't UTF-8; on and off of no entity or what isn't particles do nothing.
    /// (The Apartment's tests play one from C++: ParticleProbe.cpp, EventZone.)
    #[test]
    fn particles_through_the_c_table_play_nothing_for_what_isnt_there() {
        let mut app = crate::testing::test_app_with(60.0, crate::particles::ParticlesPlugin);
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let not_utf8 = [0xff_u8 as c_char, 0x41, 0];
        let at: NosTransform = Transform::IDENTITY.into();
        for system in [std::ptr::null(), not_utf8.as_ptr(), c"".as_ptr(), c"No Such.particles.ron".as_ptr()] {
            assert_eq!((API.particles_spawn_at)(ctx, system, at), 0);
            assert_eq!((API.particles_spawn_attached)(ctx, system, someone.to_bits(), c"".as_ptr(), at), 0);
        }
        assert_eq!((API.particles_spawn_attached)(ctx, c"No Such.particles.ron".as_ptr(), 0, c"".as_ptr(), at), 0);
        assert_eq!((API.particles_spawn_attached)(ctx, c"No Such.particles.ron".as_ptr(), someone.to_bits(), not_utf8.as_ptr(), at), 0);
        for particles in [0, someone.to_bits(), u64::MAX] {
            (API.particles_activate)(ctx, particles, true);
            (API.particles_deactivate)(ctx, particles);
            assert!(!(API.particles_is_active)(ctx, particles));
        }
        // With options, and user parameters: the same refusals; a name that's none, not
        // UTF-8 or no parameter, a value that isn't a number, set nothing.
        for system in [std::ptr::null(), not_utf8.as_ptr(), c"".as_ptr(), c"No Such.particles.ron".as_ptr()] {
            assert_eq!((API.particles_spawn_at_with)(ctx, system, at, false, false), 0);
            assert_eq!((API.particles_spawn_attached_with)(ctx, system, someone.to_bits(), c"".as_ptr(), at, true, false), 0);
        }
        assert_eq!((API.particles_spawn_attached_with)(ctx, c"No Such.particles.ron".as_ptr(), 0, c"".as_ptr(), at, true, true), 0);
        assert_eq!((API.particles_spawn_attached_with)(ctx, c"No Such.particles.ron".as_ptr(), someone.to_bits(), not_utf8.as_ptr(), at, true, true), 0);
        let folder = std::env::temp_dir().join(format!("nos_cpp_particles_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Amount.particles.ron");
        let text = r#"(parameters: [(name: "Amount", value: Number(1.0))], emitters: [(name: "Pops", particles: (rate: 0.0, burst: 4, duration: 0.2), bindings: [(setting: Burst, parameter: "Amount")])])"#;
        std::fs::write(&path, text).unwrap();
        let path = std::ffi::CString::new(path.to_string_lossy().into_owned()).unwrap();
        let made = (API.particles_spawn_at_with)(ctx, path.as_ptr(), at, false, false);
        assert_ne!(made, 0, "played, waiting");
        assert!(!(API.particles_is_active)(ctx, made));
        let white = NosColour { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
        for particles in [0, someone.to_bits(), u64::MAX, made] {
            for name in [std::ptr::null(), not_utf8.as_ptr(), c"".as_ptr(), c"No Such".as_ptr(), c"Amount".as_ptr()] {
                (API.particles_set_number)(ctx, particles, name, f32::NAN);
                (API.particles_set_colour)(ctx, particles, name, white);
            }
        }
        let amount = |world: &World| crate::particles::parameter_value(world, Entity::from_bits(made), "Amount");
        assert_eq!(amount(actx.ecs), Some(crate::particles::ParameterValue::Number(1.0)), "none of those set it");
        (API.particles_set_number)(ctx, made, c"Amount".as_ptr(), 3.0);
        assert_eq!(amount(actx.ecs), Some(crate::particles::ParameterValue::Number(3.0)));
        let attached = (API.particles_spawn_attached_with)(ctx, path.as_ptr(), someone.to_bits(), c"".as_ptr(), at, false, true);
        assert!(attached != 0 && (API.particles_is_active)(ctx, attached));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The player's volumes and the game's values kept for them, through the C
    /// table: a nameless or non-UTF-8 name keeps nothing and gives the default;
    /// an empty group is the Default Group; saved with `settings_save`.
    #[test]
    fn the_players_volumes_and_values_through_the_c_table() {
        use crate::{
            project::{ProjectSettings, ProjectSound},
            settings::{ScreenSettings, UserSettings},
        };
        let dir = std::env::temp_dir().join(format!("nos_engine_cpp_player_settings_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join(crate::settings::USER_SETTINGS_FILE);
        let mut app = test_app(60.0);
        let sound = ProjectSound { default_group: "Effects".into(), ..default() };
        app.insert_resource(ProjectSettings { sound, ..default() });
        app.insert_resource(UserSettings::new(ScreenSettings::default(), Some(file.clone())));
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let not_utf8 = [0xff_u8 as c_char, 0x41, 0];

        assert_eq!((API.settings_master_volume)(ctx), 1.0);
        (API.settings_set_master_volume)(ctx, 0.5);
        (API.settings_set_sound_group_volume)(ctx, c"Music".as_ptr(), 2.0);
        (API.settings_set_sound_group_volume)(ctx, std::ptr::null(), 0.25);
        assert_eq!((API.settings_master_volume)(ctx), 0.5);
        assert_eq!((API.settings_sound_group_volume)(ctx, c"Music".as_ptr()), 1.0, "at most 1");
        assert_eq!((API.settings_sound_group_volume)(ctx, c"Effects".as_ptr()), 0.25, "none: the Default Group");
        assert_eq!((API.settings_sound_group_volume)(ctx, not_utf8.as_ptr()), 0.25);

        (API.settings_set_number)(ctx, c"mouse_speed".as_ptr(), 1.5);
        (API.settings_set_number)(ctx, not_utf8.as_ptr(), 9.0);
        (API.settings_set_number)(ctx, c"broken".as_ptr(), f32::NAN);
        assert_eq!((API.settings_number)(ctx, c"mouse_speed".as_ptr(), 1.0), 1.5);
        assert_eq!((API.settings_number)(ctx, c"broken".as_ptr(), 1.0), 1.0, "not a number: not kept");
        assert_eq!((API.settings_number)(ctx, std::ptr::null(), 3.0), 3.0);
        (API.settings_set_flag)(ctx, c"invert_mouse".as_ptr(), false);
        (API.settings_set_flag)(ctx, std::ptr::null(), true);
        assert!(!(API.settings_flag)(ctx, c"invert_mouse".as_ptr(), true), "off is kept");
        assert!((API.settings_flag)(ctx, c"other".as_ptr(), true) && !(API.settings_flag)(ctx, not_utf8.as_ptr(), false));
        (API.settings_set_text)(ctx, c"language".as_ptr(), c"Deutsch".as_ptr());
        (API.settings_set_text)(ctx, c"name".as_ptr(), std::ptr::null());
        let mut out = [0 as c_char; 64];
        assert_eq!((API.settings_text)(ctx, c"language".as_ptr(), c"English".as_ptr(), out.as_mut_ptr(), 64), 7);
        // SAFETY: put_text ended it with a NUL.
        assert_eq!(unsafe { CStr::from_ptr(out.as_ptr()) }, c"Deutsch");
        assert_eq!((API.settings_text)(ctx, c"name".as_ptr(), c"Someone".as_ptr(), out.as_mut_ptr(), 64), 0, "kept empty");
        assert_eq!((API.settings_text)(ctx, c"none".as_ptr(), c"English".as_ptr(), out.as_mut_ptr(), 64), 7);
        assert_eq!(unsafe { CStr::from_ptr(out.as_ptr()) }, c"English", "the default");
        assert_eq!((API.settings_text)(ctx, std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), 0), 0);

        assert!((API.settings_save)(ctx));
        let read = UserSettings::new(ScreenSettings::default(), Some(file));
        assert_eq!((read.chosen_volumes().master, read.chosen_volumes().group("Effects")), (0.5, 0.25));
        assert_eq!((read.values().number("mouse_speed"), read.values().text("language")), (Some(1.5), Some("Deutsch")));
        (API.settings_reset_to_defaults)(ctx);
        assert_eq!((API.settings_master_volume)(ctx), 1.0, "reset: full volumes");
        assert_eq!((API.settings_number)(ctx, c"mouse_speed".as_ptr(), 1.0), 1.5, "the values stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The player's keys through the C table: played at once over the game's,
    /// in the player's settings and saved with them; an unknown key, a null or
    /// non-UTF-8 context binds nothing; unbound, reset by row and all.
    #[test]
    fn the_players_keys_through_the_c_table() {
        use crate::settings::{ScreenSettings, UserSettings};
        let dir = std::env::temp_dir().join(format!("nos_engine_cpp_player_keys_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join(crate::settings::USER_SETTINGS_FILE);
        let mut app = test_app(60.0);
        app.insert_resource(UserSettings::new(ScreenSettings::default(), Some(file.clone())));
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let not_utf8 = [0xff_u8 as c_char, 0x41, 0];
        let up = NosVec3 { x: 0.0, y: 1.0, z: 0.0 };
        let plain = NosVec3 { x: 1.0, y: 0.0, z: 0.0 };
        let first_key = |ctx: Ctx, action: &CStr| {
            let mut out = [0 as c_char; 32];
            (API.input_key_for_action)(ctx, action.as_ptr(), 0, out.as_mut_ptr(), 32);
            // SAFETY: put_text ended it with a NUL.
            unsafe { CStr::from_ptr(out.as_ptr()) }.to_str().unwrap().to_owned()
        };

        assert!((API.input_bind_key)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"W".as_ptr(), up));
        assert!((API.input_bind_key)(ctx, c"Walk".as_ptr(), c"Jump".as_ptr(), c"Space".as_ptr(), plain));
        (API.input_add_context)(ctx, c"Walk".as_ptr(), 0, true);
        assert!((API.input_bind_player_key)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"Up".as_ptr(), up));
        assert!(!(API.input_bind_player_key)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"Nope".as_ptr(), up));
        assert!(!(API.input_bind_player_key)(ctx, std::ptr::null(), c"Move".as_ptr(), c"Q".as_ptr(), up));
        assert!(!(API.input_bind_player_key)(ctx, not_utf8.as_ptr(), c"Move".as_ptr(), c"Q".as_ptr(), up));
        assert_eq!(first_key(ctx, c"Move"), "Up", "played at once");
        let mut value = NosVec3 { x: 0.0, y: 0.0, z: 0.0 };
        assert!((API.input_binding_value)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"Up".as_ptr(), &mut value));
        assert_eq!((value.x, value.y, value.z), (0.0, 1.0, 0.0), "the row's value");
        assert!((API.input_unbind_player_key)(ctx, c"Walk".as_ptr(), c"Jump".as_ptr(), plain));
        assert!(!(API.input_unbind_player_key)(ctx, c"Walk".as_ptr(), std::ptr::null(), plain));
        assert_eq!((API.input_key_count_for_action)(ctx, c"Jump".as_ptr()), 0, "no key");
        assert_eq!(actx.ecs.resource::<UserSettings>().player_keys().rows().len(), 2, "in the player's settings");
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.settings_save)(ctx));
        let read = UserSettings::new(ScreenSettings::default(), Some(file));
        assert_eq!(read.player_keys().key("Walk", "Move", Vec3::Y), InputKey::from_name("Up").map(Some));

        assert!((API.input_reset_player_key)(ctx, c"Walk".as_ptr(), c"Jump".as_ptr(), plain));
        assert!(!(API.input_reset_player_key)(ctx, c"Walk".as_ptr(), c"Jump".as_ptr(), plain), "none now");
        assert_eq!(first_key(ctx, c"Jump"), "Space");
        (API.input_reset_player_keys)(ctx);
        assert_eq!(first_key(ctx, c"Move"), "W");
        assert!(actx.ecs.resource::<UserSettings>().player_keys().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The levels' entries and the game's numbers and texts through the C table; a name
    /// or text too long for C++'s room is cut short, its whole length given.
    #[test]
    fn levels_numbers_and_texts_through_the_c_table() {
        let mut app = test_app(60.0);
        let someone = LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty);
        let someone = spawn_object(app.world_mut(), &someone);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: someone };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let s = someone.to_bits();
        let mut out = [0 as c_char; 5];
        assert_eq!((API.world_name_of)(ctx, s, out.as_mut_ptr(), 5), 7);
        // SAFETY: put_text ended it with a NUL.
        assert_eq!(unsafe { CStr::from_ptr(out.as_ptr()) }, c"Some");
        assert_eq!((API.world_name_of)(ctx, 0, out.as_mut_ptr(), 5), 0, "no object");
        assert_eq!((API.world_level)(ctx, std::ptr::null_mut(), 0), 0, "not opened from a file");
        assert!(!(API.world_load_level)(ctx, c"levels/None Such.level.ron".as_ptr()));
        assert!(!(API.world_load_level)(ctx, std::ptr::null()));
        (API.world_keep_across_levels)(ctx, s, true);
        assert!((API.world_is_kept_across_levels)(ctx, s) && !(API.world_is_kept_across_levels)(ctx, 0));
        (API.world_keep_across_levels)(ctx, s, false);
        (API.world_keep_across_levels)(ctx, 0, true);
        assert!(!(API.world_is_kept_across_levels)(ctx, s));
        assert!(!(API.world_is_loading_level)(ctx));
        assert_eq!((API.world_level_loading_progress)(ctx), 1.0);
        (API.game_set_number)(ctx, c"battery".as_ptr(), 0.75);
        (API.game_set_text)(ctx, c"carried".as_ptr(), c"Video Tape".as_ptr());
        (API.game_set_text)(ctx, std::ptr::null(), c"nameless".as_ptr());
        assert_eq!((API.game_number)(ctx, c"battery".as_ptr()), 0.75);
        let mut out = [0 as c_char; 64];
        assert_eq!((API.game_text)(ctx, c"carried".as_ptr(), out.as_mut_ptr(), 64), 10);
        // SAFETY: as above.
        assert_eq!(unsafe { CStr::from_ptr(out.as_ptr()) }, c"Video Tape");
        assert_eq!((API.game_text)(ctx, c"nameless".as_ptr(), out.as_mut_ptr(), 64), 0);
        (API.world_quit)(ctx);
        app.update();
        assert_eq!(*app.world().resource::<State<crate::EngineMode>>().get(), crate::EngineMode::Editing, "Play stops");
    }

    #[test]
    fn lights_are_added_and_set_and_attached_things_lag_from_cpp() {
        let mut app = test_app(60.0);
        let view = app.world_mut().spawn((Transform::from_xyz(0.0, 1.5, 0.0), crate::player::PlayerCamera)).id();
        let torch = LevelObjectData::new("Torch", Transform::IDENTITY, ObjectKind::Empty);
        let torch = spawn_object(app.world_mut(), &torch);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: torch };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let t = torch.to_bits();
        assert!(!(API.light_set_intensity)(ctx, t, 1.0), "not a light yet");
        assert_eq!((API.light_colour)(ctx, t), NosColour::default(), "transparent black");
        assert!((API.light_add_spot_light)(ctx, t));
        assert!(!(API.light_add_spot_light)(ctx, t));
        assert!((API.light_set_intensity)(ctx, t, 2.5));
        assert!((API.light_set_colour)(ctx, t, NosColour { r: 1.0, g: 0.5, b: 0.0, a: 1.0 }));
        assert!((API.light_set_range)(ctx, t, 9.0));
        assert!((API.light_set_cone_angle)(ctx, t, 30.0));
        assert_eq!((API.light_intensity)(ctx, t), 2.5);
        assert_eq!((API.light_colour)(ctx, t), NosColour { r: 1.0, g: 0.5, b: 0.0, a: 1.0 });
        assert_eq!(((API.light_range)(ctx, t), (API.light_cone_angle)(ctx, t)), (9.0, 30.0));
        assert!((API.light_is_visible)(ctx, t));
        assert!((API.light_set_visible)(ctx, t, false));
        assert!(!(API.light_is_visible)(ctx, t));
        assert!(!(API.light_set_visible)(ctx, 0, false), "nothing");
        assert!((API.light_casts_shadows)(ctx, t));
        assert!((API.light_set_cast_shadows)(ctx, t, false));
        assert!(!(API.light_casts_shadows)(ctx, t));
        assert_eq!((API.light_fog_glow)(ctx, t), 1.0);
        assert!((API.light_set_fog_glow)(ctx, t, 2.0));
        assert_eq!((API.light_fog_glow)(ctx, t), 2.0);
        assert!(!(API.light_set_fog_glow)(ctx, 0, 2.0) && (API.light_fog_glow)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_fades_evenly)(ctx, t));
        assert!((API.light_set_fades_evenly)(ctx, t, true) && (API.light_fades_evenly)(ctx, t));
        assert!(!(API.light_set_fades_evenly)(ctx, 0, true) && !(API.light_fades_evenly)(ctx, 0), "nothing");
        assert_eq!(((API.light_fade_curve)(ctx, t), (API.light_shine)(ctx, t)), (2.0, 1.0), "as every light");
        assert!((API.light_set_fade_curve)(ctx, t, 8.0) && (API.light_fade_curve)(ctx, t) == 8.0);
        assert!((API.light_set_shine)(ctx, t, 0.5) && (API.light_shine)(ctx, t) == 0.5);
        assert!(!(API.light_set_bounce)(ctx, t, 2.0) && (API.light_bounce)(ctx, t) == 0.0, "an added spot has no bounce");
        assert!(!(API.light_set_fade_curve)(ctx, 0, 8.0) && (API.light_fade_curve)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_set_shine)(ctx, 0, 0.5) && (API.light_shine)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_set_bounce)(ctx, 0, 2.0) && (API.light_bounce)(ctx, 0) == 0.0, "nothing");
        assert_eq!(((API.light_bulb_size)(ctx, t), (API.light_shadow_offset)(ctx, t), (API.light_shadow_offset_on_slopes)(ctx, t)), (0.0, 0.02, 1.8), "as every spot");
        assert!((API.light_set_bulb_size)(ctx, t, 0.3) && (API.light_bulb_size)(ctx, t) == 0.3);
        assert!((API.light_set_shadow_offset)(ctx, t, 0.1) && (API.light_shadow_offset)(ctx, t) == 0.1);
        assert!((API.light_set_shadow_offset_on_slopes)(ctx, t, 3.0) && (API.light_shadow_offset_on_slopes)(ctx, t) == 3.0);
        assert!((API.light_shadows_in_fog)(ctx, t) && (API.light_set_shadows_in_fog)(ctx, t, false) && !(API.light_shadows_in_fog)(ctx, t));
        assert!(!(API.light_set_bulb_size)(ctx, 0, 0.3) && (API.light_bulb_size)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_set_shadow_offset)(ctx, 0, 0.1) && (API.light_shadow_offset)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_set_shadow_offset_on_slopes)(ctx, 0, 3.0) && (API.light_shadow_offset_on_slopes)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_set_shadows_in_fog)(ctx, 0, true) && !(API.light_shadows_in_fog)(ctx, 0), "nothing");
        assert_eq!((API.light_warmth)(ctx, t), 6500.0, "white");
        assert!((API.light_set_warmth)(ctx, t, 2700.0) && (API.light_warmth)(ctx, t) == 2700.0);
        assert!(!(API.light_set_warmth)(ctx, 0, 2700.0) && (API.light_warmth)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_colour_from_warmth)(ctx, t));
        assert!((API.light_set_colour_from_warmth)(ctx, t, true) && (API.light_colour_from_warmth)(ctx, t));
        assert!(!(API.light_set_colour_from_warmth)(ctx, 0, true) && !(API.light_colour_from_warmth)(ctx, 0), "nothing");
        let groups = |of: u64| [1, 2, 3].map(|group| (API.light_in_group)(ctx, of, group));
        assert_eq!(groups(t), [true, false, false], "as every light");
        assert!((API.light_set_groups)(ctx, t, false, true, true));
        assert_eq!(groups(t), [false, true, true]);
        assert!(!(API.light_in_group)(ctx, t, 0) && !(API.light_in_group)(ctx, t, i32::MAX), "no such group");
        assert!(!(API.light_set_groups)(ctx, 0, true, true, true) && groups(0) == [false; 3], "nothing");
        assert!(!(API.light_set_tube_length)(ctx, t, 2.0) && (API.light_tube_length)(ctx, t) == 0.0, "a spot has no tube");
        assert!(!(API.light_set_tube_length)(ctx, 0, 2.0) && (API.light_tube_length)(ctx, 0) == 0.0, "nothing");
        assert!(!(API.light_set_cast_shadows)(ctx, 0, true) && !(API.light_casts_shadows)(ctx, 0), "nothing");

        assert_eq!((API.camera_arm_object)(ctx), 0, "no player, no arm");
        (API.transform_attach)(ctx, t, (API.camera_object)(ctx), Transform::IDENTITY.into());
        (API.transform_set_attach_lag)(ctx, t, 0.0, 5.0);
        run(&mut app, 0.1);
        app.world_mut().get_mut::<Transform>(view).unwrap().rotation = Quat::from_rotation_y(1.0);
        run(&mut app, 0.05);
        let turned = app.world().get::<GlobalTransform>(torch).unwrap().compute_transform().rotation;
        let yaw = turned.to_euler(EulerRot::YXZ).0;
        assert!(yaw > 0.05 && yaw < 0.9, "turns after the view: {yaw}");
    }

    #[test]
    fn characters_jump_turn_and_the_view_moves_back_from_cpp() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &crate::testing::floor());
        let player = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player);
        let p = spawn_object(app.world_mut(), &player);
        run(&mut app, 0.5);
        app.world_mut().get_mut::<Pawn>(p).unwrap().yaw = std::f32::consts::FRAC_PI_2;
        let mut actx = ActorContext { ecs: app.world_mut(), entity: p };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let turn: Quat = (API.motion_control_rotation)(ctx).into();
        assert!((turn * Vec3::NEG_Z).abs_diff_eq(Vec3::NEG_X, 1e-5), "a quarter turn left looks to -X");
        (API.motion_add_yaw_input)(ctx, std::f32::consts::PI);
        let turn: Quat = (API.motion_control_rotation)(ctx).into();
        assert!((turn * Vec3::NEG_Z).abs_diff_eq(Vec3::X, 1e-5), "half a turn right looks to +X");
        (API.camera_set_view_pitch_limits)(ctx, -0.5, 0.25);
        assert_eq!(((API.camera_view_pitch_min)(ctx), (API.camera_view_pitch_max)(ctx)), (-0.5, 0.25));
        (API.motion_add_pitch_input)(ctx, 0.2);
        (API.motion_add_pitch_input)(ctx, 0.2);
        let turn: Quat = (API.motion_control_rotation)(ctx).into();
        assert!(((turn * Vec3::NEG_Z).y - 0.25f32.sin()).abs() < 1e-5, "looks up as far as allowed");
        assert!(!(API.movement_orient_to_movement)(ctx), "the player faces where it looks");
        (API.movement_set_orient_to_movement)(ctx, true);
        assert!((API.movement_orient_to_movement)(ctx));
        assert_eq!((API.camera_arm_length)(ctx), 0.0, "first person");
        (API.camera_set_arm_length)(ctx, 3.0);
        assert_eq!((API.camera_arm_length)(ctx), 3.0);
        (API.camera_set_arm_length)(ctx, -1.0);
        assert_eq!((API.camera_arm_length)(ctx), 0.0, "never below 0");
        (API.movement_jump)(ctx);
        (API.movement_stop_jumping)(ctx);
        run(&mut app, 0.2);
        let height = |app: &App| app.world().get::<Transform>(p).unwrap().translation.y;
        assert!(height(&app) < 0.05, "taken back: {}", height(&app));
        let mut actx = ActorContext { ecs: app.world_mut(), entity: p };
        (API.movement_jump)(&mut actx as *mut ActorContext as Ctx);
        run(&mut app, 0.2);
        assert!(height(&app) > 0.5, "jumped: {}", height(&app));
        let mut actx = ActorContext { ecs: app.world_mut(), entity: p };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        (API.movement_jump)(ctx);
        let jump = actx.ecs.get::<Pawn>(p).unwrap().jump;
        assert!(jump, "asked in the air");
        run(&mut app, 0.05);
        assert!(!app.world().get::<Pawn>(p).unwrap().jump, "but not kept until it lands");
    }

    #[test]
    fn world_time_counts_from_play() {
        let mut app = test_app(60.0);
        run(&mut app, 0.5);
        stop(&mut app);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.5);
        let me = app.world_mut().spawn(Transform::default()).id();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let (since_play, since_start) = ((API.world_time_seconds)(ctx), app.world().resource::<Time>().elapsed_secs());
        assert!(since_play > 0.4 && since_play < 0.6 && since_start > 0.9, "{since_play} {since_start}");
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        (API.log_write)(ctx, 1, c"a warning with the actor's name".as_ptr());
        assert_eq!((API.self_entity)(ctx), me.to_bits());
    }

    #[test]
    fn a_prefab_from_cpp_is_made_only_with_room_for_all_of_it() {
        let mut app = test_app(60.0);
        let me = spawn_object(app.world_mut(), &LevelObjectData::new("me", Transform::IDENTITY, ObjectKind::Empty));
        let folder = std::env::temp_dir().join(format!("nos_cpp_prefab_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Pair.prefab.ron");
        let pair = ["a", "b"].map(|name| LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty));
        crate::prefab::Prefab::new(pair.to_vec()).save(&file).unwrap();
        let path = CString::new(file.to_str().unwrap()).unwrap();
        let at = NosTransform::from(Transform::IDENTITY);
        let count = |app: &mut App| app.world_mut().query::<&super::super::SpawnedInPlay>().iter(app.world()).count();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;

        // Too little room: nothing made, how many there are given back.
        assert_eq!((API.world_spawn_prefab)(ctx, path.as_ptr(), at, std::ptr::null_mut(), 0), 2);
        let mut out = [7u64; 2];
        assert_eq!((API.world_spawn_prefab)(ctx, path.as_ptr(), at, out.as_mut_ptr(), 1), 2);
        assert_eq!(out, [7, 7], "untouched");
        assert_eq!(count(&mut app), 0, "nothing made");

        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.world_spawn_prefab)(ctx, path.as_ptr(), at, out.as_mut_ptr(), 2), 2);
        let missing = CString::new("No/Such.prefab.ron").unwrap();
        assert_eq!((API.world_spawn_prefab)(ctx, missing.as_ptr(), at, out.as_mut_ptr(), 2), 0);
        assert_eq!((API.world_spawn_prefab)(ctx, std::ptr::null(), at, out.as_mut_ptr(), 2), 0, "no path: nothing");
        let names: Vec<_> = out.iter().map(|b| app.world().get::<Name>(Entity::from_bits(*b)).unwrap().as_str().to_owned()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(count(&mut app), 2, "made once");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn tags_from_cpp() {
        let mut app = test_app(60.0);
        let data = LevelObjectData {
            tags: vec!["Item.Key.Red".into(), "Pickup".into()],
            ..LevelObjectData::new("key", Transform::IDENTITY, ObjectKind::Empty)
        };
        let key = spawn_object(app.world_mut(), &data).to_bits();
        spawn_object(app.world_mut(), &LevelObjectData { name: "other".into(), ..data });
        let mut actx = ActorContext { ecs: app.world_mut(), entity: Entity::from_bits(key) };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let t = |s: &str| CString::new(s).unwrap();

        assert!((API.tags_has)(ctx, key, t("Item.Key").as_ptr()));
        assert!(!(API.tags_has)(ctx, key, t("Door").as_ptr()));
        assert!(!(API.tags_has)(ctx, 0, t("Pickup").as_ptr()));
        assert_eq!((API.tags_count)(ctx, key), 2);
        assert_eq!((API.tags_count)(ctx, 0), 0);

        // Cut to fit, with the whole length given back.
        let mut buf = [1 as c_char; 5];
        assert_eq!((API.tags_at)(ctx, key, 0, buf.as_mut_ptr(), 5), 12);
        assert_eq!(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str(), Ok("Item"));
        assert_eq!((API.tags_at)(ctx, key, 1, buf.as_mut_ptr(), 5), 6);
        assert_eq!((API.tags_at)(ctx, key, 2, buf.as_mut_ptr(), 5), 0);
        assert_eq!((API.tags_at)(ctx, key, 0, std::ptr::null_mut(), 0), 12);

        let mut out = [0u64; 1];
        assert_eq!((API.world_all_with_tag)(ctx, t("Pickup").as_ptr(), std::ptr::null_mut(), 0), 2);
        assert_eq!((API.world_all_with_tag)(ctx, t("Pickup").as_ptr(), out.as_mut_ptr(), 1), 2);
        assert_eq!(out, [key], "only as many as there's room for, in order");
        assert_eq!((API.world_all_with_tag)(ctx, t("Candle").as_ptr(), out.as_mut_ptr(), 1), 0);
    }

    #[test]
    fn rays_view_and_solid_from_cpp() {
        let mut app = test_app(60.0);
        app.world_mut().spawn((Transform::default(), PlayerCamera));
        let player = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player);
        spawn_object(app.world_mut(), &crate::testing::floor());
        spawn_object(app.world_mut(), &player);
        let mut box_data = crate::testing::solid(
            crate::level::Shape::Cuboid { size: [1.0; 3] },
            Transform::from_xyz(0.0, 1.5, -2.0),
        );
        box_data.tags = vec!["Pickup".into()];
        let thing = spawn_object(app.world_mut(), &box_data);
        let mut behind = LevelObjectData { transform: (&Transform::from_xyz(0.0, 1.5, -5.0)).into(), ..box_data };
        behind.collision.physics_material = "Physics/Brick.physmat.ron".into();
        let behind = spawn_object(app.world_mut(), &behind);
        let bricks = crate::physics::material::given(&[("Physics/Brick.physmat.ron", "(surface: \"Brick\")")]);
        app.world_mut().resource_mut::<crate::actor::DataAssets>().read_instead(bricks);
        run(&mut app, 0.3);
        // The player's look: from the view point, as the player's own class
        // (so the player is left out).
        let player = app.world_mut().query_filtered::<Entity, With<crate::player::PlayerController>>().single(app.world()).unwrap();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: player };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let view: Transform = (API.camera_view_point)(ctx).into();
        assert!(view.forward().abs_diff_eq(Vec3::NEG_Z, 0.01));
        let (eyes, ahead) = (view.translation, |m: f32| NosVec3::from(view.translation + view.forward() * m));

        let mut hit = NosHit::default();
        assert!((API.physics_cast_ray)(ctx, eyes.into(), ahead(3.0), std::ptr::null(), 0, &mut hit));
        assert_eq!(hit.object, thing.to_bits());
        assert!((hit.normal.z - 1.0).abs() < 0.01 && hit.distance > 1.0);
        assert!(!(API.physics_cast_ray)(ctx, eyes.into(), ahead(1.0), std::ptr::null(), 0, &mut hit));
        let none = std::ptr::null_mut();
        assert!((API.physics_cast_ray)(ctx, eyes.into(), ahead(3.0), std::ptr::null(), 0, none), "no room for the hit is fine");
        let ignore = [thing.to_bits(), 0];
        assert_eq!(hit.physics_material, 0, "made of none");
        assert!((API.physics_cast_ray)(ctx, eyes.into(), ahead(10.0), ignore.as_ptr(), 2, &mut hit));
        assert_eq!(hit.object, behind.to_bits(), "past the one left out");
        // What it's made of, by its number.
        let named = |f: extern "C" fn(Ctx, u32, *mut c_char, u32) -> u32, number: u32| {
            let mut out = [0 as c_char; 64];
            let length = f(ctx, number, out.as_mut_ptr(), 64);
            // SAFETY: the API ends what it writes with a 0.
            let text = unsafe { std::ffi::CStr::from_ptr(out.as_ptr()) }.to_string_lossy().into_owned();
            (length, text)
        };
        assert_ne!(hit.physics_material, 0);
        assert_eq!(named(API.physics_material_path, hit.physics_material), (25, "Physics/Brick.physmat.ron".into()));
        assert_eq!(named(API.physics_material_surface, hit.physics_material), (5, "Brick".into()));
        assert_eq!(named(API.physics_material_path, 0), (0, String::new()));
        assert_eq!(named(API.physics_material_surface, 0), (7, "Default".into()));
        assert_eq!(named(API.physics_material_surface, 99), (7, "Default".into()), "no such number");
        assert_eq!((API.physics_material_path)(ctx, hit.physics_material, std::ptr::null_mut(), 0), 25, "only the length");

        // As the first box's class: it leaves itself out.
        let mut actx = ActorContext { ecs: app.world_mut(), entity: thing };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let (from, to) = (NosVec3 { x: 0.0, y: 1.5, z: -1.0 }, NosVec3 { x: 0.0, y: 1.5, z: -11.0 });
        assert!((API.physics_cast_ray)(ctx, from, to, std::ptr::null(), 0, &mut hit));
        assert_eq!(hit.object, behind.to_bits(), "not itself");
        let ignore = [behind.to_bits()];
        assert!(!(API.physics_cast_ray)(ctx, from, to, ignore.as_ptr(), 1, &mut hit));

        (API.tags_add)(ctx, thing.to_bits(), c"Held".as_ptr());
        assert_eq!((API.tags_count)(ctx, thing.to_bits()), 2);
        (API.tags_remove)(ctx, thing.to_bits(), c"Pickup".as_ptr());
        assert!(!(API.tags_has)(ctx, thing.to_bits(), c"Pickup".as_ptr()));
        (API.physics_set_collision_enabled)(ctx, thing.to_bits(), false);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: player };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.physics_cast_ray)(ctx, eyes.into(), ahead(10.0), std::ptr::null(), 0, &mut hit));
        assert_eq!(hit.object, behind.to_bits(), "through it");
    }

    #[test]
    fn an_objects_components_from_cpp() {
        use crate::level::{LevelObjectData, ObjectComponentData, ObjectKind};
        let mut app = test_app(60.0);
        let mut lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
        lamp.components = vec![ObjectComponentData::new("Point Light", "Bulb").unwrap(), ObjectComponentData::new("Sound", "Buzz").unwrap()];
        let lamp = spawn_object(app.world_mut(), &lamp);
        let bare = spawn_object(app.world_mut(), &LevelObjectData::new("Bare", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: lamp };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let bulb = (API.components_find)(ctx, lamp.to_bits(), c"Bulb".as_ptr());
        assert_ne!(bulb, 0);
        assert_eq!((API.components_find)(ctx, lamp.to_bits(), c"Shade".as_ptr()), 0, "none of that name");
        assert_eq!((API.components_find)(ctx, bare.to_bits(), c"Bulb".as_ptr()), 0);
        assert_eq!((API.components_find)(ctx, 0, c"Bulb".as_ptr()), 0, "no object");
        let mut out = [0u64; 1];
        assert_eq!((API.components_list)(ctx, lamp.to_bits(), out.as_mut_ptr(), 1), 2, "how many, with room for one");
        assert_eq!(out[0], bulb);
        assert_eq!((API.components_list)(ctx, lamp.to_bits(), std::ptr::null_mut(), 0), 2);
        assert_eq!((API.components_owner_of)(ctx, bulb), lamp.to_bits());
        assert_eq!((API.components_owner_of)(ctx, lamp.to_bits()), 0, "an object is no component");
        let mut name = [0 as c_char; 3];
        assert_eq!((API.components_name_of)(ctx, bulb, name.as_mut_ptr(), 3), 4, "its whole length");
        assert_eq!(unsafe { CStr::from_ptr(name.as_ptr()) }.to_str().unwrap(), "Bu", "as much as there's room for");
        assert_eq!((API.components_name_of)(ctx, lamp.to_bits(), name.as_mut_ptr(), 3), 0);
        // What its kind's functions take.
        assert!((API.light_set_intensity)(ctx, bulb, 4.0));
        assert_eq!((API.light_intensity)(ctx, bulb), 4.0);
    }

    /// A component put on another of its object's and back, from C++.
    #[test]
    fn a_component_on_a_component_from_cpp() {
        use crate::level::{LevelObjectData, ObjectComponentData, ObjectKind};
        let mut app = test_app(60.0);
        let mut lamp = LevelObjectData::new("Lamp", Transform::from_xyz(1.0, 0.0, 0.0), ObjectKind::Empty);
        let mut arm = ObjectComponentData::new("Point Light", "Arm").unwrap();
        arm.transform = (&Transform::from_xyz(0.0, 2.0, 0.0)).into();
        lamp.components = vec![arm, ObjectComponentData::new("Sound", "Buzz").unwrap()];
        let lamp = spawn_object(app.world_mut(), &lamp);
        let bare = spawn_object(app.world_mut(), &LevelObjectData::new("Bare", Transform::IDENTITY, ObjectKind::Empty));
        let mut fixed = LevelObjectData::new("Fixed", Transform::IDENTITY, ObjectKind::Empty).with_static();
        fixed.add_component("Point Light");
        fixed.add_component("Sound");
        let fixed = spawn_object(app.world_mut(), &fixed);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: lamp };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let baked = (API.components_find)(ctx, fixed.to_bits(), c"Point Light".as_ptr());
        let sound = (API.components_find)(ctx, fixed.to_bits(), c"Sound".as_ptr());
        let none = NosTransform::from(Transform::IDENTITY);
        assert!(!(API.components_attach_to)(ctx, baked, sound, c"".as_ptr(), none, NosAttachRules::default()), "a Baked light stays");
        let arm = (API.components_find)(ctx, lamp.to_bits(), c"Arm".as_ptr());
        let buzz = (API.components_find)(ctx, lamp.to_bits(), c"Buzz".as_ptr());
        let snap = NosAttachRules::default();
        let up = NosTransform::from(Transform::from_xyz(0.0, 0.5, 0.0));
        assert_eq!((API.components_attach_parent)(ctx, buzz), lamp.to_bits(), "on its object");
        assert!((API.components_attach_to)(ctx, buzz, arm, c"".as_ptr(), up, snap));
        assert_eq!((API.components_attach_parent)(ctx, buzz), arm);
        assert!(!(API.components_attach_to)(ctx, arm, buzz, c"".as_ptr(), up, snap), "a loop");
        assert!(!(API.components_attach_to)(ctx, buzz, bare.to_bits(), c"".as_ptr(), up, snap), "another object");
        assert!(!(API.components_attach_to)(ctx, buzz, arm, c"Tip".as_ptr(), up, snap), "no such point");
        assert!(!(API.components_attach_to)(ctx, lamp.to_bits(), arm, c"".as_ptr(), up, snap), "an object is no component");
        assert_eq!((API.components_owner_of)(ctx, buzz), lamp.to_bits(), "still its object's");
        (API.components_detach)(ctx, buzz);
        assert_eq!((API.components_attach_parent)(ctx, buzz), lamp.to_bits());
        assert_eq!((API.components_attach_parent)(ctx, lamp.to_bits()), 0);
        let buzz = Entity::from_bits(buzz);
        let at = crate::actor::world_transform(app.world(), buzz).translation;
        assert!(at.abs_diff_eq(Vec3::new(1.0, 2.5, 0.0), 1e-5), "where it was on the arm: {at}");
    }

    #[test]
    fn collision_filters_responses_and_rays_of_a_kind_from_cpp() {
        let mut app = test_app(60.0);
        let shape = crate::level::Shape::Cuboid { size: [1.0; 3] };
        let block = |z: f32| crate::testing::solid(shape.clone(), Transform::from_xyz(0.0, 1.0, z)).with_static();
        let bars = spawn_object(app.world_mut(), &block(-3.0));
        let wall = spawn_object(app.world_mut(), &block(-6.0));
        run(&mut app, 0.2);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: bars };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let t = |s: &str| CString::new(s).unwrap();
        let filter_of = |ctx: Ctx, of: Entity| {
            let mut out = [0 as c_char; 32];
            let length = (API.physics_collision_filter_of)(ctx, of.to_bits(), out.as_mut_ptr(), 32);
            let name = unsafe { CStr::from_ptr(out.as_ptr()) }.to_str().unwrap().to_owned();
            assert_eq!(length as usize, name.len());
            name
        };
        assert_eq!(filter_of(ctx, bars), "Solid", "a Static object's own");
        assert_eq!((API.physics_collision_filter_of)(ctx, bars.to_bits(), std::ptr::null_mut(), 0), 5, "its length with no room");
        assert_eq!((API.physics_collision_response_of)(ctx, bars.to_bits(), t("Sight").as_ptr()), NOS_RESPONSE_BLOCK);
        (API.physics_set_collision_response)(ctx, bars.to_bits(), t("Sight").as_ptr(), NOS_RESPONSE_IGNORE);
        (API.physics_set_collision_response)(ctx, bars.to_bits(), t("Sight").as_ptr(), 7);
        assert_eq!(filter_of(ctx, bars), "Custom");
        assert_eq!((API.physics_collision_response_of)(ctx, bars.to_bits(), t("Sight").as_ptr()), NOS_RESPONSE_IGNORE, "7 is no response");
        assert_eq!((API.physics_collision_response_of)(ctx, bars.to_bits(), t("Character").as_ptr()), NOS_RESPONSE_BLOCK);
        assert!(!(API.physics_overlap_events_of)(ctx, bars.to_bits()), "Static: off");
        (API.physics_set_overlap_events)(ctx, bars.to_bits(), true);
        assert!((API.physics_overlap_events_of)(ctx, bars.to_bits()));
        (API.physics_set_hit_events)(ctx, bars.to_bits(), false);
        assert!(!(API.physics_hit_events_of)(ctx, bars.to_bits()));
        (API.physics_set_collision_filter)(ctx, wall.to_bits(), t("Overlap All").as_ptr());
        assert_eq!(filter_of(ctx, wall), "Overlap All");
        run(&mut app, 0.1);

        // As another's class: a ray leaves out the object whose class casts it.
        let eye = app.world_mut().spawn_empty().id();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: eye };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let (from, to) = (NosVec3 { x: 0.0, y: 1.0, z: 0.0 }, NosVec3 { x: 0.0, y: 1.0, z: -20.0 });
        let mut hit = NosHit::default();
        let none = std::ptr::null();
        assert!(!(API.physics_cast_ray)(ctx, from, to, none, 0, &mut hit), "Sight through the bars, the wall only overlaps it");
        assert!((API.physics_cast_ray_of_kind)(ctx, from, to, t("Camera").as_ptr(), none, 0, &mut hit));
        assert_eq!(hit.object, bars.to_bits(), "the bars still stop the camera");
        assert!(!(API.physics_cast_ray_of_kind)(ctx, from, to, t("Sight").as_ptr(), none, 0, &mut hit));
        assert!(!(API.physics_cast_ray_of_kind)(ctx, from, to, std::ptr::null(), none, 0, &mut hit), "no kind: Sight");
    }

    #[test]
    fn attach_bounds_and_overlaps_from_cpp() {
        let mut app = test_app(60.0);
        let view = app.world_mut().spawn((Transform::from_xyz(0.0, 1.5, 0.0), PlayerCamera)).id();
        let shape = crate::level::Shape::Cuboid { size: [1.0; 3] };
        let thing = spawn_object(app.world_mut(), &crate::testing::solid(shape.clone(), Transform::from_xyz(0.0, 0.5, -3.0)));
        let me = spawn_object(app.world_mut(), &crate::testing::solid(shape, Transform::from_xyz(5.0, 0.5, 0.0)));
        run(&mut app, 0.2);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;

        let mut bounds = NosBounds::default();
        assert!((API.transform_bounds_of)(ctx, thing.to_bits(), &mut bounds));
        assert_eq!((Vec3::from(bounds.center), Vec3::from(bounds.half_size)), (Vec3::new(0.0, 0.5, -3.0), Vec3::splat(0.5)));
        assert!(!(API.transform_bounds_of)(ctx, 0, &mut bounds));

        // Across its surface: a box wholly inside a mesh touches none of it.
        let (centre, half) = (NosVec3 { x: 0.0, y: 1.0, z: -3.0 }, NosVec3 { x: 0.2, y: 0.2, z: 0.2 });
        let turn = NosQuat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };
        let mut out = [0u64; 2];
        assert_eq!((API.physics_overlap_box)(ctx, centre, half, turn, std::ptr::null(), 0, out.as_mut_ptr(), 2), 1);
        assert_eq!(out[0], thing.to_bits());
        let ignore = [thing.to_bits()];
        assert_eq!((API.physics_overlap_box)(ctx, centre, half, turn, ignore.as_ptr(), 1, std::ptr::null_mut(), 0), 0);

        assert_eq!((API.camera_object)(ctx), view.to_bits());
        let ahead: NosTransform = Transform::from_xyz(0.0, 0.0, -1.0).into();
        (API.transform_attach)(ctx, thing.to_bits(), view.to_bits(), ahead);
        assert_eq!(actx.get::<ChildOf>(thing).map(ChildOf::parent), Some(view));
        let ctx = &mut actx as *mut ActorContext as Ctx;
        (API.transform_detach)(ctx, thing.to_bits());
        assert!(actx.get::<ChildOf>(thing).is_none());
        assert_eq!(actx.get::<Transform>(thing).unwrap().translation, Vec3::new(0.0, 1.5, -1.0));
    }

    #[test]
    fn draw_mode_and_show_flags_from_cpp() {
        let mut app = test_app(60.0);
        let me = app.world_mut().spawn(Transform::default()).id();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.screen_draw_mode)(ctx), DrawMode::Lit.index());
        (API.screen_set_draw_mode)(ctx, DrawMode::LightingOnly.index());
        (API.screen_set_draw_mode)(ctx, 99); // not one: left alone
        assert_eq!((API.screen_draw_mode)(ctx), 4);
        assert!((API.screen_show_flag)(ctx, 0));
        (API.screen_set_show_flag)(ctx, 0, false);
        (API.screen_set_show_flag)(ctx, 7, false);
        assert!(!(API.screen_show_flag)(ctx, 0) && (API.screen_show_flag)(ctx, 1) && !(API.screen_show_flag)(ctx, 7));
        (API.screen_set_show_flag)(ctx, 3, false);
        assert!(!(API.screen_show_flag)(ctx, 3), "the wind");
        assert_eq!(*app.world().resource::<DrawMode>(), DrawMode::LightingOnly);
        assert!(!app.world().resource::<crate::render::draw_mode::ShowFlags>().fog);
    }

    #[test]
    fn screen_effects_from_cpp() {
        use crate::render::screen_effect::ScreenEffects;
        let mut app = test_app(60.0);
        let view = app.world_mut().spawn(Camera3d::default()).id();
        let me = app.world_mut().spawn(Transform::default()).id();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let (v, shader, noise) = (view.to_bits(), c"Shaders/Tape.wgsl".as_ptr(), c"noise".as_ptr());
        assert!((API.screen_add_effect)(ctx, v, shader, 0.5));
        assert!(!(API.screen_add_effect)(ctx, me.to_bits(), shader, 1.0), "not a camera");
        assert!(!(API.screen_add_effect)(ctx, 0, shader, 1.0), "no object");
        assert!(!(API.screen_add_effect)(ctx, v, std::ptr::null(), 1.0), "no file");
        assert!((API.screen_set_effect_value)(ctx, v, shader, noise, 0.25));
        assert_eq!((API.screen_effect_value)(ctx, v, shader, noise), 0.25);
        assert_eq!((API.screen_effect_value)(ctx, 0, shader, noise), 0.0);
        let (tint, red) = (c"tint".as_ptr(), NosVec4 { x: 1.0, y: 0.0, z: 0.0, w: 1.0 });
        assert!((API.screen_set_effect_vector)(ctx, v, shader, tint, red));
        assert_eq!((API.screen_effect_vector)(ctx, v, shader, tint), red);
        assert!(!(API.screen_set_effect_vector)(ctx, 0, shader, tint, red), "no object");
        assert_eq!((API.screen_effect_vector)(ctx, v, shader, std::ptr::null()), NosVec4::default(), "no name: not set");
        let effects = actx.get::<ScreenEffects>(view).unwrap();
        assert_eq!((effects.0[0].shader.as_str(), effects.0[0].weight), ("Shaders/Tape.wgsl", 0.5));
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.screen_remove_effect)(ctx, v, shader));
        assert!(!(API.screen_remove_effect)(ctx, v, shader));
        assert!(!(API.screen_set_effect_value)(ctx, v, shader, noise, 1.0), "not on any more");
        assert!(!(API.screen_set_effect_vector)(ctx, v, shader, tint, red), "not on any more");
    }

    #[test]
    fn a_cameras_picture_and_the_players_effects_from_cpp() {
        let mut app = test_app(60.0);
        let picture = crate::render::picture::PictureSettings { bloom: Some(2.0), ..default() };
        let everywhere = crate::render::post_process_volume::PostProcessVolume { unbound: true, picture, ..default() };
        let everywhere = crate::level::LevelObjectData::new("Effect Volume", Transform::IDENTITY, crate::level::ObjectKind::PostProcessVolume(everywhere));
        crate::level::spawn_object(app.world_mut(), &everywhere);
        let view = app.world_mut().spawn(Camera3d::default()).id();
        let me = app.world_mut().spawn(Transform::default()).id();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let (v, bloom) = (view.to_bits(), PictureSetting::Bloom as u32);
        assert_eq!((API.screen_picture_value)(ctx, v, bloom), 2.0, "the Effect Volume's, everywhere");
        assert!((API.screen_set_picture_value)(ctx, v, bloom, 0.25));
        assert_eq!((API.screen_picture_value)(ctx, v, bloom), 0.25);
        assert!((API.screen_set_picture_value)(ctx, v, bloom, 900.0));
        assert_eq!((API.screen_picture_value)(ctx, v, bloom), 4.0, "kept in range");
        assert!(!(API.screen_set_picture_value)(ctx, v, bloom, f32::NAN), "not a number");
        assert!((API.screen_reset_picture_value)(ctx, v, bloom));
        assert_eq!((API.screen_picture_value)(ctx, v, bloom), 2.0, "the Effect Volume's again");
        for not_a_camera in [me.to_bits(), 0, u64::MAX] {
            assert!(!(API.screen_set_picture_value)(ctx, not_a_camera, bloom, 1.0));
            assert!(!(API.screen_reset_picture_value)(ctx, not_a_camera, bloom));
            assert_eq!((API.screen_picture_value)(ctx, not_a_camera, bloom), 0.0);
        }
        let (occlusion, radius) = (PictureSetting::AmbientOcclusion as u32, PictureSetting::OcclusionRadius as u32);
        assert!((API.screen_set_picture_value)(ctx, v, occlusion, 2.0) && (API.screen_set_picture_value)(ctx, v, radius, 0.0));
        assert_eq!((API.screen_picture_value)(ctx, v, occlusion), 2.0);
        assert_eq!((API.screen_picture_value)(ctx, v, radius), 0.05, "kept in range");
        let set = [
            (PictureSetting::VolumetricFog, 0.04, 0.04),
            (PictureSetting::FogBrightness, 7.0, 1.0),
            (PictureSetting::FogScattering, -2.0, -0.9),
            (PictureSetting::FogDistance, 25.0, 25.0),
            (PictureSetting::FogBakedLight, 0.5, 0.5),
            (PictureSetting::FogBakedLight, 20.0, 8.0),
        ];
        for (setting, value, kept) in set {
            assert!((API.screen_set_picture_value)(ctx, v, setting as u32, value));
            assert_eq!((API.screen_picture_value)(ctx, v, setting as u32), kept, "{setting:?}");
        }
        assert!(!(API.screen_set_picture_value)(ctx, v, 99, 1.0), "no such setting");
        assert!(!(API.screen_reset_picture_value)(ctx, v, 99));
        assert_eq!((API.screen_picture_value)(ctx, v, 99), 0.0);

        assert!((API.settings_tone_mapping_enabled)(ctx));
        assert_eq!((API.settings_bloom_quality)(ctx), EffectQuality::Medium.index());
        (API.settings_set_tone_mapping_enabled)(ctx, false);
        (API.settings_set_bloom_quality)(ctx, EffectQuality::High.index());
        (API.settings_set_bloom_quality)(ctx, 99); // not one: left alone
        assert!(!(API.settings_tone_mapping_enabled)(ctx));
        assert_eq!((API.settings_bloom_quality)(ctx), 3);
        assert_eq!((API.settings_ambient_occlusion_quality)(ctx), EffectQuality::Medium.index());
        (API.settings_set_ambient_occlusion_quality)(ctx, EffectQuality::Low.index());
        (API.settings_set_ambient_occlusion_quality)(ctx, 99); // not one: left alone
        assert_eq!((API.settings_ambient_occlusion_quality)(ctx), 1);
        assert_eq!((API.settings_volumetric_fog_quality)(ctx), EffectQuality::Medium.index());
        (API.settings_set_volumetric_fog_quality)(ctx, EffectQuality::Off.index());
        (API.settings_set_volumetric_fog_quality)(ctx, 99); // not one: left alone
        assert_eq!((API.settings_volumetric_fog_quality)(ctx), 0);
        assert_eq!((API.settings_material_quality)(ctx), MaterialQuality::High.index());
        (API.settings_set_material_quality)(ctx, MaterialQuality::Low.index());
        (API.settings_set_material_quality)(ctx, 3); // not one: left alone
        assert_eq!((API.settings_material_quality)(ctx), 0);
        (API.settings_apply)(ctx);
        let used = actx.ecs.get_resource::<crate::settings::UserSettings>().unwrap().applied().clone();
        assert_eq!((used.tone_mapping, used.bloom_quality), (false, EffectQuality::High));
        assert_eq!(used.ambient_occlusion_quality, EffectQuality::Low);
        assert_eq!(used.volumetric_fog_quality, EffectQuality::Off);
        assert_eq!(used.material_quality, MaterialQuality::Low);
    }

    #[test]
    fn the_skys_time_the_wind_and_the_suns_light_from_cpp() {
        let mut app = test_app(60.0);
        let sky = LevelObjectData::new("Sky", Transform::IDENTITY, ObjectKind::Sky(default()));
        let thing = LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty);
        let me = spawn_object(app.world_mut(), &thing);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!(!(API.sky_set_time_of_day)(ctx, 7.0), "no sky");
        spawn_object(app.world_mut(), &sky);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.sky_time_of_day)(ctx), -1.0, "none set");
        assert!((API.sky_set_time_of_day)(ctx, 18.5));
        assert_eq!((API.sky_time_of_day)(ctx), 18.5);
        assert_eq!((API.sky_wind_strength)(ctx), 1.0);
        (API.sky_set_wind_strength)(ctx, 2.5);
        assert_eq!((API.sky_wind_strength)(ctx), 2.5);
        assert!((API.sky_set_wind_direction)(ctx, Vec3::NEG_Z.into()) && !(API.sky_set_wind_direction)(ctx, Vec3::ZERO.into()));
        assert!(Vec3::from((API.sky_wind_direction)(ctx)).abs_diff_eq(Vec3::NEG_Z, 1e-6));

        // The sun is the level's Directional Light, a light as any other.
        let sun = LevelObjectData::new("Sun", Transform::IDENTITY, ObjectKind::DirectionalLight(default()));
        let sun = spawn_object(app.world_mut(), &sun).to_bits();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.light_casts_shadows)(ctx, sun) && (API.light_set_cast_shadows)(ctx, sun, false) && !(API.light_casts_shadows)(ctx, sun));
        assert!((API.light_set_fog_glow)(ctx, sun, 5.0) && (API.light_fog_glow)(ctx, sun) == 5.0);
        assert!((API.light_set_intensity)(ctx, sun, 3.0) && (API.light_intensity)(ctx, sun) == 3.0);
        assert!((API.light_set_visible)(ctx, sun, false) && !(API.light_is_visible)(ctx, sun));
        use crate::{level::LevelObject, render::LightMobility};
        assert_eq!((API.light_mobility)(ctx, sun), LightMobility::Dynamic.index());
        // A Baked one is as placed: its setters refuse; while a time of day moves it, it's Dynamic.
        let entity = Entity::from_bits(sun);
        if let ObjectKind::DirectionalLight(light) = &mut app.world_mut().get_mut::<LevelObject>(entity).unwrap().0 {
            light.mobility = LightMobility::Baked;
        }
        use crate::render::{sky::Sky, time_of_day::{day_at, DayNow}, NosEnvironment};
        app.world_mut().insert_resource(DayNow(Some(day_at(18.5, &Sky::default(), &NosEnvironment::default()))));
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.light_mobility)(ctx, sun), LightMobility::Dynamic.index(), "the sky's time of day moves it");
        assert!((API.light_set_intensity)(ctx, sun, 2.0));
        app.world_mut().insert_resource(DayNow(None));
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert_eq!((API.light_mobility)(ctx, sun), LightMobility::Baked.index());
        assert!(!(API.light_set_intensity)(ctx, sun, 1.0) && (API.light_intensity)(ctx, sun) == 2.0, "refused");
    }

    #[test]
    fn senses_from_cpp() {
        let mut app = test_app(60.0);
        app.world_mut().spawn(crate::testing::player_camera()).insert(Transform::from_xyz(0.0, 1.5, 0.0));
        spawn_object(app.world_mut(), &crate::testing::floor());
        let mannequin = |name, x, z| LevelObjectData::new(name, Transform::from_xyz(x, 0.0, z), ObjectKind::Mannequin);
        let me = spawn_object(app.world_mut(), &mannequin("Me", 0.0, -4.0));
        let behind = spawn_object(app.world_mut(), &mannequin("Behind", -3.0, 4.0));
        let wall = crate::testing::solid(crate::level::Shape::Cuboid { size: [3.0, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, 6.0));
        let far = spawn_object(app.world_mut(), &mannequin("Far", 0.0, 8.0));
        spawn_object(app.world_mut(), &wall);
        for e in [me, behind, far] {
            app.world_mut().entity_mut(e).insert(Character::default());
        }
        run(&mut app, 0.3);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.rendering_was_drawn_of)(ctx, me.to_bits(), 0.2), "in front of the camera");
        assert!(!(API.rendering_was_drawn_of)(ctx, behind.to_bits(), 0.2), "behind it");
        assert!(!(API.rendering_was_drawn_of)(ctx, 0, 1.0), "no object");
        assert!((API.rendering_casts_shadows)(ctx, behind.to_bits()));
        assert!((API.rendering_set_cast_shadows)(ctx, behind.to_bits(), false));
        assert!(!(API.rendering_casts_shadows)(ctx, behind.to_bits()));
        assert!(!(API.rendering_set_cast_shadows)(ctx, 0, true) && !(API.rendering_casts_shadows)(ctx, 0), "no object");
        let groups = |of: u64| [1, 2, 3].map(|group| (API.rendering_in_light_group)(ctx, of, group));
        assert_eq!(groups(behind.to_bits()), [true, false, false], "as every object");
        assert!((API.rendering_set_light_groups)(ctx, behind.to_bits(), false, false, true));
        assert_eq!(groups(behind.to_bits()), [false, false, true]);
        assert!(!(API.rendering_in_light_group)(ctx, behind.to_bits(), -1), "no such group");
        assert!(!(API.rendering_set_light_groups)(ctx, 0, true, true, true) && groups(0) == [false; 3], "no object");
        assert!((API.sight_has_line_to)(ctx, behind.to_bits()));
        assert!(!(API.sight_has_line_to)(ctx, far.to_bits()), "behind the wall");
        assert!(!(API.sight_has_line_to)(ctx, 0));
        let above = NosVec3 { x: 0.0, y: 20.0, z: 4.0 };
        assert!((API.sight_has_line_from)(ctx, above, far.to_bits()), "over the wall");
    }

    #[test]
    fn materials_from_cpp() {
        let mut app = test_app(60.0);
        let shape = crate::testing::solid(crate::level::Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let wall = spawn_object(app.world_mut(), &shape);
        run(&mut app, 0.1);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: wall };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let t = |s: &str| CString::new(s).unwrap();
        let read = |ask: &dyn Fn(*mut c_char, u32) -> u32| {
            let mut out = [0 as c_char; 64];
            let length = ask(out.as_mut_ptr(), 64);
            let words = unsafe { CStr::from_ptr(out.as_ptr()) }.to_str().unwrap().to_owned();
            assert_eq!(length as usize, words.len());
            words
        };
        let of = wall.to_bits();
        assert_eq!(read(&|out, size| (API.rendering_material_slot_at)(ctx, of, 0, out, size)), "Material", "a shape's one slot");
        assert_eq!((API.rendering_material_slot_at)(ctx, of, 1, std::ptr::null_mut(), 0), 0, "no second");
        let file = t("Materials/Brick.material.ron");
        assert!((API.rendering_set_material)(ctx, of, t("Material").as_ptr(), file.as_ptr()));
        assert_eq!(read(&|out, size| (API.rendering_material_of)(ctx, of, t("Material").as_ptr(), out, size)), "Materials/Brick.material.ron");
        assert!(!(API.rendering_set_material)(ctx, of, t("").as_ptr(), t("brick.png").as_ptr()), "not a material's file");
        assert!(!(API.rendering_set_material)(ctx, 0, t("").as_ptr(), file.as_ptr()), "no object");
        // Every slot at once, then its own again.
        assert!((API.rendering_set_material)(ctx, of, t("").as_ptr(), t("Materials/Tile.material.ron").as_ptr()));
        assert_eq!(read(&|out, size| (API.rendering_material_of)(ctx, of, t("Material").as_ptr(), out, size)), "Materials/Tile.material.ron");
        assert!((API.rendering_set_material)(ctx, of, t("Material").as_ptr(), t("").as_ptr()));
        assert_eq!((API.rendering_material_of)(ctx, of, t("Material").as_ptr(), std::ptr::null_mut(), 0), 0, "its own");
        assert!(app.world().get::<crate::material::MaterialSlots>(wall).is_none_or(|slots| slots.0.is_empty()));

        // Every slot of a model not there yet: said meanwhile, put in each as it comes.
        let later = spawn_object(app.world_mut(), &crate::level::LevelObjectData::new("Later", Transform::IDENTITY, crate::level::ObjectKind::Empty));
        let mut actx = ActorContext { ecs: app.world_mut(), entity: later };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let of = later.to_bits();
        assert!((API.rendering_set_material)(ctx, of, t("").as_ptr(), t("Materials/Tile.material.ron").as_ptr()));
        assert_eq!(read(&|out, size| (API.rendering_material_of)(ctx, of, t("Wood").as_ptr(), out, size)), "Materials/Tile.material.ron");
        let own = app.world_mut().resource_mut::<Assets<crate::render::NosMaterial>>().add(crate::render::NosMaterial::default());
        app.world_mut().spawn((MeshMaterial3d(own), ChildOf(later), bevy::gltf::GltfMaterialName("Wood".into())));
        // (What the look plugin does each frame.)
        bevy::ecs::system::RunSystemOnce::run_system_once(app.world_mut(), crate::material::fill_every_slot).unwrap();
        let slots = app.world().get::<crate::material::MaterialSlots>(later).map(|slots| slots.0.clone()).unwrap_or_default();
        assert_eq!(slots.get("Wood").map(String::as_str), Some("Materials/Tile.material.ron"), "{slots:?}");
        assert!(app.world().get::<crate::material::EverySlot>(later).is_none());

        // A parameter of one object's material, for it alone.
        use crate::material::{MaterialAsset, MaterialFiles, MaterialSetting, MaterialValue, MaterialValues};
        let names = [(MaterialSetting::Glow, "Glow"), (MaterialSetting::Colour, "Tint"), (MaterialSetting::Texture, "Picture")];
        let neon = MaterialAsset { glow: true, glow_brightness: 2.0, parameters: names.map(|(s, n)| (s, n.to_owned())).into_iter().collect(), ..default() };
        MaterialFiles::insert_read(app.world_mut(), "Materials/Neon.material.ron", neon);
        let mut actx = ActorContext { ecs: app.world_mut(), entity: wall };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let of = wall.to_bits();
        let (all, glow, tint, picture) = (t(""), t("Glow"), t("Tint"), t("Picture"));
        assert!(!(API.rendering_set_material_number)(ctx, of, all.as_ptr(), glow.as_ptr(), 0.0), "its own material has no parameters");
        assert!((API.rendering_set_material)(ctx, of, all.as_ptr(), t("Materials/Neon.material.ron").as_ptr()));
        assert_eq!((API.rendering_material_number)(ctx, of, all.as_ptr(), glow.as_ptr()), 2.0, "the material's");
        assert!((API.rendering_set_material_number)(ctx, of, all.as_ptr(), glow.as_ptr(), 0.5));
        assert_eq!((API.rendering_material_number)(ctx, of, t("Material").as_ptr(), glow.as_ptr()), 0.5, "its own");
        assert!(!(API.rendering_set_material_number)(ctx, of, all.as_ptr(), tint.as_ptr(), 1.0), "a colour's");
        let blue = NosColour { r: 0.0, g: 0.0, b: 1.0, a: 1.0 };
        assert!((API.rendering_set_material_colour)(ctx, of, all.as_ptr(), tint.as_ptr(), blue));
        assert_eq!(Color::from((API.rendering_material_colour)(ctx, of, all.as_ptr(), tint.as_ptr())), Color::from(blue));
        assert_eq!(Color::from((API.rendering_material_colour)(ctx, of, all.as_ptr(), t("Nope").as_ptr())).to_srgba(), Srgba::NONE, "none");
        assert!((API.rendering_set_material_texture)(ctx, of, all.as_ptr(), picture.as_ptr(), t("Textures/a.png").as_ptr()));
        assert_eq!(read(&|out, size| (API.rendering_material_texture)(ctx, of, all.as_ptr(), picture.as_ptr(), out, size)), "Textures/a.png");
        assert_eq!((API.rendering_material_texture)(ctx, of, all.as_ptr(), glow.as_ptr(), std::ptr::null_mut(), 0), 0, "not a texture's");
        assert!(!(API.rendering_set_material_number)(ctx, 0, all.as_ptr(), glow.as_ptr(), 0.0) && (API.rendering_material_number)(ctx, 0, all.as_ptr(), glow.as_ptr()) == 0.0, "no object");
        let values = app.world().get::<MaterialValues>(wall).unwrap().0["Material"].clone();
        assert_eq!(values["Glow"], MaterialValue::Number(0.5));
        // Another material in the slot: its own values are gone with the old one.
        let mut actx = ActorContext { ecs: app.world_mut(), entity: wall };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.rendering_set_material)(ctx, of, all.as_ptr(), t("Materials/Neon.material.ron").as_ptr()));
        assert_eq!((API.rendering_material_number)(ctx, of, all.as_ptr(), glow.as_ptr()), 2.0);
    }

    #[test]
    fn keys_by_their_names() {
        assert_eq!(key_code("e"), Some(KeyCode::KeyE));
        assert_eq!(key_code("7"), Some(KeyCode::Digit7));
        assert_eq!(key_code("F12"), Some(KeyCode::F12));
        assert_eq!(key_code("Space"), Some(KeyCode::Space));
        assert_eq!(key_code("F13"), Some(KeyCode::F13), "any key by Bevy's name");
        assert_eq!(key_code("comma"), Some(KeyCode::Comma));
        assert_eq!(key_code("nothing"), None);
    }

    #[test]
    fn input_actions_from_cpp() {
        use bevy::input::ButtonState;
        let mut app = test_app(60.0);
        let me = app.world_mut().spawn_empty().id();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let left = NosVec3 { x: -1.0, y: 0.0, z: 0.0 };
        assert!((API.input_bind_key)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"a".as_ptr(), left));
        assert!((API.input_bind_key)(ctx, c"Walk".as_ptr(), c"Use".as_ptr(), c"MouseLeft".as_ptr(), NosVec3 { x: 1.0, ..default() }));
        assert!(!(API.input_bind_key)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"Nothing".as_ptr(), left), "no such key");
        assert!(!(API.input_has_context)(ctx, c"Walk".as_ptr()));
        (API.input_add_context)(ctx, c"Walk".as_ptr(), 0, true);
        assert!((API.input_has_context)(ctx, c"Walk".as_ptr()));
        assert_eq!((API.input_key_count_for_action)(ctx, c"Move".as_ptr()), 1);
        let mut buf = [0 as c_char; 4];
        assert_eq!((API.input_key_for_action)(ctx, c"Use".as_ptr(), 0, buf.as_mut_ptr(), 4), 9, "MouseLeft, cut short");
        assert_eq!(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str(), Ok("Mou"));
        assert_eq!((API.input_key_for_action)(ctx, c"Move".as_ptr(), 1, buf.as_mut_ptr(), 4), 0, "only one");

        crate::testing::key(&mut app, KeyCode::KeyA, ButtonState::Pressed);
        app.update();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        let mut value = NosVec3::default();
        (API.input_action_value)(ctx, c"Move".as_ptr(), &mut value);
        assert_eq!(value, left);
        assert!((API.input_is_action_down)(ctx, c"Move".as_ptr()) && (API.input_action_started)(ctx, c"Move".as_ptr()));
        assert!(!(API.input_action_completed)(ctx, c"Move".as_ptr()));
        assert!((API.input_unbind_key)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"A".as_ptr()));
        assert!(!(API.input_unbind_key)(ctx, c"Walk".as_ptr(), c"Move".as_ptr(), c"A".as_ptr()));
        (API.input_unbind_action)(ctx, c"Walk".as_ptr(), c"Use".as_ptr());
        (API.input_remove_context)(ctx, c"Walk".as_ptr());
        assert!(!(API.input_has_context)(ctx, c"Walk".as_ptr()));
        app.update();
        let mut actx = ActorContext { ecs: app.world_mut(), entity: me };
        let ctx = &mut actx as *mut ActorContext as Ctx;
        assert!((API.input_action_completed)(ctx, c"Move".as_ptr()), "unbound while held: it goes up");
        assert!(!(API.input_is_action_down)(ctx, c"Move".as_ptr()));
    }
}
