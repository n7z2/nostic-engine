// Game code in C++: actor classes, in the style of Unreal C++. Guide: docs/manual/Cpp.md.
//
// A class derives from nos::Actor (or nos::Pawn, nos::Character), overrides the
// events it needs, calls the engine through its members grouped by system
// (transform, tags, sound, world...), and lists the fields the editor shows:
//
//     class Lamp : public nos::Actor {
//     public:
//         float brightness = 1.0f;
//         static void fields(nos::Fields<Lamp>& f) { f.add("brightness", &Lamp::brightness); }
//         void on_tick(float dt) override { if (input.just_pressed("L")) ... }
//     };
//
// and the game lists its classes once, in one .cpp file:
//
//     NOS_GAME_CLASSES(NOS_CLASS(Lamp), NOS_CLASS(Door))
//
// A kind of data is a struct deriving from nos::GameData, listed with NOS_DATA;
// its values are files of assets/ (Name.data.ron).
//
// The groups and functions have the same names as the Rust ones in docs/manual.
#pragma once

#include <cctype>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <deque>
#include <exception>
#include <functional>
#include <map>
#include <optional>
#include <stdexcept>
#include <string>
#include <type_traits>
#include <typeinfo>
#include <utility>
#include <vector>

#include "engine.h"

namespace nos {

// --- Maths -------------------------------------------------------------------

struct Vec3 {
    float x = 0, y = 0, z = 0;

    constexpr Vec3() = default;
    constexpr Vec3(float x, float y, float z) : x(x), y(y), z(z) {}

    constexpr Vec3 operator+(Vec3 o) const { return {x + o.x, y + o.y, z + o.z}; }
    constexpr Vec3 operator-(Vec3 o) const { return {x - o.x, y - o.y, z - o.z}; }
    constexpr Vec3 operator-() const { return {-x, -y, -z}; }
    constexpr Vec3 operator*(float s) const { return {x * s, y * s, z * s}; }
    constexpr Vec3 operator/(float s) const { return {x / s, y / s, z / s}; }
    Vec3& operator+=(Vec3 o) { return *this = *this + o; }
    Vec3& operator-=(Vec3 o) { return *this = *this - o; }
    constexpr bool operator==(Vec3 o) const { return x == o.x && y == o.y && z == o.z; }
    constexpr bool operator!=(Vec3 o) const { return !(*this == o); }

    constexpr float dot(Vec3 o) const { return x * o.x + y * o.y + z * o.z; }
    constexpr Vec3 cross(Vec3 o) const {
        return {y * o.z - z * o.y, z * o.x - x * o.z, x * o.y - y * o.x};
    }
    float length() const { return std::sqrt(dot(*this)); }
    float distance(Vec3 o) const { return (*this - o).length(); }
    /// Length 1, or zero if it was zero.
    Vec3 normalized() const {
        float l = length();
        return l > 0 ? *this / l : Vec3{};
    }

    static constexpr Vec3 zero() { return {0, 0, 0}; }
    static constexpr Vec3 one() { return {1, 1, 1}; }
    /// Right, up, and backwards (forward is -z), as in Bevy.
    static constexpr Vec3 unit_x() { return {1, 0, 0}; }
    static constexpr Vec3 unit_y() { return {0, 1, 0}; }
    static constexpr Vec3 unit_z() { return {0, 0, 1}; }
};

inline constexpr Vec3 operator*(float s, Vec3 v) { return v * s; }

inline constexpr float radians(float degrees) { return degrees * 0.017453292519943295f; }
inline constexpr float degrees(float radians) { return radians * 57.29577951308232f; }

/// A rotation.
struct Quat {
    float x = 0, y = 0, z = 0, w = 1;

    static constexpr Quat identity() { return {}; }
    /// Turned around an axis of length 1.
    static Quat from_axis_angle(Vec3 axis, float radians) {
        float s = std::sin(radians / 2);
        return {axis.x * s, axis.y * s, axis.z * s, std::cos(radians / 2)};
    }
    static Quat from_rotation_x(float radians) { return from_axis_angle(Vec3::unit_x(), radians); }
    static Quat from_rotation_y(float radians) { return from_axis_angle(Vec3::unit_y(), radians); }
    static Quat from_rotation_z(float radians) { return from_axis_angle(Vec3::unit_z(), radians); }

    /// The opposite turn.
    constexpr Quat inverse() const { return {-x, -y, -z, w}; }

    /// This turn after `o`.
    constexpr Quat operator*(Quat o) const {
        return {
            w * o.x + x * o.w + y * o.z - z * o.y,
            w * o.y - x * o.z + y * o.w + z * o.x,
            w * o.z + x * o.y - y * o.x + z * o.w,
            w * o.w - x * o.x - y * o.y - z * o.z,
        };
    }
    /// A point turned.
    constexpr Vec3 operator*(Vec3 v) const {
        Vec3 q{x, y, z};
        Vec3 t = q.cross(v) * 2.0f;
        return v + t * w + q.cross(t);
    }
};

struct Transform {
    Vec3 translation;
    Quat rotation;
    Vec3 scale = Vec3::one();

    /// The way it faces (-z turned).
    Vec3 forward() const { return rotation * -Vec3::unit_z(); }
};

/// A point or size across and down, such as where a widget is moved to
/// (Unreal: FVector2D).
struct Vec2 {
    float x = 0, y = 0;

    constexpr Vec2() = default;
    constexpr Vec2(float x, float y) : x(x), y(y) {}
    constexpr bool operator==(Vec2 o) const { return x == o.x && y == o.y; }
    constexpr bool operator!=(Vec2 o) const { return !(*this == o); }
};

/// Four numbers, such as a screen effect's vector or colour setting (Unreal:
/// FVector4, or FLinearColor for a material's vector parameter).
struct Vec4 {
    float x = 0, y = 0, z = 0, w = 0;

    constexpr Vec4() = default;
    constexpr Vec4(float x, float y, float z = 0.0f, float w = 0.0f) : x(x), y(y), z(z), w(w) {}
    constexpr bool operator==(Vec4 o) const { return x == o.x && y == o.y && z == o.z && w == o.w; }
    constexpr bool operator!=(Vec4 o) const { return !(*this == o); }
};

/// A size in whole pixels, such as a screen resolution (Unreal: FIntPoint).
struct UVec2 {
    uint32_t x = 0, y = 0;

    constexpr UVec2() = default;
    constexpr UVec2(uint32_t x, uint32_t y) : x(x), y(y) {}
    constexpr bool operator==(UVec2 o) const { return x == o.x && y == o.y; }
    constexpr bool operator!=(UVec2 o) const { return !(*this == o); }
};

/// A colour: red, green, blue and alpha, 0 to 1, as a colour picker shows them
/// (sRGB). Unreal: FLinearColor (which is linear; this isn't).
struct Colour {
    float r = 1, g = 1, b = 1, a = 1;

    constexpr Colour() = default;
    constexpr Colour(float r, float g, float b, float a = 1.0f) : r(r), g(g), b(b), a(a) {}
    constexpr bool operator==(Colour o) const { return r == o.r && g == o.g && b == o.b && a == o.a; }
    constexpr bool operator!=(Colour o) const { return !(*this == o); }
};

// --- Objects -----------------------------------------------------------------

/// An object in the level. False if there is none.
class Entity {
public:
    constexpr Entity() = default;
    constexpr explicit Entity(NosEntity bits) : bits_(bits) {}
    constexpr explicit operator bool() const { return bits_ != 0; }
    constexpr bool operator==(Entity o) const { return bits_ == o.bits_; }
    constexpr bool operator!=(Entity o) const { return bits_ != o.bits_; }
    constexpr NosEntity bits() const { return bits_; }

private:
    NosEntity bits_ = 0;
};

// --- Data assets -------------------------------------------------------------

/// What a kind of data derives from: a struct whose values are files of assets/
/// (Name.data.ron), one for each thing the game has. It has no events and no
/// object in the level; its fields are listed as a class's, but none may be an
/// object of the level (Entity).
///
///     struct Item : nos::GameData {
///         std::string name;
///         std::string picture;
///         static void fields(nos::Fields<Item>& f) {
///             f.add("name", &Item::name);
///             f.add("picture", &Item::picture).asset(nos::AssetKind::Texture);
///         }
///     };
///     NOS_GAME_CLASSES(NOS_CLASS(Pickup), NOS_DATA(Item))
///
/// Unreal: UPrimaryDataAsset; Unity: ScriptableObject.
struct GameData {};

namespace detail {
/// The table of the kind of data T, once NOS_GAME_CLASSES has listed it.
template <class T>
inline const NosClass* data_kind = nullptr;

/// That table; an exception, saying `group` asked, if T isn't listed.
template <class T>
const NosClass* listed_kind(const char* group) {
    static_assert(std::is_base_of_v<GameData, T>, "a kind of data derives from nos::GameData");
    if (!data_kind<T>) {
        throw std::logic_error(std::string(group) + ": " + typeid(T).name() + " isn't in NOS_GAME_CLASSES: add its NOS_DATA(...)");
    }
    return data_kind<T>;
}

/// A DataRef of any kind, as the engine fills it in.
class AnyDataRef {
public:
    /// The file's path in assets/; empty for none.
    const std::string& path() const { return path_; }
    /// The file's name without its folder and .data.ron, which data.get finds it
    /// by: to keep or send. Unreal: an asset's name.
    std::string name() const {
        std::string file = path_.substr(path_.find_last_of('/') + 1);
        const std::string ending = ".data.ron";
        bool has = file.size() >= ending.size();
        for (size_t n = 0; has && n < ending.size(); ++n) {
            char c = file[file.size() - ending.size() + n];
            has = (c >= 'A' && c <= 'Z' ? static_cast<char>(c - 'A' + 'a') : c) == ending[n];
        }
        return has ? file.substr(0, file.size() - ending.size()) : file;
    }
    /// Whether it's one the game has: false if none is chosen, or its file isn't
    /// there or is of another kind (the log says so as play starts).
    explicit operator bool() const { return data_ != nullptr; }

protected:
    AnyDataRef() = default;
    AnyDataRef(std::string path, const void* data) : path_(std::move(path)), data_(data) {}
    std::string path_;
    const void* data_ = nullptr;
};
}  // namespace detail

/// A field naming a data asset of the kind T, chosen in the editor (only files of
/// that kind), and what data.get and data.all give. `item->name` reads it;
/// reading one that's none throws (logged). Unreal: a UPROPERTY
/// TObjectPtr<UItemData>; Unity: a field of a ScriptableObject class.
///
/// Its values are the engine's, only to be read, where they are until play
/// stops; keep the DataRef, not a pointer or reference to a text or list in it:
/// a file changed in the editor while playing changes them, between two frames.
template <class T>
class DataRef : public detail::AnyDataRef {
public:
    DataRef() = default;
    /// The data asset of the file `path`, as a field's default: there from
    /// on_begin.
    explicit DataRef(std::string path) : AnyDataRef(std::move(path), nullptr) {}
    /// Its values, or nullptr for none. Unreal: TObjectPtr::Get.
    const T* get() const { return static_cast<const T*>(data_); }
    const T& operator*() const {
        if (!data_) throw std::logic_error("read a DataRef that is none" + (path_.empty() ? "" : ": " + path_));
        return *get();
    }
    const T* operator->() const { return &**this; }
    bool operator==(const DataRef& o) const { return path_ == o.path_; }
    bool operator!=(const DataRef& o) const { return path_ != o.path_; }

private:
    template <class>
    friend class Fields;
    friend class DataGroup;
    DataRef(std::string path, const void* data) : AnyDataRef(std::move(path), data) {}
};

namespace detail {
inline NosVec3 c(Vec3 v) { return {v.x, v.y, v.z}; }
inline Vec3 cpp(NosVec3 v) { return {v.x, v.y, v.z}; }
inline NosTransform c(const Transform& t) {
    return {c(t.translation), {t.rotation.x, t.rotation.y, t.rotation.z, t.rotation.w}, c(t.scale)};
}
inline Transform cpp(const NosTransform& t) {
    return {cpp(t.translation), {t.rotation.x, t.rotation.y, t.rotation.z, t.rotation.w}, cpp(t.scale)};
}
}  // namespace detail

/// A class field naming another object of the level and one of the events it
/// answers (events.answered_by), both chosen in Properties: the object in an
/// object picker, the event in a dropdown of that object's events. Saved by the
/// object's name, as an Entity field is; `object` is none if the level has no
/// object of that name. Send it with events.send(call.object, call.event). Unity:
/// one of a UnityEvent's persistent calls; Godot: a signal's connection.
struct EventCall {
    /// The object to tell.
    Entity object;
    /// The name of the event, as its on_event gets it ("close").
    std::string event;
};

/// For RowRef: rows of any kind, from any table (Unreal: an FDataTableRowHandle
/// without RowType). Read its row with tables.row<T>(field.table, field.row).
struct AnyRow {};

/// A class field (or a field of a kind of data) choosing a data table whose rows are
/// of the kind T (a nos::GameData listed with NOS_DATA, or AnyRow for any) and one of
/// its rows: in Properties, a picker of only the tables of that kind, and a dropdown
/// of the chosen table's rows. Saved as {"table": path, "row": name}; a table moved in
/// Assets is followed. Read it with tables.row(field), nullptr if it's none or the
/// row isn't there (the log says which). Unreal: a UPROPERTY(meta = (RowType =
/// "EnemyRow")) FDataTableRowHandle and its GetRow<T>.
template <class T = AnyRow>
struct RowRef {
    /// The table: its path in assets/ ("Data/Enemies.table.ron"), as Properties
    /// chooses it, or only its name ("Enemies"); empty for none.
    std::string table;
    /// The row's name, found in any case; empty for none.
    std::string row;

    /// Whether it names no row: no table, or no row of it, is chosen. Unreal:
    /// FDataTableRowHandle::IsNull.
    bool is_none() const {
        auto blank = [](const std::string& text) { return text.find_first_not_of(" \t\r\n") == std::string::npos; };
        return blank(table) || blank(row);
    }
    bool operator==(const RowRef& o) const { return table == o.table && row == o.row; }
    bool operator!=(const RowRef& o) const { return !(*this == o); }
};

/// The events a class's on_event answers, said in its
///     static void answers(nos::EventList& e) { e.add("open", "Opens it, unless it's locked"); }
/// (named `answers`, not `events`, which is the member that sends them)
/// so Properties offers them in an EventCall's dropdown. One of the engine's own
/// names (hide, turn_off, play...) listed here is the class's in place of the
/// engine's: the engine does nothing for it. Unreal: the class's
/// UFUNCTION(BlueprintCallable) functions; Godot: a script's methods. Names and
/// tooltips must be string literals, as a field's name: the engine keeps them.
class EventList {
public:
    /// It answers `name` (as on_event gets it), doing what `tooltip` says.
    EventList& add(const char* name, const char* tooltip = nullptr) {
        list_.push_back(NosEvent{name, tooltip});
        return *this;
    }
    /// As the engine reads them.
    const std::vector<NosEvent>& c() const { return list_; }

private:
    std::vector<NosEvent> list_;
};

/// What physics.cast_ray hit, what on_hit's other object was hit on, and the floor a
/// character stands on (movement.floor). Unreal: FHitResult.
struct Hit {
    /// The level object hit, its root as in the Outliner. Its tags: tags.has.
    Entity object;
    /// Where it was hit.
    Vec3 point;
    /// The way the surface it hit faces, length 1: for on_hit, the way the other
    /// pushed this one.
    Vec3 normal;
    /// How far from the start of the ray; 0 for on_hit and a floor.
    float distance = 0;
    /// The physics material of the part it hit (its path in assets/), "" for none.
    /// Unreal: FHitResult::PhysMaterial.
    std::string physics_material;
    /// That physics material's surface type (Wood, Metal...), "Default" for none or
    /// one that names none. Unreal: UGameplayStatics::GetSurfaceType.
    std::string surface = "Default";
};

/// A noise as a listener hears it, in on_noise_heard. Unreal: OnHearNoise's
/// instigator, location and volume, an FAIStimulus's tag.
struct Noise {
    /// Where it was made.
    Vec3 at;
    /// How loud it was made: 1 is heard as far as a listener's range, 2 twice as far.
    float loudness = 1;
    /// Who made it: the actor that made it, or the object it was made for
    /// (hearing.emit_by). It may be gone by now.
    Entity maker;
    /// What kind of noise, in the game's own words ("steps", "door"); may be empty.
    std::string tag;
};

/// A line of subtitles, as every class is told it in on_subtitle. Unreal: an
/// FSubtitleCue with its duration, as UAudioComponent::OnQueueSubtitles gives it.
struct Subtitle {
    /// What's said; empty to take the last line of `voice` (or of a sequence, with
    /// none) off the screen before its time, as it was cut short.
    std::string text;
    /// How long to show it, in seconds: until the next line, or its sound's end.
    float seconds = 0;
    /// The voice saying it (sound.play gives it); none for a sequence's own line.
    Entity voice;
    /// The object it comes from (the voice is on it); none for a voice heard
    /// everywhere or a sequence's line.
    Entity speaker;
};

/// One of the senses of perception (Properties > Perception). Unreal: UAISense_Sight,
/// UAISense_Hearing.
enum class Sense : uint32_t {
    Sight = NOS_SENSE_SIGHT,
    Hearing = NOS_SENSE_HEARING,
};

/// Something sensed or lost by one sense, in on_perception_changed and
/// perception.stimulus_of. Unreal: FAIStimulus.
struct Stimulus {
    /// What: the pawn seen, or the object that made the noise (it may be gone by now).
    Entity what;
    Sense sense = Sense::Sight;
    /// Sensed now; false once lost (Unreal: WasSuccessfullySensed).
    bool sensed = false;
    /// The middle of the pawn seen (lost: where it was last seen), or where the
    /// noise was made.
    Vec3 at;
    /// 1 for sight, the noise's loudness for hearing.
    float strength = 0;
    /// Seconds since it was last sensed (0 as it's told).
    float age = 0;
    /// The noise's tag; empty for sight.
    std::string tag;
};

/// How an object sees (perception.set_sight). Unreal: UAISenseConfig_Sight.
struct SightSense {
    /// Metres within which it sees a pawn (Unreal: Sight Radius).
    float distance = 15.0f;
    /// Metres within which it keeps seeing one it sees (Lose Sight Radius); never
    /// less than distance.
    float lose_distance = 18.0f;
    /// Degrees either way from straight ahead (Peripheral Vision Half Angle); 180 all round.
    float angle = 60.0f;
    /// Only with nothing solid between its eyes and the pawn.
    bool line_of_sight = true;
    /// How lit a pawn must be (light.brightness_at its middle) to be seen as far as
    /// distance; less light, less far, down to dark_distance in the dark. 0: light
    /// makes no difference.
    float needs_light = 0.0f;
    /// Metres within which it sees a pawn in the dark, when it needs light.
    float dark_distance = 2.0f;
};

/// How an object hears for perception (perception.set_hearing): its hearing's
/// range and share through walls (hearing.set_range, set_through_walls), and how
/// long it remembers a noise. Unreal: UAISenseConfig_Hearing.
struct HearingSense {
    /// Metres within which it hears a noise of loudness 1 with nothing solid between.
    float range = 10.0f;
    /// How much of that is left with something solid between, 0 to 1.
    float through_walls = 1.0f;
    /// Seconds after the last noise heard from something that it's lost (Max Age).
    float remember_for = 3.0f;
};

/// Where an object's location, rotation or size comes from as it's attached
/// (AttachRules). Unreal: EAttachmentRule.
enum class AttachRule : uint32_t {
    /// From what it's attached to, with the offset given (SnapToTarget, then a
    /// relative transform).
    Snap = NOS_ATTACH_SNAP,
    /// As it is in the world now; the offset's isn't used (KeepWorld).
    Keep = NOS_ATTACH_KEEP,
};

/// How transform.attach_to puts an object onto another, each part of its place by
/// itself; from then on all of it moves with that one. Unreal:
/// FAttachmentTransformRules.
struct AttachRules {
    AttachRule location = AttachRule::Snap;
    AttachRule rotation = AttachRule::Snap;
    AttachRule scale = AttachRule::Snap;

    /// Where and as big as what it's attached to, with the offset given. Unreal:
    /// SnapToTargetIncludingScale.
    static AttachRules snap() { return {}; }
    /// There, with the offset given, but as big as it is: a thing put in a hand.
    /// Unreal: SnapToTargetNotIncludingScale.
    static AttachRules snap_keep_size() { return {AttachRule::Snap, AttachRule::Snap, AttachRule::Keep}; }
    /// It stays where it is and goes along from there. Unreal: KeepWorldTransform.
    static AttachRules keep_place() { return {AttachRule::Keep, AttachRule::Keep, AttachRule::Keep}; }
};

/// Which timer: what timers.after and timers.every give, for timers.cancel.
/// False if it names none. Unreal: FTimerHandle.
class TimerHandle {
public:
    constexpr TimerHandle() = default;
    constexpr explicit TimerHandle(uint64_t bits) : bits_(bits) {}
    constexpr explicit operator bool() const { return bits_ != 0; }
    constexpr bool operator==(TimerHandle o) const { return bits_ == o.bits_; }
    constexpr bool operator!=(TimerHandle o) const { return bits_ != o.bits_; }
    constexpr uint64_t bits() const { return bits_; }

private:
    uint64_t bits_ = 0;
};

/// Which routine: what routines.start gives, for routines.cancel. False if it
/// names none. Unity: Coroutine (Unreal has no handle for a latent action).
class RoutineHandle {
public:
    constexpr RoutineHandle() = default;
    constexpr explicit RoutineHandle(uint64_t bits) : bits_(bits) {}
    constexpr explicit operator bool() const { return bits_ != 0; }
    constexpr bool operator==(RoutineHandle o) const { return bits_ == o.bits_; }
    constexpr bool operator!=(RoutineHandle o) const { return bits_ != o.bits_; }
    constexpr uint64_t bits() const { return bits_; }

private:
    uint64_t bits_ = 0;
};

/// The steps of a routine, for routines.start, written one after another:
/// `nos::Routine().then([this] { lights_off(); }).wait(0.5f).then([this] { scream(); })`.
/// A step that throws ends its routine (the exception is logged). Unreal:
/// latent nodes chained in a Blueprint (Delay); Unity: an IEnumerator with
/// yield return.
class Routine {
public:
    /// Waits `seconds` (0 or less: until the next frame), as a timer does.
    /// Unreal: Delay; Unity: WaitForSeconds.
    Routine& wait(float seconds) {
        steps_.push_back({NOS_ROUTINE_WAIT, seconds, {}, {}});
        return *this;
    }
    /// Calls `function`, then goes on at once. Unreal: the node after a latent
    /// one; Unity: the code after a yield.
    Routine& then(std::function<void()> function) {
        steps_.push_back({NOS_ROUTINE_CALL, 0.0f, {}, [f = std::move(function)] {
                              if (f) f();
                              return true;
                          }});
        return *this;
    }
    /// Asks `condition` once a frame, the first time at once, and goes on when
    /// it gives true. Unity: WaitUntil (Unreal has none: a looping timer that checks).
    Routine& wait_until(std::function<bool()> condition) {
        steps_.push_back({NOS_ROUTINE_WAIT_UNTIL, 0.0f, {}, [c = std::move(condition)] { return !c || c(); }});
        return *this;
    }
    /// Waits until this actor is sent the event `name` (events.send); its
    /// on_event still gets it. Only an event that arrives while the routine
    /// waits here counts; events arrive the frame after they're sent, so one
    /// sent just before the wait (by this actor too) can count, and the event
    /// whose on_event started the routine doesn't. Unreal: a gameplay
    /// ability's WaitGameplayEvent.
    Routine& wait_for_event(std::string name) {
        steps_.push_back({NOS_ROUTINE_WAIT_FOR_EVENT, 0.0f, std::move(name), {}});
        return *this;
    }

private:
    friend class RoutinesGroup;
    struct Step {
        uint32_t kind;
        float seconds;
        std::string event;
        /// What a call or a wait_until does: true to go on.
        std::function<bool()> function;
    };
    std::vector<Step> steps_;
};

/// A box lined up with the world's axes: transform.bounds_of.
struct Bounds {
    Vec3 center;
    /// From the center to a side along each axis: half the size.
    Vec3 half_size;
};

/// The shape of a collision volume.
enum class VolumeShape : uint32_t {
    Box = NOS_VOLUME_BOX,
    Sphere = NOS_VOLUME_SPHERE,
    Capsule = NOS_VOLUME_CAPSULE,
};

/// What a collision filter does with a kind of object or ray. Unreal:
/// ECollisionResponse.
enum class CollisionResponse : uint32_t {
    /// Passes through it unnoticed.
    Ignore = NOS_RESPONSE_IGNORE,
    /// Passes through it, but sets off a volume.
    Overlap = NOS_RESPONSE_OVERLAP,
    /// Stopped by it; rays of that kind hit it.
    Block = NOS_RESPONSE_BLOCK,
};

/// A space on an object that blocks nothing and tells its class what comes in
/// and goes out (on_overlap_begin, on_overlap_end): physics.set_volume, or set in
/// Properties. One per object; it moves, turns and sizes with it. What its
/// collision filter doesn't ignore counts, if it doesn't ignore the filter's kind
/// and sets off volumes (Static walls and floors don't unless set to, as Unreal's
/// static meshes), never the object itself, and only objects tagged only_tag if
/// that's set.
/// Unreal: UBoxComponent, USphereComponent, UCapsuleComponent.
struct CollisionVolume {
    VolumeShape shape = VolumeShape::Box;
    /// A box's size from its middle to each side, metres (Unreal: Box Extent).
    Vec3 half_size{1.0f, 1.0f, 1.0f};
    /// A sphere's or capsule's.
    float radius = 0.5f;
    /// A capsule's, standing up: from its middle to the top, rounded end included.
    float half_height = 1.0f;
    /// Where its middle is, from the object's position in its own directions.
    Vec3 offset;
    /// The collision filter saying what sets it off: "Overlap All Movable",
    /// "Overlap Characters" or one of the game's (Project Settings > Collision);
    /// a name there's none of is Overlap All Movable. Unreal: the component's
    /// collision preset, SetCollisionProfileName.
    std::string filter = "Overlap All Movable";
    /// Only objects with this tag (or one under it) count; empty for any.
    std::string only_tag;

    /// Unreal: SetBoxExtent.
    static CollisionVolume cuboid(Vec3 half_size) {
        CollisionVolume v;
        v.half_size = half_size;
        return v;
    }
    /// Unreal: SetSphereRadius.
    static CollisionVolume sphere(float radius) {
        CollisionVolume v;
        v.shape = VolumeShape::Sphere;
        v.radius = radius;
        return v;
    }
    /// Unreal: SetCapsuleSize(Radius, HalfHeight).
    static CollisionVolume capsule(float radius, float half_height) {
        CollisionVolume v;
        v.shape = VolumeShape::Capsule;
        v.radius = radius;
        v.half_height = half_height;
        return v;
    }
    /// The same with its middle `where` from the object. Unreal: SetRelativeLocation.
    CollisionVolume at(Vec3 where) const {
        CollisionVolume v = *this;
        v.offset = where;
        return v;
    }
};

/// The shape a sound is at full volume in. Unreal: the attenuation shape.
enum class SoundShape : uint32_t {
    /// Within `radius` metres. Unreal: Sphere.
    Sphere = NOS_SOUND_SPHERE,
    /// In a box of `size`, for example a whole room; it turns with what it's on. Unreal: Box.
    Box = NOS_SOUND_BOX,
};

/// How the volume drops from the shape's edge to the end of the falloff.
/// Unreal: EAttenuationDistanceModel.
enum class FalloffCurve : uint32_t {
    /// Evenly. Unreal: Linear.
    Linear = NOS_FALLOFF_LINEAR,
    /// Fast at first, then slowly; right for most things. Unreal: Natural Sound.
    Natural = NOS_FALLOFF_NATURAL,
    /// Very fast at first: small sounds only clear up close. Unreal: Logarithmic.
    Steep = NOS_FALLOFF_STEEP,
};

/// How far a sound carries. Unreal: FSoundAttenuationSettings.
struct Attenuation {
    SoundShape shape = SoundShape::Sphere;
    /// A sphere's, metres.
    float radius = 1.0f;
    /// A box's size, metres.
    Vec3 size{1.0f, 1.0f, 1.0f};
    /// Metres from the shape's edge to silence. Unreal: FalloffDistance.
    float falloff = 12.0f;
    FalloffCurve curve = FalloffCurve::Natural;
    /// How much gets through walls and closed doors: 0 nothing, 1 all of it.
    float through_walls = 0.35f;

    /// Full volume within `radius` metres.
    static Attenuation sphere(float radius) {
        Attenuation a;
        a.radius = radius;
        return a;
    }
    /// Full volume in a box of `size` metres.
    static Attenuation box(Vec3 size) {
        Attenuation a;
        a.shape = SoundShape::Box;
        a.size = size;
        return a;
    }
};

/// A sound and how it plays, for sound.play_with. Unreal: the settings
/// SpawnSoundAtLocation takes (VolumeMultiplier, PitchMultiplier,
/// AttenuationSettings), a sound's Sound Class.
struct SoundSource {
    /// A file of assets/, or a folder: then a random one from it each time.
    std::string sound;
    /// 1 is as recorded.
    float volume = 1.0f;
    /// Also the speed.
    float pitch = 1.0f;
    /// Random difference each time: 0.1 is up to 10% more or less.
    float vary_volume = 0.0f;
    float vary_pitch = 0.0f;
    bool looping = false;
    /// Silence between repeats if it loops: random between these, in seconds.
    float pause[2] = {0.0f, 0.0f};
    /// Seconds to fade in and out.
    float fade = 0.0f;
    /// The sound group it plays in, by its name (Project Settings > Sound);
    /// empty for the project's default group. Unreal: a Sound Class.
    std::string group;
    /// None is equally loud everywhere: music, wind outside.
    std::optional<Attenuation> attenuation = Attenuation();

    /// Once, with a little variation.
    static SoundSource once(const std::string& sound) {
        SoundSource s;
        s.sound = sound;
        s.vary_volume = 0.1f;
        s.vary_pitch = 0.05f;
        return s;
    }
    /// All the time, fading in and out.
    static SoundSource ambient(const std::string& sound) {
        SoundSource s;
        s.sound = sound;
        s.looping = true;
        s.fade = 0.5f;
        return s;
    }
};

/// Where a sound comes from, for sound.play_with.
class SoundPlace {
public:
    /// Nowhere in particular: music, a voice in your head. Unreal: SpawnSound2D.
    static SoundPlace everywhere() { return SoundPlace(NOS_SOUND_EVERYWHERE, Vec3(), Entity()); }
    /// A point in the level. Unreal: SpawnSoundAtLocation.
    static SoundPlace at(Vec3 place) { return SoundPlace(NOS_SOUND_AT, place, Entity()); }
    /// Following an object. Unreal: SpawnSoundAttached.
    static SoundPlace on(Entity object) { return SoundPlace(NOS_SOUND_ON, Vec3(), object); }

private:
    friend class SoundGroup;
    NosSoundPlace c() const { return {kind_, {at_.x, at_.y, at_.z}, on_.bits()}; }
    SoundPlace(uint32_t kind, Vec3 at, Entity on) : kind_(kind), at_(at), on_(on) {}
    uint32_t kind_;
    Vec3 at_;
    Entity on_;
};

/// The class an object of world.spawn gets, and its fields that differ from
/// the class's defaults. Unreal: the class SpawnActor takes, and the
/// properties set between SpawnActorDeferred and FinishSpawning.
struct ActorData {
    /// As the class is listed in NOS_GAME_CLASSES ("Door").
    std::string class_name;
    /// Each field's value written as in code.
    std::vector<std::pair<std::string, std::string>> fields;

    explicit ActorData(std::string class_name) : class_name(std::move(class_name)) {}
    /// Sets a field from its value written as in code: "2.5", "true",
    /// "\"text\"", another object by its name in quotes ("\"Bedroom Door\"").
    ActorData& set(const std::string& field, const std::string& value) {
        fields.emplace_back(field, value);
        return *this;
    }
};

/// An object for world.spawn: an empty one (something to attach to, or a
/// class's object). Models, lights and the rest come from prefabs.
/// Unreal: what SpawnActor takes (a class, a transform, FActorSpawnParameters' Name).
struct LevelObjectData {
    /// Its name in the Scene; world.find finds it by it.
    std::string name;
    Transform transform;
    /// What game code finds it by: tags.has, world.all_with_tag.
    std::vector<std::string> tags;
    /// Its class, if it has one.
    std::optional<ActorData> actor;

    explicit LevelObjectData(std::string name, Transform transform = {})
        : name(std::move(name)), transform(transform) {}
    /// With a class. Unreal: SpawnActor's class.
    LevelObjectData& with_actor(ActorData data) {
        actor = std::move(data);
        return *this;
    }
};

/// What nav.move_to gives back. Unreal: EPathFollowingRequestResult.
enum class MoveResult : uint32_t {
    /// It can't go: it isn't a character, or the goal isn't there.
    Failed = NOS_MOVE_FAILED,
    /// Already there; on_move_done(Arrived) still comes.
    AtGoal = NOS_MOVE_AT_GOAL,
    /// On its way; on_move_done says how it ended.
    Done = NOS_MOVE_DONE,
};

/// How a move ended, for on_move_done. Unreal: EPathFollowingResult.
enum class MoveEnd : uint32_t {
    /// Within the distance asked for.
    Arrived = NOS_MOVE_ARRIVED,
    /// Something in the way: it moved less than 10 cm in a second.
    Blocked = NOS_MOVE_BLOCKED,
    /// nav.stop(), or the object it went to was removed.
    Stopped = NOS_MOVE_STOPPED,
};

/// Whether a move is under way, from nav.move_status. Unreal: EPathFollowingStatus.
enum class MoveStatus : uint32_t {
    /// No move under way.
    Idle = NOS_MOVE_IDLE,
    /// On its way, waiting for the level's navigation mesh to be built.
    Waiting = NOS_MOVE_WAITING,
    /// Paused by nav.pause until nav.resume.
    Paused = NOS_MOVE_PAUSED,
    /// On its way.
    Moving = NOS_MOVE_MOVING,
};

/// Who gets the player's mouse and keys: input.set_mode. Unreal: the input
/// modes given to SetInputMode.
enum class InputMode : uint32_t {
    /// The mouse turns the view and the keys are the game's; Esc frees the
    /// mouse, a click takes it back. Play starts in it. Unreal: FInputModeGameOnly.
    Game = NOS_INPUT_MODE_GAME,
    /// The mouse works widgets, the keys are still the game's. Unreal: FInputModeGameAndUI.
    GameAndWidgets = NOS_INPUT_MODE_GAME_AND_WIDGETS,
    /// The mouse works widgets and the game reads no keys: a menu. Unreal: FInputModeUIOnly.
    Widgets = NOS_INPUT_MODE_WIDGETS,
};

/// What widgets.add makes.
enum class WidgetType : uint32_t {
    /// Children placed freely, each by its anchor and position. Unreal: UCanvasPanel.
    Canvas = NOS_WIDGET_CANVAS,
    /// Children side by side. Unreal: UHorizontalBox.
    Row = NOS_WIDGET_ROW,
    /// Children one under the other. Unreal: UVerticalBox.
    Column = NOS_WIDGET_COLUMN,
    /// Children on top of each other, the last on top. Unreal: UOverlay.
    Overlay = NOS_WIDGET_OVERLAY,
    /// Children in rows of widgets.set_columns cells. Unreal: UUniformGridPanel.
    Grid = NOS_WIDGET_GRID,
    /// A column the mouse wheel scrolls when it doesn't fit. Unreal: UScrollBox.
    ScrollBox = NOS_WIDGET_SCROLL_BOX,
    /// Writing. Unreal: UTextBlock.
    Text = NOS_WIDGET_TEXT,
    /// A picture from assets/, or a plain block of its colour. Unreal: UImage.
    Image = NOS_WIDGET_IMAGE,
    /// A background behind what it holds. Unreal: UBorder.
    Box = NOS_WIDGET_BOX,
    /// Clicked with the mouse; holds what it shows. Unreal: UButton.
    Button = NOS_WIDGET_BUTTON,
    /// A bar filled from the left. Unreal: UProgressBar.
    ProgressBar = NOS_WIDGET_PROGRESS_BAR,
    /// Empty room of its size. Unreal: USpacer.
    Spacer = NOS_WIDGET_SPACER,
    /// A box ticked and unticked by clicking it. Unreal: UCheckBox.
    CheckBox = NOS_WIDGET_CHECK_BOX,
    /// A value chosen by dragging a handle along a bar. Unreal: USlider.
    Slider = NOS_WIDGET_SLIDER,
    /// One line of writing typed in after clicking it. Unreal: UEditableTextBox.
    TextBox = NOS_WIDGET_TEXT_BOX,
    /// A 3D model in a small scene of its own: widgets.set_model. Unreal: a
    /// UImage of a scene capture's render target.
    Model = NOS_WIDGET_MODEL,
};

/// How the player was done with a text box, for on_text_committed. Unreal: ETextCommit.
enum class TextCommit : uint32_t {
    /// Enter pressed in it (OnEnter).
    Enter = NOS_TEXT_COMMIT_ENTER,
    /// The mouse or pointer pressed somewhere else (OnUserMovedFocus).
    FocusLost = NOS_TEXT_COMMIT_FOCUS_LOST,
    /// Escape pressed in it; what's typed stays (OnCleared).
    Escape = NOS_TEXT_COMMIT_ESCAPE,
};

/// How a fade or move speeds up and slows down. Unreal: EEasingFunc.
enum class Ease : uint32_t {
    Linear = NOS_EASE_LINEAR,
    /// Starts slowly.
    In = NOS_EASE_IN,
    /// Ends slowly.
    Out = NOS_EASE_OUT,
    /// Starts and ends slowly.
    InOut = NOS_EASE_IN_OUT,
};

/// The point of a canvas an element is placed from; the element's own matching
/// point goes there. Unreal: the canvas slot's anchor presets.
enum class Anchor : uint32_t {
    TopLeft = NOS_ANCHOR_TOP_LEFT,
    Top = NOS_ANCHOR_TOP,
    TopRight = NOS_ANCHOR_TOP_RIGHT,
    Left = NOS_ANCHOR_LEFT,
    Centre = NOS_ANCHOR_CENTRE,
    Right = NOS_ANCHOR_RIGHT,
    BottomLeft = NOS_ANCHOR_BOTTOM_LEFT,
    Bottom = NOS_ANCHOR_BOTTOM,
    BottomRight = NOS_ANCHOR_BOTTOM_RIGHT,
    /// Covers the whole canvas.
    Stretch = NOS_ANCHOR_STRETCH,
};

/// Where along a side, for widgets.set_alignment. Unreal: EHorizontalAlignment,
/// EVerticalAlignment.
enum class Align : uint32_t {
    Start = NOS_ALIGN_START,
    Centre = NOS_ALIGN_CENTRE,
    End = NOS_ALIGN_END,
    /// The whole side.
    Fill = NOS_ALIGN_FILL,
};

/// How surfaces are drawn (Unreal: view modes).
enum class DrawMode : uint32_t {
    Lit = 0,
    Unlit = 1,
    Wireframe = 2,
    LitWireframe = 3,
    LightingOnly = 4,
    LightComplexity = 5,
    Collision = 6,
    VertexColors = 7,
    BakedLighting = 8,
    /// Lit per pixel: each lightmap's texels a metre against the project's
    /// (blue fewer, green as many, red more). Unreal: Lightmap Density.
    LightmapTexels = 9,
};

/// A light's Mobility: light.mobility. Unreal: EComponentMobility (Movable,
/// Static, Stationary).
/// A Directional Light's is as it's lit: Dynamic while a Sky's time of day moves it.
enum class LightMobility : uint32_t {
    /// Live only: game code may change and move it.
    Dynamic = 0,
    /// Only baked: game code can't change or move it.
    Baked = 1,
    /// Baked, and live on what moves.
    Both = 2,
};

/// How the game's window covers the screen: settings.set_window_mode. Unreal: EWindowMode.
enum class WindowMode : uint32_t {
    /// A window with a frame, settings.screen_resolution() big. Unreal: Windowed.
    Windowed = NOS_WINDOWED,
    /// No frame, over the whole monitor at its own resolution. Unreal: WindowedFullscreen.
    Borderless = NOS_BORDERLESS,
    /// The monitor switched to settings.screen_resolution(). Unreal: Fullscreen.
    Fullscreen = NOS_FULLSCREEN,
};

/// How good an effect is drawn, off too: settings.set_bloom_quality,
/// settings.set_ambient_occlusion_quality,
/// settings.set_volumetric_fog_quality. Unreal: a scalability group's quality.
enum class EffectQuality : uint32_t {
    Off = NOS_QUALITY_OFF,
    Low = NOS_QUALITY_LOW,
    Medium = NOS_QUALITY_MEDIUM,
    High = NOS_QUALITY_HIGH,
};

/// How finely materials are drawn: settings.set_material_quality, what materials'
/// By Quality blocks choose by. Unreal: the material quality level.
enum class MaterialQuality : uint32_t {
    Low = NOS_MATERIAL_LOW,
    Medium = NOS_MATERIAL_MEDIUM,
    High = NOS_MATERIAL_HIGH,
};

/// How a camera's picture is made of its light, for screen.set_picture_value.
/// Unreal: the Exposure, Film, Bloom and Ambient Occlusion members of
/// FPostProcessSettings, and an Exponential Height Fog's Volumetric Fog.
enum class PictureSetting : uint32_t {
    /// Stops brighter (or darker, below 0), -8 to 8. A placed Camera's picture
    /// is without the level's, which the TV showing it gets. Unreal:
    /// AutoExposureBias.
    Exposure = 0,
    /// How much darker the darks get, 0 to 1. Unreal: FilmToe.
    Toe = 1,
    /// How much of the bright end makes room for what's brighter than the
    /// screen, 0 (cut off) to 1. Unreal: FilmShoulder.
    Shoulder = 2,
    /// How strong the glow around bright things is, 0 to 4. Unreal: BloomIntensity.
    Bloom = 3,
    /// How bright something has to be to glow, 0 to 8; 1 is the brightest a
    /// screen shows. Unreal: BloomThreshold.
    BloomThreshold = 4,
    /// How much darker corners and places where things touch get, of the light
    /// from all around, 0 to 4; 1 is as much as is hidden from it. Unreal:
    /// AmbientOcclusionIntensity.
    AmbientOcclusion = 5,
    /// How near things have to be to darken each other so, metres, 0.05 to 5.
    /// Unreal: AmbientOcclusionRadius.
    OcclusionRadius = 6,
    /// How thick the air is that light shows up in (shafts, cones, glows): about
    /// the share of light lost in a metre, 0 (none) to 1. Unreal: FogDensity.
    VolumetricFog = 7,
    /// How much of the light it meets that fog passes on, 0 (black smoke) to 1
    /// (white mist). Unreal: VolumetricFogAlbedo.
    FogBrightness = 8,
    /// Which way light goes on in it, -0.9 to 0.9: above 0 on the way it was
    /// going, so shafts are brightest looking towards their light. Unreal:
    /// VolumetricFogScatteringDistribution.
    FogScattering = 9,
    /// How far from the eye it's worked out, metres, 1 to 500; less is finer.
    /// Unreal: VolumetricFogDistance.
    FogDistance = 10,
    /// How much of the baked light it shows, 0 to 8: the light probes' (Baked
    /// lights', a baked sun's, what bounces), which it takes in place of their
    /// real-time light; 1 as it is. Unreal: Static Lighting Scattering Intensity.
    FogBakedLight = 11,
};

/// What screen.set_show_flag turns on and off (Unreal: show flags).
enum class ShowFlag : uint32_t {
    Fog = 0,
    Sky = 1,
    Particles = 2,
    /// Things sway in the wind; off, they're at rest.
    Wind = 3,
};

// --- The engine, grouped by system (rule 16) -----------------------------------

class Actor;

namespace detail {

template <class T>
struct Class;

/// The engine call in progress, while one of the actor's events runs; empty
/// otherwise.
struct Link {
    const NosApi* api_ = nullptr;
    void* inner = nullptr;

    const NosApi& api() const {
        if (!api_) {
            throw std::logic_error(
                "engine functions only work inside an actor's events (on_begin, on_tick, on_event, on_end)");
        }
        return *api_;
    }
};

/// What every group of engine functions shares: its actor's link to the engine.
class Group {
public:
    explicit Group(const Link& link) : link_(link) {}
    Group(const Group&) = delete;
    Group& operator=(const Group&) = delete;

protected:
    const NosApi& api() const { return link_.api(); }
    void* ctx() const { return link_.inner; }
    Entity self() const { return Entity(api().self_entity(ctx())); }

private:
    const Link& link_;
};

inline std::vector<NosEntity> bits_of(const std::vector<Entity>& list) {
    std::vector<NosEntity> bits;
    for (Entity e : list) bits.push_back(e.bits());
    return bits;
}

/// Asks the engine how many there are, then for all of them.
template <class F>
std::vector<Entity> entities(F&& ask) {
    std::vector<NosEntity> found(ask(nullptr, 0));
    found.resize(ask(found.data(), static_cast<uint32_t>(found.size())));
    return std::vector<Entity>(found.begin(), found.end());
}

/// Asks the engine for a text (`ask(out, size)` gives its whole length), again with
/// room for all of it if it didn't fit.
template <class F>
std::string text(F&& ask) {
    std::string out(64, '\0');
    uint32_t length = ask(out.data(), static_cast<uint32_t>(out.size()));
    if (length >= out.size()) {
        out.assign(length + 1, '\0');
        length = ask(out.data(), static_cast<uint32_t>(out.size()));
    }
    out.resize(length);
    return out;
}

/// A hit as C++ has it, with the path and surface type of its physics material.
inline Hit hit(const NosApi& api, void* ctx, const NosHit& h) {
    Hit out{Entity(h.object), cpp(h.point), cpp(h.normal), h.distance};
    out.physics_material = text([&](char* o, uint32_t n) { return api.physics_material_path(ctx, h.physics_material, o, n); });
    out.surface = text([&](char* o, uint32_t n) { return api.physics_material_surface(ctx, h.physics_material, o, n); });
    return out;
}

}  // namespace detail

/// `input`: keys, by the name printed on them: "E", "1", "Space", "Shift",
/// "F1", "Up"; input actions and mapping contexts. Unreal: APlayerController's
/// input functions, Enhanced Input.
class InputGroup : public detail::Group {
public:
    using Group::Group;
    /// True every frame while the key is held. Unreal: IsInputKeyDown.
    bool is_down(const std::string& key) const { return api().input_is_down(ctx(), key.c_str()); }
    /// True only in the frame it went down. Unreal: WasInputKeyJustPressed.
    bool just_pressed(const std::string& key) const { return api().input_just_pressed(ctx(), key.c_str()); }
    /// Who gets the mouse and keys; held keys count as up until pressed again.
    /// The mouse follows next frame; back to Game when play stops. Unreal:
    /// APlayerController::SetInputMode.
    void set_mode(InputMode mode) { api().input_set_mode(ctx(), static_cast<uint32_t>(mode)); }
    InputMode mode() const { return static_cast<InputMode>(api().input_mode(ctx())); }
    /// Whether the cursor shows while the mouse is free for widgets (off as play
    /// starts). Unreal: APlayerController::bShowMouseCursor.
    void set_mouse_cursor_visible(bool visible) { api().input_set_mouse_cursor_visible(ctx(), visible); }
    /// Unreal: ShouldShowMouseCursor.
    bool is_mouse_cursor_visible() const { return api().input_is_mouse_cursor_visible(ctx()); }
    /// Every key and mouse button held now counts as up until it's let go of and
    /// pressed again. Done by itself when the mode changes and typing ends.
    /// Unreal: APlayerController::FlushPressedKeys.
    void release_held_keys() { api().input_release_held_keys(ctx()); }

    // Input actions and mapping contexts (Unreal: Enhanced Input). The game
    // names what the player can do and binds keys to it; it reads the action,
    // so the keys can change while playing. Made while playing, forgotten on Stop.

    /// Binds `key` (a key's name, or "MouseLeft", "MouseRight", "MouseMiddle") to
    /// `action` in the mapping context `context`: while held, the action's value
    /// gets `value` added ({1, 0, 0} for a button). Bound again, the value
    /// changes. False for a key it doesn't know. Unreal:
    /// UInputMappingContext::MapKey, with Negate / Swizzle / Scalar modifiers.
    bool bind_key(const std::string& context, const std::string& action, const std::string& key,
                  Vec3 value = Vec3(1.0f, 0.0f, 0.0f)) {
        return api().input_bind_key(ctx(), context.c_str(), action.c_str(), key.c_str(), detail::c(value));
    }
    /// False if it wasn't bound. Unreal: UInputMappingContext::UnmapKey.
    bool unbind_key(const std::string& context, const std::string& action, const std::string& key) {
        return api().input_unbind_key(ctx(), context.c_str(), action.c_str(), key.c_str());
    }
    /// Unreal: UInputMappingContext::UnmapAllKeysFromAction.
    void unbind_action(const std::string& context, const std::string& action) {
        api().input_unbind_action(ctx(), context.c_str(), action.c_str());
    }
    /// Turns the context on: a key bound in it isn't a lower priority one's.
    /// With ignore_held_keys (the default, as Unreal's), a key held now counts
    /// in it once it's let go of and pressed again. Unreal:
    /// UEnhancedInputLocalPlayerSubsystem::AddMappingContext,
    /// bIgnoreAllPressedKeysUntilRelease.
    void add_context(const std::string& context, int32_t priority = 0, bool ignore_held_keys = true) {
        api().input_add_context(ctx(), context.c_str(), priority, ignore_held_keys);
    }
    /// Off; its bindings stay. Unreal: RemoveMappingContext.
    void remove_context(const std::string& context) { api().input_remove_context(ctx(), context.c_str()); }
    /// Unreal: HasMappingContext.
    bool has_context(const std::string& context) const { return api().input_has_context(ctx(), context.c_str()); }
    /// The values of its held keys added up. Unreal: GetActionValue.
    Vec3 action_value(const std::string& action) const {
        NosVec3 value{0.0f, 0.0f, 0.0f};
        api().input_action_value(ctx(), action.c_str(), &value);
        return detail::cpp(value);
    }
    /// Every frame a key of it is held. Unreal: ETriggerEvent::Triggered.
    bool is_action_down(const std::string& action) const { return api().input_is_action_down(ctx(), action.c_str()); }
    /// The frame it went down. Unreal: ETriggerEvent::Started.
    bool action_started(const std::string& action) const { return api().input_action_started(ctx(), action.c_str()); }
    /// The frame it went up. Unreal: ETriggerEvent::Completed.
    bool action_completed(const std::string& action) const { return api().input_action_completed(ctx(), action.c_str()); }
    /// The names of the keys bound to it in the contexts that are on, highest
    /// priority first. Unreal: QueryKeysMappedToAction.
    std::vector<std::string> keys_for_action(const std::string& action) const {
        std::vector<std::string> keys;
        for (uint32_t i = 0, n = api().input_key_count_for_action(ctx(), action.c_str()); i < n; ++i) {
            std::string key(16, '\0');
            uint32_t length = api().input_key_for_action(ctx(), action.c_str(), i, key.data(), static_cast<uint32_t>(key.size()));
            if (length >= key.size()) {
                key.assign(length + 1, '\0');
                api().input_key_for_action(ctx(), action.c_str(), i, key.data(), static_cast<uint32_t>(key.size()));
            }
            key.resize(length);
            keys.push_back(key);
        }
        return keys;
    }
    /// What the key gives the action in the context while held (the value it
    /// was bound with); none if it isn't bound there. To rebind one of an
    /// action's keys keeping its value. Unreal: the key mapping's modifiers
    /// (UInputMappingContext::GetMappings).
    std::optional<Vec3> binding_value(const std::string& context, const std::string& action, const std::string& key) const {
        NosVec3 value{0.0f, 0.0f, 0.0f};
        if (!api().input_binding_value(ctx(), context.c_str(), action.c_str(), key.c_str(), &value)) return std::nullopt;
        return detail::cpp(value);
    }
    /// The player's own key for a row of the game's: in `context`, the keys
    /// bound to `action` that give `value` ({1, 0, 0} for a button, one
    /// direction of a "Move") are played as `key` instead, from now on and in
    /// every run once the player's settings are saved (settings.save()). It sits
    /// on top of the game's bindings, whenever they're made. False for a key it
    /// doesn't know or an empty context or action. Unreal:
    /// UEnhancedInputUserSettings::MapPlayerKey, then SaveSettings.
    bool bind_player_key(const std::string& context, const std::string& action, const std::string& key,
                         Vec3 value = Vec3(1.0f, 0.0f, 0.0f)) {
        return api().input_bind_player_key(ctx(), context.c_str(), action.c_str(), key.c_str(), detail::c(value));
    }
    /// The player takes the row's key off: played as none until bound or reset
    /// again. False for an empty context or action. Unreal: UnMapPlayerKey.
    bool unbind_player_key(const std::string& context, const std::string& action, Vec3 value = Vec3(1.0f, 0.0f, 0.0f)) {
        return api().input_unbind_player_key(ctx(), context.c_str(), action.c_str(), detail::c(value));
    }
    /// The row back to the game's own keys; false if the player had chosen none
    /// for it. Unreal: ResetAllPlayerKeysInRow.
    bool reset_player_key(const std::string& context, const std::string& action, Vec3 value = Vec3(1.0f, 0.0f, 0.0f)) {
        return api().input_reset_player_key(ctx(), context.c_str(), action.c_str(), detail::c(value));
    }
    /// Every row back to the game's own keys. Unreal: ResetKeyProfileToDefault.
    void reset_player_keys() { api().input_reset_player_keys(ctx()); }
    /// Takes the mouse for the game (hidden, its movement the mouse axes) or
    /// frees it (the cursor shows, the keys stay the game's), at once. Only in
    /// InputMode::Game; the engine frees it for no key itself. Unreal:
    /// FViewport::CaptureMouse.
    void set_mouse_captured(bool captured) { api().input_set_mouse_captured(ctx(), captured); }
    /// Unreal: FViewport::HasMouseCapture.
    bool is_mouse_captured() const { return api().input_is_mouse_captured(ctx()); }
    /// The names of the keys and mouse buttons that went down this frame, keys
    /// first; also in InputMode::Widgets, for a menu (none while a text box has
    /// the keys). Unreal: a focused widget's NativeOnKeyDown, BindKey(EKeys::AnyKey).
    std::vector<std::string> keys_just_pressed() const {
        std::vector<std::string> keys;
        for (uint32_t i = 0, n = api().input_key_count_just_pressed(ctx()); i < n; ++i) {
            std::string key(16, '\0');
            uint32_t length = api().input_key_just_pressed(ctx(), i, key.data(), static_cast<uint32_t>(key.size()));
            if (length >= key.size()) {
                key.assign(length + 1, '\0');
                api().input_key_just_pressed(ctx(), i, key.data(), static_cast<uint32_t>(key.size()));
            }
            key.resize(length);
            keys.push_back(key);
        }
        return keys;
    }
};

/// `events`: calling other actors' on_event.
class EventsGroup : public detail::Group {
public:
    using Group::Group;
    /// Calls `on_event` of another actor next frame, with this one as `from`.
    void send(Entity to, const std::string& name) { api().events_send(ctx(), to.bits(), name.c_str()); }
    /// The names of the events `object` answers: those its class says it does
    /// (`static void answers(nos::EventList&)`), then the engine's own it answers
    /// for what it is (turn_on, turn_off, toggle on a light; play, stop on a
    /// sound; show, hide on any object of the level). None if it's gone. What
    /// Properties offers for an EventCall. Unreal: a class's functions
    /// (UClass::FindFunctionByName); Godot: Object.get_method_list.
    std::vector<std::string> answered_by(Entity object) const {
        std::vector<std::string> names;
        for (uint32_t i = 0, n = api().events_answered_count(ctx(), object.bits()); i < n; ++i) {
            char small[64];
            uint32_t length = api().events_answered_at(ctx(), object.bits(), i, small, sizeof(small));
            std::string name(small, length < sizeof(small) ? length : sizeof(small) - 1);
            if (length >= sizeof(small)) {
                name.resize(length + 1);
                api().events_answered_at(ctx(), object.bits(), i, name.data(), length + 1);
                name.resize(length);
            }
            names.push_back(name);
        }
        return names;
    }
};

/// `sound`: playing sounds. Unreal: UGameplayStatics' sound functions, UAudioComponent.
class SoundGroup : public detail::Group {
public:
    using Group::Group;
    /// Plays a sound file or folder once, at this actor; gives the voice.
    /// Nothing if empty. Unreal: SpawnSoundAttached.
    Entity play(const std::string& sound) { return Entity(api().sound_play(ctx(), sound.c_str())); }
    /// Starts a sound placed in the level. Unreal: UAudioComponent::Play.
    void start(Entity object) { api().sound_start(ctx(), object.bits()); }
    /// Fades out a voice, or everything that comes from an object. Unreal: FadeOut.
    void fade_out(Entity what, float seconds) { api().sound_fade_out(ctx(), what.bits(), seconds); }
    /// Plays a sound with your own settings, anywhere; gives the voice, for
    /// fade_out. Nothing if it's empty, or `place` is on an object that's gone
    /// (or removed until play stops).
    /// Unreal: SpawnSoundAtLocation (SpawnSound2D, SpawnSoundAttached) with
    /// its volume, pitch and attenuation.
    Entity play_with(const SoundSource& sound, SoundPlace place) {
        NosSoundSource s = to_c(sound);
        return Entity(api().sound_play_with(ctx(), &s, place.c()));
    }
    /// As play_with, from `seconds` into its file (past its end none of it is
    /// heard, unless it loops: then from as far round).
    /// Unreal: UAudioComponent::Play(StartTime), FadeIn's start time.
    Entity play_from(const SoundSource& sound, SoundPlace place, float seconds) {
        NosSoundSource s = to_c(sound);
        return Entity(api().sound_play_from(ctx(), &s, place.c(), seconds));
    }
    /// Brings a voice's volume, or that of everything playing from an object, to
    /// `volume` (0 or more, times the sound's own) over `seconds`, from where it
    /// is; at once for 0. At 0 it's silent but plays on, heard again from where it
    /// has got to: layers of one piece started together stay in step. What an
    /// object plays after this starts at its own volume.
    /// Unreal: UAudioComponent::AdjustVolume.
    void set_volume(Entity what, float volume, float seconds = 0.0f) {
        api().sound_set_volume(ctx(), what.bits(), volume, seconds);
    }
    /// Whether a voice still plays (also while it fades in or out, or waits for
    /// its file or next repeat), or anything does from an object; false once it
    /// has ended. Unreal: UAudioComponent::IsPlaying.
    bool is_playing(Entity what) { return api().sound_is_playing(ctx(), what.bits()); }
    /// Where a voice is in its file, in seconds (round its loop as it's heard); of
    /// an object, one of its voices not fading out. 0 if none plays. Unreal: the
    /// playback time UAudioComponent::OnAudioPlaybackPercent tells.
    float time(Entity what) { return api().sound_time(ctx(), what.bits()); }
    /// Brings a sound group (by its name in Project Settings > Sound; empty: the
    /// Default Group) to `volume`, 0 to 1, over `seconds`, on top of its own and
    /// Tools > Sound Volumes, until play stops: an options menu's slider, music
    /// faded out for a scene. Unreal: UGameplayStatics::SetSoundMixClassOverride.
    void set_group_volume(const std::string& group, float volume, float seconds = 0.0f) {
        api().sound_set_group_volume(ctx(), group.c_str(), volume, seconds);
    }
    /// The volume game code gave a sound group, where it has got to; 1 if none.
    /// Ducking by other groups isn't in it.
    float group_volume(const std::string& group) { return api().sound_group_volume(ctx(), group.c_str()); }

private:
    /// What the C interface takes; its texts are `sound`'s own, so it lives no longer.
    static NosSoundSource to_c(const SoundSource& sound) {
        NosSoundSource s{};
        s.sound = sound.sound.c_str();
        s.volume = sound.volume;
        s.pitch = sound.pitch;
        s.vary_volume = sound.vary_volume;
        s.vary_pitch = sound.vary_pitch;
        s.looping = sound.looping;
        s.pause_min = sound.pause[0];
        s.pause_max = sound.pause[1];
        s.fade = sound.fade;
        s.group = sound.group.c_str();
        s.has_attenuation = sound.attenuation.has_value();
        if (const Attenuation* a = sound.attenuation ? &*sound.attenuation : nullptr) {
            s.attenuation = {static_cast<uint32_t>(a->shape), a->radius, detail::c(a->size), a->falloff,
                             static_cast<uint32_t>(a->curve), a->through_walls};
        }
        return s;
    }
};

/// `widgets`: the interface, made from code element by element over the
/// player's view, on panels in the level and over placed cameras' pictures.
/// Sizes are in design pixels, of a 480-line picture (on a panel, its own
/// pixels). Unreal: CreateWidget, widget components, building
/// UMG widgets in C++.
class WidgetsGroup : public detail::Group {
public:
    using Group::Group;
    /// A new, empty root over the player's view, in front of those with a lower
    /// z_order; until remove or play stops. Unreal: CreateWidget + AddToViewport.
    Entity create_on_screen(int z_order = 0) { return Entity(api().widgets_create_on_screen(ctx(), z_order)); }
    /// A new, empty root on a Panel placed in the level (its object), filling
    /// its picture; sizes in it are the panel's own pixels. Goes with the panel,
    /// remove or Stop; false if `panel` isn't a Panel. Unreal:
    /// UWidgetComponent::SetWidget, World space.
    Entity create_on_panel(Entity panel) { return Entity(api().widgets_create_on_panel(ctx(), panel.bits())); }
    /// A new, empty root over a placed Security Camera's picture (its object),
    /// on every TV tuned to it; false if `camera` isn't one. Unreal: a widget
    /// drawn into a scene capture's render target.
    Entity create_on_camera(Entity camera) { return Entity(api().widgets_create_on_camera(ctx(), camera.bits())); }
    /// Points the pointer for panels along the line from `start` to `end`, for
    /// this frame (call it each tick); the Panel it's on. Something solid in
    /// front hides a panel; this actor and `ignore` are left out. Unreal:
    /// UWidgetInteractionComponent's trace, GetHoveredWidgetComponent.
    Entity aim_pointer(Vec3 start, Vec3 end, const std::vector<Entity>& ignore = {}) {
        std::vector<NosEntity> left_out = detail::bits_of(ignore);
        return Entity(api().widgets_aim_pointer(ctx(), detail::c(start), detail::c(end), left_out.data(),
                                                static_cast<uint32_t>(left_out.size())));
    }
    /// The panel pointer's button down, like the mouse's left button. Unreal:
    /// UWidgetInteractionComponent::PressPointerKey(EKeys::LeftMouseButton).
    void press_pointer() { api().widgets_press_pointer(ctx()); }
    /// And up: a button pressed and still pointed at is clicked. Unreal: ReleasePointerKey.
    void release_pointer() { api().widgets_release_pointer(ctx()); }
    /// A new element in `parent`, after those already there; false if `parent`
    /// can't hold one. Unreal: ConstructWidget + AddChild.
    Entity add(Entity parent, WidgetType type, const std::string& name) {
        return Entity(api().widgets_add(ctx(), parent.bits(), static_cast<uint32_t>(type), name.c_str()));
    }
    /// Takes it away with everything in it. Unreal: RemoveFromParent.
    void remove(Entity element) {
        api().widgets_remove(ctx(), element.bits());
        // Its functions go with it. (Those inside it are never called again
        // either: a handle isn't given out twice.)
        clicks_.erase(element.bits());
        checks_.erase(element.bits());
        values_.erase(element.bits());
        texts_.erase(element.bits());
        commits_.erase(element.bits());
    }
    /// `under` itself or the first element in it called `name`. Unreal: GetWidgetFromName.
    Entity find(Entity under, const std::string& name) const {
        return Entity(api().widgets_find(ctx(), under.bits(), name.c_str()));
    }
    /// Unreal: UTextBlock::SetText.
    void set_text(Entity element, const std::string& text) {
        api().widgets_set_text(ctx(), element.bits(), text.c_str());
    }
    /// Hidden, it keeps its room. Unreal: SetVisibility.
    void set_visible(Entity element, bool visible) { api().widgets_set_visible(ctx(), element.bits(), visible); }
    /// A text's colour, an image's tint, a box's background, a bar's fill, a
    /// button's colour, what's behind a model. Unreal: SetColorAndOpacity, SetBrushColor...
    void set_colour(Entity element, Colour colour) {
        api().widgets_set_colour(ctx(), element.bits(), {colour.r, colour.g, colour.b, colour.a});
    }
    /// A file in assets/: an image, or a widget material (.material.ron of the
    /// kind Widget) drawn from its blocks; "" for a plain block. Unreal:
    /// UImage::SetBrushFromTexture, SetBrushFromMaterial.
    void set_image(Entity element, const std::string& image) {
        api().widgets_set_image(ctx(), element.bits(), image.c_str());
    }
    /// 0 to 1. Unreal: UProgressBar::SetPercent.
    void set_progress(Entity element, float value) { api().widgets_set_progress(ctx(), element.bits(), value); }
    /// In a canvas. Unreal: UCanvasPanelSlot::SetAnchors + SetAlignment.
    void set_anchor(Entity element, Anchor anchor) {
        api().widgets_set_anchor(ctx(), element.bits(), static_cast<uint32_t>(anchor));
    }
    /// From its anchor, x right and y down. Unreal: UCanvasPanelSlot::SetPosition.
    void set_position(Entity element, float x, float y) { api().widgets_set_position(ctx(), element.bits(), x, y); }
    /// 0 for as big as what it holds. Unreal: UCanvasPanelSlot::SetSize, SetAutoSize.
    void set_size(Entity element, float width, float height) {
        api().widgets_set_size(ctx(), element.bits(), width, height);
    }
    /// In a row, column, overlay, grid, box or button. Unreal: a slot's
    /// SetHorizontalAlignment, SetVerticalAlignment.
    void set_alignment(Entity element, Align across, Align down) {
        api().widgets_set_alignment(ctx(), element.bits(), static_cast<uint32_t>(across), static_cast<uint32_t>(down));
    }
    /// Room inside its edges. Unreal: UBorder::SetPadding.
    void set_padding(Entity element, float left, float top, float right, float bottom) {
        api().widgets_set_padding(ctx(), element.bits(), left, top, right, bottom);
    }
    /// Room between the elements of a row, column, scroll box or grid.
    void set_gap(Entity element, float across, float down) { api().widgets_set_gap(ctx(), element.bits(), across, down); }
    /// Cells in a grid's rows. Unreal: UUniformGridPanel's rows and columns.
    void set_columns(Entity element, uint32_t columns) { api().widgets_set_columns(ctx(), element.bits(), columns); }
    /// A font file in assets/ ("" for the engine's own) and its size (0 keeps
    /// it). Unreal: UTextBlock::SetFont.
    void set_font(Entity element, const std::string& font, float size = 0.0f) {
        api().widgets_set_font(ctx(), element.bits(), font.c_str(), size);
    }
    /// A copy behind it, moved by x, y; alpha 0 takes it away. Unreal:
    /// SetShadowOffset + SetShadowColorAndOpacity.
    void set_shadow(Entity element, float x, float y, Colour colour = {0.0f, 0.0f, 0.0f, 0.8f}) {
        api().widgets_set_shadow(ctx(), element.bits(), x, y, {colour.r, colour.g, colour.b, colour.a});
    }
    /// Where the lines of a text are in a box wider than they are (set_size, or words
    /// that wrap): at its start, centred, at its end, or with both sides straight
    /// (Fill). set_alignment places the box itself. Unreal: UTextBlock::SetJustification.
    void set_text_alignment(Entity element, Align align) {
        api().widgets_set_text_alignment(ctx(), element.bits(), static_cast<uint32_t>(align));
    }
    /// Calls `function` each time `button` is clicked, until it or this actor
    /// goes; another replaces it, an empty one ({}) stops it. Unreal:
    /// UButton::OnClicked.AddDynamic (Clear with an empty one).
    void on_clicked(Entity button, std::function<void()> function) {
        if (!function) {
            clicks_.erase(button.bits());
            return;
        }
        if (api().widgets_on_clicked(ctx(), button.bits())) clicks_[button.bits()] = std::move(function);
    }

    /// Calls `function` with whether it's ticked each time the player ticks or
    /// unticks `check_box` (not when code sets it); an empty one stops it.
    /// Unreal: UCheckBox::OnCheckStateChanged.AddDynamic.
    void on_check_changed(Entity check_box, std::function<void(bool)> function) {
        listen(check_box, NOS_CHANGED_CHECKED, checks_, std::move(function));
    }
    /// Calls `function` with the value each time the player moves `slider`.
    /// Unreal: USlider::OnValueChanged.AddDynamic.
    void on_value_changed(Entity slider, std::function<void(float)> function) {
        listen(slider, NOS_CHANGED_VALUE, values_, std::move(function));
    }
    /// Calls `function` with the writing each time the player types in or rubs
    /// out a letter of `text_box`. Unreal: UEditableTextBox::OnTextChanged.AddDynamic.
    void on_text_changed(Entity text_box, std::function<void(const std::string&)> function) {
        listen(text_box, NOS_CHANGED_TEXT, texts_, std::move(function));
    }
    /// Calls `function` with the writing and how when the player is done with
    /// `text_box`: Enter, clicked off, or Escape (which keeps what's typed).
    /// Unreal: UEditableTextBox::OnTextCommitted.AddDynamic (ETextCommit).
    void on_text_committed(Entity text_box, std::function<void(const std::string&, TextCommit)> function) {
        listen(text_box, NOS_COMMITTED_TEXT, commits_, std::move(function));
    }

    /// What a text or text box says (what the player typed); empty for
    /// anything else. Unreal: UTextBlock::GetText, UEditableTextBox::GetText.
    std::string text(Entity element) const {
        std::string words(64, '\0');
        uint32_t length = api().widgets_text(ctx(), element.bits(), words.data(), static_cast<uint32_t>(words.size()));
        if (length >= words.size()) {
            words.assign(length + 1, '\0');
            api().widgets_text(ctx(), element.bits(), words.data(), static_cast<uint32_t>(words.size()));
        }
        words.resize(length);
        return words;
    }
    /// Ticks or unticks a check box, without calling on_check_changed.
    /// Unreal: UCheckBox::SetIsChecked.
    void set_checked(Entity check_box, bool checked) { api().widgets_set_checked(ctx(), check_box.bits(), checked); }
    /// Unreal: UCheckBox::IsChecked.
    bool is_checked(Entity check_box) const { return api().widgets_is_checked(ctx(), check_box.bits()); }
    /// Whether the mouse is over the element now (its box, shown, on its
    /// widget's picture; any element, also where another covers it). Unreal:
    /// UWidget::IsHovered.
    bool is_hovered(Entity element) const { return api().widgets_is_hovered(ctx(), element.bits()); }
    /// A slider's value, kept in its range and on a step, without calling
    /// on_value_changed. Unreal: USlider::SetValue.
    void set_value(Entity slider, float value) { api().widgets_set_value(ctx(), slider.bits(), value); }
    /// A slider's value or how full a bar is. Unreal: USlider::GetValue, UProgressBar::GetPercent.
    float value(Entity element) const { return api().widgets_value(ctx(), element.bits()); }
    /// A slider's smallest and largest value and its step (0 for any). Unreal:
    /// USlider::SetMinValue, SetMaxValue, SetStepSize.
    void set_range(Entity slider, float min, float max, float step = 0.0f) {
        api().widgets_set_range(ctx(), slider.bits(), min, max, step);
    }
    /// Shown dimmed in a text box while it's empty. Unreal: UEditableTextBox::SetHintText.
    void set_hint(Entity text_box, const std::string& hint) {
        api().widgets_set_hint(ctx(), text_box.bits(), hint.c_str());
    }
    /// The most letters the player can type (and set_text puts in); what's in
    /// it is cut to it. 0 for no limit. Unreal has none.
    void set_max_length(Entity text_box, uint32_t letters) {
        api().widgets_set_max_length(ctx(), text_box.bits(), letters);
    }

    /// An edge round a text's letters, `size` design pixels thick; 0 or alpha 0
    /// takes it away. Unreal: FSlateFontInfo::OutlineSettings, with SetFont.
    void set_outline(Entity text, float size = 1.0f, Colour colour = {0.0f, 0.0f, 0.0f, 1.0f}) {
        api().widgets_set_outline(ctx(), text.bits(), size, {colour.r, colour.g, colour.b, colour.a});
    }
    /// The edge of a box, button, check box or text box. Unreal: the brush's
    /// OutlineSettings Width and Color.
    void set_edge(Entity element, float width, Colour colour) {
        api().widgets_set_edge(ctx(), element.bits(), width, {colour.r, colour.g, colour.b, colour.a});
    }
    /// Round corners on a box or button. Unreal: the brush's OutlineSettings.CornerRadii.
    void set_corners(Entity element, float radius) { api().widgets_set_corners(ctx(), element.bits(), radius); }
    /// A button's colour as it is, under the pointer, and held. Unreal:
    /// UButton::SetStyle (FButtonStyle Normal, Hovered, Pressed).
    void set_button_colours(Entity button, Colour normal, Colour hovered, Colour pressed) {
        api().widgets_set_button_colours(ctx(), button.bits(), {normal.r, normal.g, normal.b, normal.a},
                                         {hovered.r, hovered.g, hovered.b, hovered.a},
                                         {pressed.r, pressed.g, pressed.b, pressed.a});
    }

    /// How solid it is with what's in it: 1 solid, 0 gone. Changed where it's
    /// drawn. Unreal: UWidget::SetRenderOpacity.
    void set_opacity(Entity element, float opacity) { api().widgets_set_opacity(ctx(), element.bits(), opacity); }
    /// Moved from where its panel puts it, without moving the others. Unreal:
    /// UWidget::SetRenderTranslation.
    void set_translation(Entity element, Vec2 by) { api().widgets_set_translation(ctx(), element.bits(), by.x, by.y); }
    /// Blinks until stop_animations: shown for the first `shown` part of every
    /// `every` seconds. Unreal: a looping widget animation (PlayAnimation).
    void play_blink(Entity element, float every, float shown = 0.5f) {
        api().widgets_play_blink(ctx(), element.bits(), every, shown);
    }
    /// Fades from opacity `from` to `to` over `seconds`, and stays at `to`.
    /// Unreal: PlayAnimation of a RenderOpacity animation.
    void play_fade(Entity element, float from, float to, float seconds, Ease ease = Ease::Linear) {
        api().widgets_play_fade(ctx(), element.bits(), from, to, seconds, static_cast<uint32_t>(ease));
    }
    /// Moves from translation `from` to `to` over `seconds`, and stays at `to`.
    /// Unreal: PlayAnimation of a RenderTransform animation.
    void play_move(Entity element, Vec2 from, Vec2 to, float seconds, Ease ease = Ease::Linear) {
        api().widgets_play_move(ctx(), element.bits(), from.x, from.y, to.x, to.y, seconds, static_cast<uint32_t>(ease));
    }
    /// Stops its blink, fade and move: back to its own opacity and translation.
    /// Unreal: StopAllAnimations.
    void stop_animations(Entity element) { api().widgets_stop_animations(ctx(), element.bits()); }
    /// Whether a blink, fade or move plays on it. Unreal: IsAnyAnimationPlaying.
    bool is_animating(Entity element) const { return api().widgets_is_animating(ctx(), element.bits()); }

    /// The 3D model a Model element shows, a file in assets/ ("" for none), in a
    /// small scene of its own: a light of its own, nothing of the level's light,
    /// fog or effects, over what's behind it or its set_colour. It all fits
    /// however it's turned, and shows once it's loaded. Unreal: a scene capture's
    /// render target in a UImage.
    void set_model(Entity element, const std::string& model) {
        api().widgets_set_model(ctx(), element.bits(), model.c_str());
    }
    /// Plays one of its animation clips again and again, from now on the one
    /// shown; "" for at rest, which is how it's framed. Unreal:
    /// USkeletalMeshComponent::PlayAnimation.
    void set_model_animation(Entity element, const std::string& clip) {
        api().widgets_set_model_animation(ctx(), element.bits(), clip.c_str());
    }
    /// Turns it to this many degrees: yaw around, to the right; pitch with its
    /// top towards the viewer, within set_model_limits; roll over its side. The
    /// light stays where it is. Unreal: SetRelativeRotation.
    void set_model_turn(Entity element, float yaw, float pitch, float roll = 0.0f) {
        api().widgets_set_model_turn(ctx(), element.bits(), yaw, pitch, roll);
    }
    /// How it's turned now, also by the mouse and its spin: yaw (x), pitch (y)
    /// and roll (z) in degrees. Unreal: GetRelativeRotation.
    Vec3 model_turn(Entity element) const { return detail::cpp(api().widgets_model_turn(ctx(), element.bits())); }
    /// Turns it by this many degrees more: a stick's or the keys' share each
    /// tick. Unreal: AddRelativeRotation.
    void turn_model(Entity element, float yaw, float pitch, float roll = 0.0f) {
        api().widgets_turn_model(ctx(), element.bits(), yaw, pitch, roll);
    }
    /// Spins it by this many degrees of yaw a second; 0 to stop. Unreal:
    /// URotatingMovementComponent::RotationRate.
    void set_model_spin(Entity element, float degrees_per_second) {
        api().widgets_set_model_spin(ctx(), element.bits(), degrees_per_second);
    }
    /// How close it is: 1 and all of it fits, 2 twice as large; within
    /// set_model_limits. Unreal: a scene capture's FOVAngle.
    void set_model_zoom(Entity element, float zoom) { api().widgets_set_model_zoom(ctx(), element.bits(), zoom); }
    /// How close it is now, also by the wheel; 0 for anything else.
    float model_zoom(Entity element) const { return api().widgets_model_zoom(ctx(), element.bits()); }
    /// Where it's seen from: degrees to its right and over it, with a lens of
    /// `lens` degrees across the element's shorter side (it fits whatever the
    /// lens). Unreal: a scene capture's rotation and FOVAngle.
    void set_model_view(Entity element, float around, float above, float lens = 28.0f) {
        api().widgets_set_model_view(ctx(), element.bits(), around, above, lens);
    }
    /// Its own light: the direction it shines in as the viewer sees it (x to the
    /// right, y up, z towards them), colour, strength and how much comes from all
    /// around, as the level's sun and ambient light. Unreal: a directional and a
    /// sky light in a lighting channel of its own.
    void set_model_light(Entity element, Vec3 direction, Colour colour, float strength = 0.9f, float ambient = 0.35f) {
        api().widgets_set_model_light(ctx(), element.bits(), detail::c(direction), {colour.r, colour.g, colour.b, colour.a},
                                      strength, ambient);
    }
    /// Lets the player turn it by dragging and zoom it with the wheel, how fast:
    /// 1 is half a turn for a drag across its shorter side and a tenth closer for
    /// each notch, below 0 the other way, 0 not at all (as at first). Unreal:
    /// a UUserWidget's OnMouseMove.
    void set_model_mouse(Entity element, float turning, float zooming) {
        api().widgets_set_model_mouse(ctx(), element.bits(), turning, zooming);
    }
    /// The least and most pitch (-90 and 90 at first) and zoom (0.5 and 3), for
    /// the mouse and game code alike. Unreal: ViewPitchMin, ViewPitchMax.
    void set_model_limits(Entity element, float min_pitch, float max_pitch, float min_zoom, float max_zoom) {
        api().widgets_set_model_limits(ctx(), element.bits(), min_pitch, max_pitch, min_zoom, max_zoom);
    }

private:
    template <class>
    friend struct detail::Class;

    /// The engine checks the control is the kind for `what` (and warns if not).
    template <class F>
    void listen(Entity control, uint32_t what, std::map<uint64_t, F>& functions, F function) {
        if (!function) {
            functions.erase(control.bits());
            return;
        }
        if (api().widgets_on_changed(ctx(), control.bits(), what)) functions[control.bits()] = std::move(function);
    }

    /// The engine says the button was clicked.
    void clicked(uint64_t button) {
        auto found = clicks_.find(button);
        if (found == clicks_.end()) return;
        // A copy: the function may remove the button or set another.
        std::function<void()> function = found->second;
        function();
    }

    /// The engine says the player changed a control.
    void changed(uint64_t control, uint32_t what, float number, const char* text, uint32_t how) {
        const std::string words = text ? text : "";
        auto call = [control](auto& functions, auto... arguments) {
            auto found = functions.find(control);
            if (found == functions.end()) return;
            auto function = found->second;
            function(arguments...);
        };
        switch (what) {
            case NOS_CHANGED_CHECKED: call(checks_, number != 0.0f); break;
            case NOS_CHANGED_VALUE: call(values_, number); break;
            case NOS_CHANGED_TEXT: call(texts_, words); break;
            case NOS_COMMITTED_TEXT: call(commits_, words, static_cast<TextCommit>(how)); break;
            default: break;
        }
    }

    std::map<uint64_t, std::function<void()>> clicks_;
    std::map<uint64_t, std::function<void(bool)>> checks_;
    std::map<uint64_t, std::function<void(float)>> values_;
    std::map<uint64_t, std::function<void(const std::string&)>> texts_;
    std::map<uint64_t, std::function<void(const std::string&, TextCommit)>> commits_;
};

/// `transform`: where this and other objects are, how big, what they're
/// attached to. Unreal: AActor's transform and attachment functions.
class TransformGroup : public detail::Group {
public:
    using Group::Group;
    /// This actor's. Unreal: GetActorTransform.
    nos::Transform get() const { return get_of(self()).value_or(nos::Transform{}); }
    /// Unreal: SetActorTransform.
    void set(const nos::Transform& t) { set_of(self(), t); }
    /// Unreal: GetActorLocation.
    Vec3 location() const { return get().translation; }
    /// Another object's; nothing if it's gone.
    std::optional<nos::Transform> get_of(Entity of) const {
        NosTransform out{};
        if (!api().transform_get_of(ctx(), of.bits(), &out)) return std::nullopt;
        return detail::cpp(out);
    }
    /// False if it's gone. What physics moves is put back where its body is:
    /// move that with teleport.
    bool set_of(Entity of, const nos::Transform& t) { return api().transform_set_of(ctx(), of.bits(), detail::c(t)); }
    /// Puts an object somewhere else at once, with the body physics moves or the
    /// character's own movement: nothing between is hit, and it goes on from
    /// there. With `keep_velocity` as fast as it was (through a portal), else
    /// from standing still (back to a checkpoint): put somewhere in its on_begin,
    /// it also loses the start speed its Properties give it, unless
    /// `keep_velocity` is true. `to` is as get_of gives it:
    /// from what it's attached to, for an attached object, which stays attached
    /// there. A character stays upright and looks the way it's turned, and is lifted out
    /// of what it's put into, up to 2 m, as where play starts. What sleeps
    /// wakes, also what lay on it. False if it's gone, or `to` has a number that
    /// isn't one (NaN, infinite). Unreal: SetActorTransform with
    /// ETeleportType::TeleportPhysics (`keep_velocity`) or ResetPhysics.
    bool teleport(Entity of, const nos::Transform& to, bool keep_velocity = false) {
        return api().transform_teleport(ctx(), of.bits(), detail::c(to), keep_velocity);
    }
    std::optional<Vec3> location_of(Entity of) const {
        auto t = get_of(of);
        if (!t) return std::nullopt;
        return t->translation;
    }
    /// Metres to another object; infinite if it's gone. Unreal: GetDistanceTo.
    float distance_to(Entity other) const { return api().transform_distance_to(ctx(), other.bits()); }
    /// The box its meshes fill in the world, without what's attached to it; nothing
    /// if it has none yet. Unreal: GetActorBounds.
    std::optional<Bounds> bounds_of(Entity of) const {
        NosBounds out{};
        if (!api().transform_bounds_of(ctx(), of.bits(), &out)) return std::nullopt;
        return Bounds{detail::cpp(out.center), detail::cpp(out.half_size)};
    }
    /// Moves and turns `child` with `parent`, `offset` from it in the parent's
    /// directions (-Z ahead), the same frame, until detach or play stops.
    /// attach_to has more: a bone to attach to, and keeping its place or size; what
    /// it says of attached objects goes for this too. Unreal: AttachToActor.
    void attach(Entity child, Entity parent, const nos::Transform& offset = {}) {
        api().transform_attach(ctx(), child.bits(), parent.bits(), detail::c(offset));
    }
    /// Attaches `child` to `point` of `parent`: a bone or an empty of its model by
    /// its name in Blender, or a point added to the model in the editor's Model tab
    /// (attach_points; of two with one name the added one), or "" for the object
    /// itself. From then on it moves and turns with it, the same frame its animation moves it, until
    /// detach or play stops.
    ///
    /// `rules` say what becomes of its location, rotation and size: from the point,
    /// with `offset` (metres and turn in the point's own directions), or kept as
    /// they are in the world now. Left out, it goes there as big as it is. A point
    /// has no size of its own, whatever the skeleton's is; the object's counts.
    ///
    /// While attached:
    /// - its transform is from the object it's attached to, also at a point: moved
    ///   by set_of or teleport, it stays attached there
    /// - physics doesn't move it; let go of, it does again, from standing still,
    ///   unless turned off (physics.set_simulating)
    /// - it's solid, but not for what carries it nor for what else that carries
    /// - it's hidden, destroyed and Static by itself: a Static one's baked light
    ///   and shadow stay where they were. If what it's attached to is destroyed,
    ///   it's let go of where it is
    ///
    /// For a model still loading, it's there once the model is. Its file changed in
    /// the editor, the point is found again by its name; gone, it stays where the
    /// point was, and the log says so. False, and it stays as it was, if either is
    /// gone, `parent` is attached to `child`, there's no such point or `child` is a
    /// character (the log says so). Unreal: AttachToActor with a SocketName and
    /// FAttachmentTransformRules.
    bool attach_to(Entity child, Entity parent, const std::string& point, const nos::Transform& offset = {},
                   AttachRules rules = AttachRules::snap_keep_size()) {
        NosAttachRules how{static_cast<uint32_t>(rules.location), static_cast<uint32_t>(rules.rotation),
                           static_cast<uint32_t>(rules.scale)};
        return api().transform_attach_to(ctx(), child.bits(), parent.bits(), point.c_str(), detail::c(offset), how);
    }
    /// The names of what things can be attached to on `of`'s model, parents first:
    /// its bones, its empties and its objects, as named in Blender; then the points
    /// added in the editor's Model tab, but for those on a part it hasn't got any
    /// more. None for what isn't a model, or one that's still loading. Unreal:
    /// GetAllSocketNames.
    std::vector<std::string> attach_points(Entity of) const {
        std::vector<std::string> names;
        for (uint32_t i = 0, n = api().transform_attach_point_count(ctx(), of.bits()); i < n; ++i) {
            char small[64];
            uint32_t length = api().transform_attach_point_at(ctx(), of.bits(), i, small, sizeof(small));
            std::string name(small, length < sizeof(small) ? length : sizeof(small) - 1);
            if (length >= sizeof(small)) {
                name.resize(length + 1);
                api().transform_attach_point_at(ctx(), of.bits(), i, name.data(), length + 1);
                name.resize(length);
            }
            names.push_back(name);
        }
        return names;
    }
    /// Where `point` of `of`'s model is in the world, and the way it's turned: the
    /// end of a gun, a monster's mouth. As last drawn, for one that's animated: the
    /// animations move on after the classes' on_tick. Its size is the object's.
    /// Nothing if it has no such point. Unreal: GetSocketTransform.
    std::optional<nos::Transform> attach_point(Entity of, const std::string& point) const {
        NosTransform out{};
        if (!api().transform_attach_point(ctx(), of.bits(), point.c_str(), &out)) return std::nullopt;
        return detail::cpp(out);
    }
    /// What `child` is attached to: the object, also at a point of it; no object if
    /// it isn't attached. Unreal: GetAttachParentActor.
    Entity attach_parent(Entity child) const { return Entity(api().transform_attach_parent(ctx(), child.bits())); }
    /// The objects attached to `parent`, at any point of it; not those attached to
    /// them. Unreal: GetAttachedActors.
    std::vector<Entity> attached_to(Entity parent) const {
        return detail::entities([&](NosEntity* out, uint32_t max) {
            return api().transform_attached_to(ctx(), parent.bits(), out, max);
        });
    }
    /// Lets go of it where it is now. Physics moves it from there if it's set to,
    /// from standing still: give it a speed with physics.set_velocity or a push to
    /// throw it. Unreal: DetachFromActor.
    void detach(Entity child) { api().transform_detach(ctx(), child.bits()); }
    /// Lets an attached `child` catch up with its place instead of keeping to
    /// it, for things that feel carried: each speed is the share of the way it
    /// closes a second (1 - e^(-speed * seconds)); 0 keeps it there at once
    /// (the default). Worked out after the player's view moves, until play
    /// stops. Unreal: USpringArmComponent::CameraLagSpeed, CameraRotationLagSpeed.
    void set_attach_lag(Entity child, float location_speed, float rotation_speed) {
        api().transform_set_attach_lag(ctx(), child.bits(), location_speed, rotation_speed);
    }
};

/// `world`: the level as a whole: time, finding, adding and removing objects. Unreal:
/// UWorld, UGameplayStatics.
class WorldGroup : public detail::Group {
public:
    using Group::Group;
    /// Seconds since the last frame, as on_tick gets. Unreal: GetDeltaSeconds.
    float delta_seconds() const { return api().world_delta_seconds(ctx()); }
    /// Seconds since play started, not counting those the game was paused.
    /// Unreal: GetTimeSeconds.
    float time_seconds() const { return api().world_time_seconds(ctx()); }
    /// Pauses the game, or lets it go on, from the next frame: its time stands
    /// still, and with it physics, characters, animations, particles, sounds and
    /// videos; no class gets on_tick but those with
    /// `static constexpr bool ticks_when_paused = true;`, no input action does
    /// anything for the others, and timers and routines wait. Widgets on the
    /// screen go on (clicks, text boxes, their animations), and events still
    /// arrive, so a menu works; the animations of widgets on panels and placed
    /// cameras' pictures stand still with the world. A sound played while paused
    /// is heard once the game goes on, but at once, as what plays goes on, in a
    /// sound group with Plays While Paused (Project Settings > Sound), as a menu's.
    /// The game goes on with the keys as they are then: one let go of during the
    /// pause goes up, and one pressed during it and still held goes down
    /// (action_started), as if pressed now. A menu closed by a key the game uses
    /// too calls input.release_held_keys() as it ends the pause, and the key
    /// counts once it's pressed again (input.set_mode to another mode does that
    /// by itself).
    /// Over when play stops. Unreal: UGameplayStatics::SetGamePaused.
    void set_paused(bool paused) { api().world_set_paused(ctx(), paused); }
    /// Whether the game is paused, as set_paused last said (at once, though the
    /// pause starts with the next frame). Unreal: UGameplayStatics::IsGamePaused.
    bool is_paused() const { return api().world_is_paused(ctx()); }
    /// Sets how strong gravity is, in metres per second each second along the
    /// up axis (below 0 falls down: -9.81 is Earth's, -1.62 the Moon's), from
    /// the next physics step until play stops: Level Settings > World > Gravity.
    /// Physics objects fall with it times their own Gravity, characters times
    /// their gravity scale (and jump higher when it's weaker). What isn't a
    /// number is left out. Unreal: AWorldSettings::GlobalGravityZ with
    /// bGlobalGravitySet.
    void set_gravity(float gravity) { api().world_set_gravity(ctx(), gravity); }
    /// The gravity in effect, metres per second each second along the up axis:
    /// the level's own, else Earth's (-9.81). Unreal: UWorld::GetGravityZ.
    float gravity() const { return api().world_gravity(ctx()); }
    /// Sets how fast the game's time goes, from the next frame until play
    /// stops: 1 as it is, 0.5 half as fast (slow motion), 2 twice; kept within
    /// 0.0001 and 20, what isn't a number left out. Level Settings > World >
    /// Time scale. Physics, characters, animations, particles, timers,
    /// routines, on_tick's seconds and time_seconds go with it; sounds, widgets
    /// on the screen and on_tick while paused don't. Unreal:
    /// UGameplayStatics::SetGlobalTimeDilation.
    void set_time_scale(float scale) { api().world_set_time_scale(ctx(), scale); }
    /// How fast the game's time goes, as set. Unreal:
    /// UGameplayStatics::GetGlobalTimeDilation.
    float time_scale() const { return api().world_time_scale(ctx()); }
    /// The first level object with this name in the Outliner.
    Entity find(const std::string& name) { return Entity(api().world_find(ctx(), name.c_str())); }
    /// The character the player controls. Unreal: GetPlayerPawn.
    Entity player_pawn() { return Entity(api().world_player_pawn(ctx())); }
    /// The object running the level's rules: made with Level Settings > Game >
    /// Rules class (else the project's) as play started; none without one.
    /// Unreal: UGameplayStatics::GetGameMode.
    Entity game_rules() { return Entity(api().world_game_rules(ctx())); }
    /// The object showing what's on the screen over the view: made with Level
    /// Settings > Game > HUD class (else the project's) as play started; none
    /// without one. Unreal: APlayerController::GetHUD.
    Entity hud() { return Entity(api().world_hud(ctx())); }
    /// A level object's name, as the Scene lists it and find finds it by; "" if it
    /// isn't one or it's gone. Unreal: AActor::GetActorLabel.
    std::string name_of(Entity object) const {
        return detail::text([&](char* out, uint32_t size) { return api().world_name_of(ctx(), object.bits(), out, size); });
    }
    /// Opens another level, at the start of the next frame: every object of this
    /// one ends (on_end) and goes, but those kept across levels
    /// (keep_across_levels), with the screen's widgets (but a kept object's), a
    /// pause, sequences playing, the view through a camera and the input mode;
    /// the new level's objects begin once its files are read
    /// (is_loading_level). The game's flags, counts and values stay (game).
    /// `path` is a level's file in assets/ ("levels/Hall.level.ron", best a field
    /// of AssetKind::Level); the same level opens anew. False, and nothing
    /// changes, if there's no such level. In the editor's Play, Stop goes back to
    /// the level that was open. Unreal: UGameplayStatics::OpenLevel.
    bool load_level(const std::string& path) { return api().world_load_level(ctx(), path.c_str()); }
    /// The open level's file in assets/ ("levels/Hall.level.ron"); "" for a level
    /// that isn't a file. Unreal: UGameplayStatics::GetCurrentLevelName.
    std::string level() const {
        return detail::text([&](char* out, uint32_t size) { return api().world_level(ctx(), out, size); });
    }
    /// The level the game starts on (Project Settings > Levels > Start Level), in
    /// assets/: for a menu's New Game; "" if none is set. Unreal:
    /// UGameMapsSettings::GetGameDefaultMap.
    std::string start_level() const {
        return detail::text([&](char* out, uint32_t size) { return api().world_start_level(ctx(), out, size); });
    }
    /// Ends the game at the end of the frame; in the editor's Play, stops Play.
    /// Unreal: UKismetSystemLibrary::QuitGame.
    void quit() { api().world_quit(ctx()); }
    /// Keeps an object (with what's attached to it, its components and the widgets
    /// its class made on the screen) when another level opens, or not: its class
    /// goes on, without on_end and on_begin, while the next level loads and after,
    /// until play stops. For a loading screen, music, a game's own data. Unity:
    /// Object.DontDestroyOnLoad; Unreal: what lives in the UGameInstance.
    void keep_across_levels(Entity object, bool keep = true) { api().world_keep_across_levels(ctx(), object.bits(), keep); }
    bool is_kept_across_levels(Entity object) const { return api().world_is_kept_across_levels(ctx(), object.bits()); }
    /// Whether the open level's files (models, materials, textures) are still being
    /// read: its objects haven't begun yet. Objects kept across levels go on
    /// meanwhile, to show a loading screen. Unreal: IsAsyncLoading while a map loads.
    bool is_loading_level() const { return api().world_is_loading_level(ctx()); }
    /// How much of the open level's files have been read, 0 to 1 (1 once it's
    /// loaded), for a loading screen's bar. Unreal: GetAsyncLoadPercentage (0 to 100).
    float level_loading_progress() const { return api().world_level_loading_progress(ctx()); }
    /// Adds an object to the level until play stops; its class's on_begin
    /// runs next frame. Nothing if its class isn't known. Unreal:
    /// UWorld::SpawnActor (SpawnActorDeferred for the fields).
    Entity spawn(const LevelObjectData& data) {
        std::vector<const char*> tags;
        for (const std::string& tag : data.tags) tags.push_back(tag.c_str());
        std::vector<NosFieldText> fields;
        NosLevelObjectData d{};
        d.name = data.name.c_str();
        d.transform = detail::c(data.transform);
        d.tags = tags.data();
        d.tag_count = static_cast<uint32_t>(tags.size());
        if (data.actor) {
            for (const auto& [field, value] : data.actor->fields) fields.push_back({field.c_str(), value.c_str()});
            d.class_name = data.actor->class_name.c_str();
            d.fields = fields.data();
            d.field_count = static_cast<uint32_t>(fields.size());
        }
        return Entity(api().world_spawn(ctx(), &d));
    }
    /// Adds the objects of a prefab file (`path` in assets/, chosen in
    /// Details with a field of AssetKind::Prefab) until play stops, its middle
    /// at `at`: each moved, turned and scaled with it. Gives them in the
    /// prefab's order, its first (main) one first; their classes' on_begin run
    /// next frame, with fields naming another of them set to that one (not
    /// another copy's). None if the file can't be read; an object naming a
    /// class there's none of is left out (if it's the first, the next is
    /// first). Unreal: UWorld::SpawnActor with a Blueprint
    /// class; Unity: Instantiate.
    std::vector<Entity> spawn_prefab(const std::string& path, const nos::Transform& at = {}) {
        std::vector<NosEntity> made(16);
        uint32_t count = 0;
        // With more objects than room, nothing is made: ask again with room for all.
        while ((count = api().world_spawn_prefab(ctx(), path.c_str(), detail::c(at), made.data(),
                                                 static_cast<uint32_t>(made.size()))) > made.size()) {
            made.resize(count);
        }
        return std::vector<Entity>(made.begin(), made.begin() + count);
    }
    /// Removes an object until play stops. What's attached to it is let go of
    /// where it is. Unreal: Destroy.
    void despawn(Entity what) { api().world_despawn(ctx(), what.bits()); }
    /// The first object in the Outliner with `tag` (or one under it).
    Entity first_with_tag(const std::string& tag) {
        NosEntity found = 0;
        api().world_all_with_tag(ctx(), tag.c_str(), &found, 1);
        return Entity(found);
    }
    /// Every object with `tag` (or one under it), in the Outliner's order.
    /// Unreal: GetAllActorsWithTag.
    std::vector<Entity> all_with_tag(const std::string& tag) {
        return detail::entities([&](NosEntity* out, uint32_t max) {
            return api().world_all_with_tag(ctx(), tag.c_str(), out, max);
        });
    }
};

/// `tags`: the tags set in an object's Details. Unreal: AActor::Tags.
class TagsGroup : public detail::Group {
public:
    using Group::Group;
    /// It has `tag`, or a tag under it: "Item.Key" is true for Item.Key.Red.
    /// Unreal: ActorHasTag.
    bool has(Entity of, const std::string& tag) const { return api().tags_has(ctx(), of.bits(), tag.c_str()); }
    uint32_t count(Entity of) const { return api().tags_count(ctx(), of.bits()); }
    /// Tag number `index`, from 0 to count - 1; empty if there's none. A tag
    /// left empty in Details is "" too: only `count` tells them apart.
    std::string at(Entity of, uint32_t index) const {
        std::string tag(64, '\0');
        uint32_t length = api().tags_at(ctx(), of.bits(), index, tag.data(), static_cast<uint32_t>(tag.size()));
        if (length >= tag.size()) {
            tag.assign(length + 1, '\0');
            api().tags_at(ctx(), of.bits(), index, tag.data(), static_cast<uint32_t>(tag.size()));
        }
        tag.resize(length);
        return tag;
    }
    std::vector<std::string> all(Entity of) const {
        std::vector<std::string> tags;
        for (uint32_t i = 0, n = count(of); i < n; ++i) tags.push_back(at(of, i));
        return tags;
    }
    /// Until play stops: a door can be tagged "Open" while it is.
    void add(Entity of, const std::string& tag) { api().tags_add(ctx(), of.bits(), tag.c_str()); }
    /// Takes that exact tag off until play stops.
    void remove(Entity of, const std::string& tag) { api().tags_remove(ctx(), of.bits(), tag.c_str()); }
};

/// `physics`: collision, what's in a space and collision volumes. Unreal:
/// UWorld's traces and overlap queries, shape components' overlaps.
class PhysicsGroup : public detail::Group {
public:
    using Group::Group;
    /// The solid objects in a box (half its size along each axis, turned by
    /// `rotation`), nearest first. Characters count; this actor's object and
    /// those in `ignore` are left out. Unreal: BoxOverlapActors.
    std::vector<Entity> overlap_box(Vec3 center, Vec3 half_size, Quat rotation = {},
                                    const std::vector<Entity>& ignore = {}) {
        std::vector<NosEntity> left_out = detail::bits_of(ignore);
        NosQuat turn{rotation.x, rotation.y, rotation.z, rotation.w};
        return detail::entities([&](NosEntity* out, uint32_t max) {
            return api().physics_overlap_box(ctx(), detail::c(center), detail::c(half_size), turn, left_out.data(),
                                             static_cast<uint32_t>(left_out.size()), out, max);
        });
    }
    /// Off: the player walks through it and rays miss it, until play stops.
    /// Unreal: SetActorEnableCollision.
    void set_collision_enabled(Entity of, bool enabled) {
        api().physics_set_collision_enabled(ctx(), of.bits(), enabled);
    }
    /// The first solid thing on the line from `start` to `end`: what the player
    /// looks at (from camera.view_point()), whether a shot hits. A Sight ray:
    /// what Blocks Sight in its collision filter stops it. This actor's object
    /// and those in `ignore` are left out. Nothing if it hits nothing. What it hit
    /// is made of comes with it (Hit::physics_material, Hit::surface).
    /// Unreal: LineTraceSingleByChannel on Visibility with FCollisionQueryParams.
    std::optional<Hit> cast_ray(Vec3 start, Vec3 end, const std::vector<Entity>& ignore = {}) {
        std::vector<NosEntity> left_out = detail::bits_of(ignore);
        NosHit out{};
        if (!api().physics_cast_ray(ctx(), detail::c(start), detail::c(end), left_out.data(),
                                    static_cast<uint32_t>(left_out.size()), &out))
            return std::nullopt;
        return detail::hit(api(), ctx(), out);
    }
    /// As cast_ray, a ray of the kind `kind`: "Sight", "Camera" or one of Project
    /// Settings > Collision (an unknown one is cast as Sight). Unreal:
    /// LineTraceSingleByChannel with a trace channel.
    std::optional<Hit> cast_ray_of_kind(Vec3 start, Vec3 end, const std::string& kind,
                                        const std::vector<Entity>& ignore = {}) {
        std::vector<NosEntity> left_out = detail::bits_of(ignore);
        NosHit out{};
        if (!api().physics_cast_ray_of_kind(ctx(), detail::c(start), detail::c(end), kind.c_str(), left_out.data(),
                                            static_cast<uint32_t>(left_out.size()), &out))
            return std::nullopt;
        return detail::hit(api(), ctx(), out);
    }
    /// Gives `of` the collision filter called `filter` until play stops: a built-in
    /// one ("Solid", "No Collision", "Overlap All"...), the game's, "Default" (the
    /// one for what it is) or "Custom" (its own). An unknown name is left out.
    /// Unreal: UPrimitiveComponent::SetCollisionProfileName.
    void set_collision_filter(Entity of, const std::string& filter) {
        api().physics_set_collision_filter(ctx(), of.bits(), filter.c_str());
    }
    /// The name of the filter `of` collides as ("Solid", "Character", "Custom"...).
    /// Unreal: GetCollisionProfileName.
    std::string collision_filter_of(Entity of) const {
        std::string name(32, '\0');
        uint32_t length = api().physics_collision_filter_of(ctx(), of.bits(), name.data(), static_cast<uint32_t>(name.size()));
        if (length >= name.size()) {
            name.assign(length + 1, '\0');
            api().physics_collision_filter_of(ctx(), of.bits(), name.data(), static_cast<uint32_t>(name.size()));
        }
        name.resize(length);
        return name;
    }
    /// Makes the filter of `of` Custom (a copy of the one it had) with `response`
    /// to the object or ray kind `kind`, until play stops. Unreal:
    /// SetCollisionResponseToChannel.
    void set_collision_response(Entity of, const std::string& kind, CollisionResponse response) {
        api().physics_set_collision_response(ctx(), of.bits(), kind.c_str(), static_cast<uint32_t>(response));
    }
    /// What the filter of `of` does with the object or ray kind `kind`; Ignore for
    /// a kind there's none of. Unreal: GetCollisionResponseToChannel.
    CollisionResponse collision_response_of(Entity of, const std::string& kind) const {
        return static_cast<CollisionResponse>(api().physics_collision_response_of(ctx(), of.bits(), kind.c_str()));
    }
    /// Whether `of` sets off the volumes whose filter overlaps it, until play
    /// stops. Unreal: SetGenerateOverlapEvents.
    void set_overlap_events(Entity of, bool on) { api().physics_set_overlap_events(ctx(), of.bits(), on); }
    /// As set, else all but Static objects. Unreal: GetGenerateOverlapEvents.
    bool overlap_events_of(Entity of) const { return api().physics_overlap_events_of(ctx(), of.bits()); }
    /// Whether the class of `of` hears its hits (on_hit), until play stops.
    /// Unreal: SetNotifyRigidBodyCollision.
    void set_hit_events(Entity of, bool on) { api().physics_set_hit_events(ctx(), of.bits(), on); }
    /// On unless turned off. Unreal: bNotifyRigidBodyCollision.
    bool hit_events_of(Entity of) const { return api().physics_hit_events_of(ctx(), of.bits()); }
    /// Gives `of` a collision volume, or changes its one, until play stops; its
    /// class hears what comes in and goes out from the next frame. Unreal:
    /// adding a UBoxComponent (USphereComponent, UCapsuleComponent).
    void set_volume(Entity of, const CollisionVolume& volume) {
        NosVolume v{static_cast<uint32_t>(volume.shape), detail::c(volume.half_size), volume.radius,
                    volume.half_height, detail::c(volume.offset), volume.filter.c_str(),
                    volume.only_tag.c_str()};
        api().physics_set_volume(ctx(), of.bits(), &v);
    }
    /// Takes its volume away until play stops; what was in it gets on_overlap_end.
    /// Unreal: DestroyComponent.
    void remove_volume(Entity of) { api().physics_remove_volume(ctx(), of.bits()); }
    /// What is in this actor's volume, in the order it came in. Unreal:
    /// GetOverlappingActors.
    std::vector<Entity> overlapping() const { return overlapping_of(self()); }
    /// What is in another object's volume.
    std::vector<Entity> overlapping_of(Entity of) const {
        return detail::entities([&](NosEntity* out, uint32_t max) {
            return api().physics_overlapping_of(ctx(), of.bits(), out, max);
        });
    }
    /// `other` is in this actor's volume. Unreal: IsOverlappingActor.
    bool is_overlapping(Entity other) const {
        return api().physics_is_overlapping_of(ctx(), self().bits(), other.bits());
    }

    // Pushing objects that simulate physics (Simulate physics in their
    // Properties), in the world's directions. For any other object these do
    // nothing, return false and warn once in the log.

    /// Pushes `of` with `force` (newtons) through its centre of mass for this
    /// frame: called every tick, it pushes steadily, the same at any frame rate.
    /// With `accel_change` it's an acceleration (m/s²) whatever it weighs.
    /// Nothing before its body is made (the frame it's spawned). Unreal:
    /// UPrimitiveComponent::AddForce; Unity: AddForce with ForceMode.Force.
    bool add_force(Entity of, Vec3 force, bool accel_change = false) {
        return api().physics_add_force(ctx(), of.bits(), detail::c(force), accel_change);
    }
    /// add_force at `at`, a point of the world: off its centre it turns too.
    /// Unreal: AddForceAtLocation.
    bool add_force_at(Entity of, Vec3 force, Vec3 at) {
        return api().physics_add_force_at(ctx(), of.bits(), detail::c(force), detail::c(at));
    }
    /// A sudden push, once: `impulse` in newton-seconds, so its speed changes
    /// by impulse / mass; with `velocity_change` a change of speed (m/s)
    /// whatever it weighs. Given the frame it's spawned, it gets it as it
    /// starts. Unreal: AddImpulse; Unity: AddForce with ForceMode.Impulse.
    bool add_impulse(Entity of, Vec3 impulse, bool velocity_change = false) {
        return api().physics_add_impulse(ctx(), of.bits(), detail::c(impulse), velocity_change);
    }
    /// add_impulse at `at`, a point of the world: off its centre it spins too.
    /// Unreal: AddImpulseAtLocation.
    bool add_impulse_at(Entity of, Vec3 impulse, Vec3 at) {
        return api().physics_add_impulse_at(ctx(), of.bits(), detail::c(impulse), detail::c(at));
    }
    /// Turns `of` with `torque` (newton-metres around the world's axes) for
    /// this frame; with `accel_change` an angular acceleration (rad/s²).
    /// Unreal: AddTorqueInRadians; Unity: AddTorque.
    bool add_torque(Entity of, Vec3 torque, bool accel_change = false) {
        return api().physics_add_torque(ctx(), of.bits(), detail::c(torque), accel_change);
    }
    /// How fast and which way it moves, m/s, at once; its spin stays. Unreal:
    /// SetPhysicsLinearVelocity; Unity: Rigidbody.linearVelocity.
    bool set_velocity(Entity of, Vec3 velocity) {
        return api().physics_set_velocity(ctx(), of.bits(), detail::c(velocity));
    }
    /// How fast and which way it moves, m/s; 0 for an object that doesn't
    /// simulate physics. Unreal: GetPhysicsLinearVelocity.
    Vec3 velocity(Entity of) const { return detail::cpp(api().physics_velocity(ctx(), of.bits())); }
    /// Turns physics on or off for it, until play stops (Simulate physics in its
    /// Properties). On, it falls, tumbles and can be pushed from where it is,
    /// standing still: give it a speed with set_velocity or a push right after. It
    /// has the mass and the rest its Properties give it, also after it was off;
    /// without any, those Properties start with (30 kg). One that's attached is let
    /// go of first. Off, it stays where it is, solid, and what lies on it goes on
    /// lying there; but one moved by bones, or with No Collision, is solid only
    /// while its physics is on. False if it's gone, or it can't be on: for a Static
    /// object, a character or one without a shape or model (with a warning;
    /// attached, it stays so). Unreal:
    /// SetSimulatePhysics; Unity: Rigidbody.isKinematic.
    bool set_simulating(Entity of, bool on) { return api().physics_set_simulating(ctx(), of.bits(), on); }
    /// It falls, tumbles and can be pushed; not while it's attached to something.
    /// Unreal: IsSimulatingPhysics.
    bool is_simulating(Entity of) const { return api().physics_is_simulating(ctx(), of.bits()); }
};

/// `camera`: the player's view and the arm it's on. Unreal:
/// APlayerCameraManager, USpringArmComponent.
class CameraGroup : public detail::Group {
public:
    using Group::Group;
    /// Where the player's view is and the way it faces (forward()). Unreal:
    /// GetPlayerViewPoint.
    nos::Transform view_point() const { return detail::cpp(api().camera_view_point(ctx())); }
    /// The player's camera as an object, to attach things to: they stay put on screen.
    Entity object() const { return Entity(api().camera_object(ctx())); }
    /// The root of the arm the view is on, as an object to attach things to: at
    /// the player's eyes, turned where they look, in first and third person
    /// (object() is the view at the arm's end, pulled in by walls). False if
    /// there's no player. Unreal: the character's USpringArmComponent itself.
    Entity arm_object() const { return Entity(api().camera_arm_object(ctx())); }
    /// Puts the player's view that far behind their eyes, in metres, pulled in
    /// where something's in the way: 0 is first person, more third person.
    /// Unreal: USpringArmComponent::TargetArmLength.
    void set_arm_length(float metres) { api().camera_set_arm_length(ctx(), metres); }
    float arm_length() const { return api().camera_arm_length(ctx()); }
    /// Lets the player look from `min` to `max` radians (down below 0), within
    /// straight down and up; -89.9 to 89.9 degrees unless set. Unreal:
    /// APlayerCameraManager::ViewPitchMin, ViewPitchMax.
    void set_view_pitch_limits(float min, float max) { api().camera_set_view_pitch_limits(ctx(), min, max); }
    float view_pitch_min() const { return api().camera_view_pitch_min(ctx()); }
    float view_pitch_max() const { return api().camera_view_pitch_max(ctx()); }
    /// Has the player see through `object` from now (none: their own view again),
    /// blending from what they see now over `seconds` with `ease` (0: a cut). A
    /// placed Camera is seen through with its own field of view and, if it holds its
    /// aspect ratio (Properties > Camera > Letterbox), black bars where
    /// the screen is wider or taller; any other object as it faces. If the object
    /// goes, the player's own view is back. The player's input still moves them.
    /// Unreal: APlayerController::SetViewTargetWithBlend.
    void see_through(Entity object, float seconds = 0.0f, Ease ease = Ease::Linear) {
        api().camera_see_through(ctx(), object.bits(), seconds, static_cast<uint32_t>(ease));
    }
    /// The object the player sees through; none for their own view. Unreal:
    /// APlayerController::GetViewTarget.
    Entity seen_through() const { return Entity(api().camera_seen_through(ctx())); }
};

/// `components`: what's on an object: its class, and its own components (its
/// Properties' Components list). Unreal: FindComponentByClass, GetComponents.
class ComponentsGroup : public detail::Group {
public:
    using Group::Group;
    /// The component of `of` called `name`, as its Properties lists it under
    /// Components (a light, a sound, a model, a collision volume...): what the
    /// functions of its kind take (light.set_intensity, sound.start). No entity if
    /// it has none of that name. Unreal: GetComponentByClass, FindComponentByTag;
    /// here by its name.
    Entity find(Entity of, const std::string& name) const {
        return Entity(api().components_find(ctx(), of.bits(), name.c_str()));
    }
    /// Every component of `of`, in the order Properties lists them, then those
    /// added by add; not those removed. Unreal: AActor::GetComponents.
    std::vector<Entity> list(Entity of) const {
        return detail::entities([&](NosEntity* out, uint32_t max) { return api().components_list(ctx(), of.bits(), out, max); });
    }
    /// The object a component is of; no entity if `component` isn't one. Unreal:
    /// UActorComponent::GetOwner.
    Entity owner_of(Entity component) const { return Entity(api().components_owner_of(ctx(), component.bits())); }
    /// A component's name; empty if it isn't one. Unreal: UObject::GetName.
    std::string name_of(Entity component) const {
        std::string name(32, '\0');
        uint32_t length = api().components_name_of(ctx(), component.bits(), name.data(), static_cast<uint32_t>(name.size()));
        if (length >= name.size()) {
            name.assign(length + 1, '\0');
            api().components_name_of(ctx(), component.bits(), name.data(), static_cast<uint32_t>(name.size()));
        }
        name.resize(length);
        return name;
    }
    /// Adds a component to the object `of` until play stops, `at` its place from it:
    /// of `kind`, one of + Add's ("Point Light", "Spot Light", "Sound", "Particles",
    /// "Collision Volume", "Model" without a file yet), or the name of one of the
    /// game's component classes (a nos::Component), a place with that class on it,
    /// which begins next frame. Called `name`, or the kind's name if empty, made
    /// apart from its others ("Sound 2": name_of says which). A light lights as
    /// Dynamic. No entity if `of` isn't an object (a component isn't one), there's
    /// no such kind or class (the log says), or `at` has a number that isn't one.
    /// Unreal: AActor::AddComponentByClass.
    Entity add(Entity of, const std::string& kind, const std::string& name = "", const Transform& at = {}) {
        return Entity(api().components_add(ctx(), of.bits(), kind.c_str(), name.c_str(), detail::c(at)));
    }
    /// Removes a component of an object until play stops: its class ends (on_end,
    /// unless it's the one asking, whose on_end waits for Stop), and what was in its
    /// volume and is in none of its object's others leaves it next frame
    /// (on_component_overlap_end, on_overlap_end). The components on it go on what
    /// it was on (at its point), where they are, as Properties' Components list does:
    /// they and their classes go on, and Stop puts them back as the level has them.
    /// False if `component` isn't one, or is gone already. Unreal:
    /// UActorComponent::DestroyComponent with bPromoteChildren.
    bool remove(Entity component) { return api().components_remove(ctx(), component.bits()); }
    /// Puts `component` on `parent`, another component of its object or the object
    /// itself (its root), at `point` of that one's model (a bone, an empty, a point
    /// added in the Model tab, as transform.attach_points lists them; "" for none),
    /// `offset` from it as `rules` say. From then on it moves with that one, the same
    /// frame its animation moves it, until detach, another attach_to or play stops,
    /// which puts it back on what the level has it on. False, and it stays as it was,
    /// if either is gone, they aren't of one object (an object itself is attached with
    /// transform.attach_to), `parent` is on `component`, there's no such point or it's
    /// a Baked light (the log says why). Unreal: USceneComponent::AttachToComponent with
    /// a SocketName.
    bool attach_to(Entity component, Entity parent, const std::string& point = "", const nos::Transform& offset = {},
                   AttachRules rules = AttachRules::snap()) {
        NosAttachRules how{static_cast<uint32_t>(rules.location), static_cast<uint32_t>(rules.rotation),
                           static_cast<uint32_t>(rules.scale)};
        return api().components_attach_to(ctx(), component.bits(), parent.bits(), point.c_str(), detail::c(offset), how);
    }
    /// Takes `component` off the component it's on (or the point), back onto its
    /// object itself where it is now: it moves with the object from there, until play
    /// stops. Nothing if it's on its object already, or isn't a component. Unreal:
    /// DetachFromComponent with KeepWorldTransform, though there a component let go of
    /// stays still in the world; here it's on its object again.
    void detach(Entity component) { api().components_detach(ctx(), component.bits()); }
    /// What `component` is on: another component of its object, or the object itself
    /// (also at a point of either); no entity if it isn't a component. Unreal:
    /// USceneComponent::GetAttachParent (the root component for one on it).
    Entity attach_parent(Entity component) const { return Entity(api().components_attach_parent(ctx(), component.bits())); }
    /// The object of the class on `of`, if that is T or built on T, to read its
    /// fields and call functions of its own: which item a thing is, whether a door
    /// is locked. nullptr if it isn't, or it's gone. Asked in on_begin, the other may
    /// have its fields but not have begun yet: what its own on_begin sets comes after.
    /// Read it in this event and don't
    /// keep it: its object can be destroyed. The engine's functions (tags, sound...)
    /// don't work in a function called this way, as it isn't that object's event: to
    /// have it do something, send it one (events.send). Unreal: Cast<T>(Actor).
    template <class T>
    const T* get(Entity of) const;
};

/// `data`: the game's data assets, files of assets/ that only hold values, each of
/// a kind the game declares (nos::GameData). Unreal: UAssetManager.
class DataGroup : public detail::Group {
public:
    using Group::Group;
    /// The data asset of the kind T called `name`: its file's path in assets/
    /// ("Items/Tape.data.ron") or only its name ("Tape"). False, and a warning in
    /// the log, if there's no such one; of several of one name, the first by path
    /// (and a warning). Unreal: GetPrimaryAssetObject.
    template <class T>
    DataRef<T> get(const std::string& name) const {
        const NosClass* kind = listed<T>();
        return read<T>([&](const void** data, char* path, uint32_t size) {
            return api().data_get(ctx(), kind, name.c_str(), data, path, size);
        });
    }
    /// Every data asset of the kind T, by path. Unreal: GetPrimaryAssetIdList.
    template <class T>
    std::vector<DataRef<T>> all() const {
        const NosClass* kind = listed<T>();
        std::vector<DataRef<T>> found;
        for (uint32_t i = 0, n = api().data_count(ctx(), kind); i < n; ++i) {
            found.push_back(read<T>([&](const void** data, char* path, uint32_t size) {
                return api().data_at(ctx(), kind, i, data, path, size);
            }));
        }
        return found;
    }

private:
    template <class T>
    static const NosClass* listed() {
        return detail::listed_kind<T>("data");
    }
    /// One data asset, from `give(data, path, size)`, asked again if its path is long.
    template <class T, class Give>
    static DataRef<T> read(Give give) {
        const void* data = nullptr;
        char small[128];
        uint32_t length = give(&data, small, static_cast<uint32_t>(sizeof(small)));
        if (length < sizeof(small)) return DataRef<T>(std::string(small, length), data);
        std::string path(length + 1, '\0');
        give(&data, path.data(), length + 1);
        path.resize(length);
        return DataRef<T>(std::move(path), data);
    }
};

/// `tables`: the game's data tables, files of assets/ (Name.table.ron) of named rows,
/// every row of one kind of data the game declares (a nos::GameData listed with
/// NOS_DATA): an item list, enemies' stats, lines of text, made from a spreadsheet's
/// CSV. A table is given by its path in assets/ ("Data/Enemies.table.ron", best a
/// field of AssetKind::DataTable) or only its name ("Enemies"); rows by their names,
/// in any case. Read as play starts, only to be read. Unreal: UDataTable.
class TablesGroup : public detail::Group {
public:
    using Group::Group;
    /// The row called `row` of the table `table`, its rows of the kind T: its values,
    /// where they are until play stops; nullptr, and a warning in the log, if there's no
    /// such table or row, or its rows are of another kind (of several tables of one
    /// name, the first by path, and a warning). Ask has_row first for a row that may not
    /// be there. Unreal: UDataTable::FindRow<T>(RowName, ContextString).
    template <class T>
    const T* row(const std::string& table, const std::string& row) const {
        const NosClass* kind = detail::listed_kind<T>("tables");
        return static_cast<const T*>(api().tables_row(ctx(), table.c_str(), kind, row.c_str()));
    }
    /// The row a RowRef field names, as above; nullptr, without a warning, if it
    /// names none (is_none). Unreal: FDataTableRowHandle::GetRow<T>.
    template <class T>
    const T* row(const RowRef<T>& at) const {
        static_assert(!std::is_same_v<T, AnyRow>, "a RowRef<AnyRow> says no kind: use tables.row<T>(field.table, field.row)");
        return at.is_none() ? nullptr : row<T>(at.table, at.row);
    }
    /// Whether the table has a row called `row`, of whatever kind: no warning for one
    /// that isn't there (one for a table that isn't). Unreal:
    /// UDataTableFunctionLibrary::DoesDataTableRowExist.
    bool has_row(const std::string& table, const std::string& row) const {
        return api().tables_has_row(ctx(), table.c_str(), row.c_str());
    }
    /// The names of the table's rows, in its order; none, and a warning, if there's no
    /// such table. Unreal: UDataTable::GetRowNames.
    std::vector<std::string> row_names(const std::string& table) const {
        std::string all = detail::text([&](char* out, uint32_t size) {
            return api().tables_row_names(ctx(), table.c_str(), out, size);
        });
        std::vector<std::string> names;
        for (size_t at = 0; at < all.size();) {
            size_t end = all.find('\n', at);
            if (end == std::string::npos) end = all.size();
            names.push_back(all.substr(at, end - at));
            at = end + 1;
        }
        return names;
    }
};

/// `curves`: the game's curves, files of assets/ (Name.curve.ron) of keys drawn by
/// hand, read at any time along them: a lamp's flicker, a fade, the night's light over
/// the hours. A number, a vector or a colour curve, each part its own keys, holding,
/// going straight or bending smoothly between them, and before the first and after the
/// last as it says (held, straight on, repeated). Given by its path in assets/
/// ("Data/Flicker.curve.ron", best a field of AssetKind::Curve) or only its name
/// ("Flicker"); its time is what it's drawn in (seconds, hours, a share from 0 to 1).
/// Read as play starts. Unreal: UCurveFloat, UCurveLinearColor, UCurveVector.
class CurvesGroup : public detail::Group {
public:
    using Group::Group;
    /// The number curve's value at `time`; none, and a warning in the log, if there's no
    /// such curve or it isn't a number curve (of several of one name, the first by path,
    /// and a warning). Unreal: UCurveFloat::GetFloatValue.
    std::optional<float> value(const std::string& curve, float time) const {
        float out = 0.0f;
        if (!api().curves_value(ctx(), curve.c_str(), time, &out)) return std::nullopt;
        return out;
    }
    /// The colour curve's colour at `time`, as a colour picker shows it; none, as value.
    /// Unreal: UCurveLinearColor::GetLinearColorValue.
    std::optional<Colour> colour(const std::string& curve, float time) const {
        NosColour out{0.0f, 0.0f, 0.0f, 0.0f};
        if (!api().curves_colour(ctx(), curve.c_str(), time, &out)) return std::nullopt;
        return Colour{out.r, out.g, out.b, out.a};
    }
    /// The vector curve's vector at `time`; none, as value. Unreal:
    /// UCurveVector::GetVectorValue.
    std::optional<Vec3> vector(const std::string& curve, float time) const {
        NosVec3 out{0.0f, 0.0f, 0.0f};
        if (!api().curves_vector(ctx(), curve.c_str(), time, &out)) return std::nullopt;
        return detail::cpp(out);
    }
    /// The time of the curve's first key and of its last (any kind of curve, all its
    /// parts): how long it takes to play through once. None if it has no keys; none,
    /// and a warning, if there's no such curve. Unreal: UCurveBase::GetTimeRange.
    std::optional<std::pair<float, float>> time_range(const std::string& curve) const {
        float first = 0.0f, last = 0.0f;
        if (!api().curves_time_range(ctx(), curve.c_str(), &first, &last)) return std::nullopt;
        return std::make_pair(first, last);
    }
};

/// `light`: a spot light added to an object, and any light's settings, placed
/// in the level or added, until play stops. The setters give false if `of`
/// isn't a light. The level's Directional Light and Ambient Light are lights
/// too: shown, intensity and colour, and the Directional Light's shadows and fog
/// glow. Unreal: USpotLightComponent, ULightComponent's setters.
class LightGroup : public detail::Group {
public:
    using Group::Group;
    /// Gives `of` a spot light drawn per pixel along its -Z (1.8 bright, warm
    /// white, 14 m, 24 degrees until set); one is drawn at a time. False if it's
    /// gone or already a light. Unreal: AddComponentByClass(USpotLightComponent).
    bool add_spot_light(Entity of) { return api().light_add_spot_light(ctx(), of.bits()); }
    /// Off or on again, keeping its settings. Unreal: SetVisibility.
    bool set_visible(Entity of, bool visible) { return api().light_set_visible(ctx(), of.bits(), visible); }
    /// False if it isn't a light. Unreal: IsVisible.
    bool is_visible(Entity of) const { return api().light_is_visible(ctx(), of.bits()); }
    /// 0 or more. Unreal: SetIntensity.
    bool set_intensity(Entity of, float intensity) { return api().light_set_intensity(ctx(), of.bits(), intensity); }
    /// 0 if it isn't a light. Unreal: Intensity.
    float intensity(Entity of) const { return api().light_intensity(ctx(), of.bits()); }
    /// Alpha left out. Unreal: SetLightColor.
    bool set_colour(Entity of, Colour colour) {
        return api().light_set_colour(ctx(), of.bits(), {colour.r, colour.g, colour.b, colour.a});
    }
    /// Transparent black if it isn't a light. Unreal: GetLightColor.
    Colour colour(Entity of) const {
        NosColour c = api().light_colour(ctx(), of.bits());
        return {c.r, c.g, c.b, c.a};
    }
    /// Metres it reaches, 0.01 or more. Unreal: SetAttenuationRadius.
    bool set_range(Entity of, float metres) { return api().light_set_range(ctx(), of.bits(), metres); }
    float range(Entity of) const { return api().light_range(ctx(), of.bits()); }
    /// A spot light's degrees from its middle to its edge, 0 to 89; false for
    /// any other light. Unreal: SetOuterConeAngle.
    bool set_cone_angle(Entity of, float degrees) { return api().light_set_cone_angle(ctx(), of.bits(), degrees); }
    /// 0 if it isn't a spot light. Unreal: OuterConeAngle.
    float cone_angle(Entity of) const { return api().light_cone_angle(ctx(), of.bits()); }
    /// Whether things cast shadows in its light (every light does unless set
    /// otherwise): in real time when lit per pixel, a tube light's from its
    /// middle; baked shadows (per vertex, and per pixel in lightmaps) stay as
    /// baked, and a Baked light baked into the level's lightmaps casts none in
    /// real time (what moves casts no shadow in it). Unreal: SetCastShadows.
    bool set_cast_shadows(Entity of, bool on) { return api().light_set_cast_shadows(ctx(), of.bits(), on); }
    /// False if it isn't a light. Unreal: CastShadows.
    bool casts_shadows(Entity of) const { return api().light_casts_shadows(ctx(), of.bits()); }
    /// How much its light shows in volumetric fog, as a share of what it'd be (0
    /// for none, 1 as it is, at most 100), until play stops: a stronger shaft or
    /// glow without lighting the room more. Counts when lit per pixel, where
    /// there is such fog, but not for a Baked light baked into the level's
    /// lightmaps: its light in fog comes from their light probes, as baked.
    /// Unreal: SetVolumetricScatteringIntensity.
    bool set_fog_glow(Entity of, float share) { return api().light_set_fog_glow(ctx(), of.bits(), share); }
    /// 0 if it isn't a light. Unreal: VolumetricScatteringIntensity.
    float fog_glow(Entity of) const { return api().light_fog_glow(ctx(), of.bits()); }
    /// Whether its light fades evenly to its range, until play stops, instead of
    /// as a real lamp's, which is very bright close by: a flashlight held near a
    /// wall, a lamp right beside one. Counts when lit per pixel; lit per vertex
    /// every light fades so. Unreal: SetUseInverseSquaredFalloff, turned off.
    bool set_fades_evenly(Entity of, bool on) { return api().light_set_fades_evenly(ctx(), of.bits(), on); }
    /// False if it isn't a light, or fades as a real lamp's. Unreal:
    /// bUseInverseSquaredFalloff, turned off.
    bool fades_evenly(Entity of) const { return api().light_fades_evenly(ctx(), of.bits()); }
    /// How fast its light dies off towards its reach where it fades evenly: lit
    /// per vertex always, per pixel with set_fades_evenly. 0.5 (bright nearly up
    /// to its reach) to 16 (gone soon after it leaves the light), 2 for every
    /// light until set (NaN as 2); a baked light's stays in the walls as baked.
    /// Unreal: SetLightFalloffExponent.
    bool set_fade_curve(Entity of, float curve) { return api().light_set_fade_curve(ctx(), of.bits(), curve); }
    /// 2 unless set; 0 if it isn't a light. Unreal: LightFalloffExponent.
    float fade_curve(Entity of) const { return api().light_fade_curve(ctx(), of.bits()); }
    /// How strong its shiny spots are, lit per pixel (per vertex there are none):
    /// 0 for none, 1 as a real light's, at most 2 (NaN as 1). Unreal: SetSpecularScale.
    bool set_shine(Entity of, float share) { return api().light_set_shine(ctx(), of.bits(), share); }
    /// 1 unless set; 0 if it isn't a light. Unreal: SpecularScale.
    float shine(Entity of) const { return api().light_shine(ctx(), of.bits()); }
    /// How much of a placed light's light comes back from what it lights: 0 for
    /// none, 1 as a real light's, at most 6 (NaN as 1). While playing it shows per
    /// pixel, on a point light's; a baked light's stays in the walls as baked.
    /// False for a light from add_spot_light, which has none. Unreal:
    /// SetIndirectLightingIntensity.
    bool set_bounce(Entity of, float share) { return api().light_set_bounce(ctx(), of.bits(), share); }
    /// 1 unless set; 0 if it isn't a placed light. Unreal: IndirectLightingIntensity.
    float bounce(Entity of) const { return api().light_bounce(ctx(), of.bits()); }
    /// How big what shines is, lit per pixel: metres across, 0 (a point) to 2 (NaN
    /// as 0). The bigger, the softer its shadows' edges, the more so the further
    /// from what casts them, and the wider its shiny spots; a tube is as thick.
    /// With the project's Shadow Quality Low edges stay hard, and its shadows in
    /// volumetric fog always do. Soft edges take the graphics card longer.
    /// Unreal: SetSourceRadius, half of it.
    bool set_bulb_size(Entity of, float metres) { return api().light_set_bulb_size(ctx(), of.bits(), metres); }
    /// 0 unless set, or if it isn't a light. Unreal: SourceRadius, half of it.
    float bulb_size(Entity of) const { return api().light_bulb_size(ctx(), of.bits()); }
    /// Where its shadows are looked up, lit per pixel: metres towards the light, 0
    /// to 0.5 (NaN as its kind's usual). More against speckles on lit surfaces,
    /// less where shadows don't touch what casts them; its shadows in volumetric
    /// fog move with it. Unreal: SetShadowBias.
    bool set_shadow_offset(Entity of, float metres) { return api().light_set_shadow_offset(ctx(), of.bits(), metres); }
    /// Unless set, 0.04 for a point or tube light and 0.02 for a spot light; 0 if
    /// it isn't a light. Unreal: ShadowBias.
    float shadow_offset(Entity of) const { return api().light_shadow_offset(ctx(), of.bits()); }
    /// As set_shadow_offset, off the surface the way it faces, in pixels of the
    /// shadow map from corner to corner (1.4 of their sides), 0 to 10: against
    /// stripes where its light only grazes a surface. Does nothing in volumetric
    /// fog. Unreal: SetShadowSlopeBias.
    bool set_shadow_offset_on_slopes(Entity of, float pixels) { return api().light_set_shadow_offset_on_slopes(ctx(), of.bits(), pixels); }
    /// Unless set, 1 for a point or tube light and 1.8 for a spot light; 0 if it
    /// isn't a light. Unreal: ShadowSlopeBias.
    float shadow_offset_on_slopes(Entity of) const { return api().light_shadow_offset_on_slopes(ctx(), of.bits()); }
    /// Whether its shadows cut its light in volumetric fog (lit per pixel, where
    /// there is such fog and it casts shadows). Off, its light there goes through
    /// things, which saves time where nobody sees it. Unreal: SetCastVolumetricShadow.
    bool set_shadows_in_fog(Entity of, bool on) { return api().light_set_shadows_in_fog(ctx(), of.bits(), on); }
    /// On unless set; false if it isn't a light. Unreal: bCastVolumetricShadow.
    bool shadows_in_fog(Entity of) const { return api().light_shadows_in_fog(ctx(), of.bits()); }
    /// Its Warmth in kelvin, 1000 (deep orange) to 15000 (blue; NaN as 6500,
    /// white): a candle about 1900, an old bulb 2700, a tube 4000, moonlight
    /// about 8000. Its light takes that colour (times its own) once
    /// set_colour_from_warmth is on; a baked light's stays in the walls as
    /// baked. Unreal: SetTemperature.
    bool set_warmth(Entity of, float kelvin) { return api().light_set_warmth(ctx(), of.bits(), kelvin); }
    /// 6500 (white) unless set; 0 if it isn't a light. Unreal: Temperature.
    float warmth(Entity of) const { return api().light_warmth(ctx(), of.bits()); }
    /// Whether it shines its colour times its Warmth's colour (true) or its
    /// colour alone; both lighting methods. Unreal: SetUseTemperature.
    bool set_colour_from_warmth(Entity of, bool on) { return api().light_set_colour_from_warmth(ctx(), of.bits(), on); }
    /// False if it isn't a light, or shines its colour alone. Unreal: bUseTemperature.
    bool colour_from_warmth(Entity of) const { return api().light_colour_from_warmth(ctx(), of.bits()); }
    /// The Light groups it's in, 1, 2 and 3, until play stops: it lights only
    /// objects that share one with it (rendering.set_light_groups), in both
    /// lighting methods, and in none lights nothing. Every light and object is in
    /// group 1 alone until set. An object in other groups still stops its light,
    /// leaving a shadow (rendering.set_cast_shadows), and volumetric fog shows it
    /// whatever its groups. A baked light's light stays in the walls as baked.
    /// Unreal: ULightComponent::SetLightingChannels.
    bool set_groups(Entity of, bool one, bool two, bool three) { return api().light_set_groups(ctx(), of.bits(), one, two, three); }
    /// Whether it's in this Light group, 1 to 3 (false for any other number); only
    /// in 1 unless set; false if it isn't a light. Unreal: LightingChannels.
    bool in_group(Entity of, int32_t group) const { return api().light_in_group(ctx(), of.bits(), group); }
    /// A point light's tube: metres along its X axis, 0 (a bulb) to 50, for
    /// light bars and neon tubes; a baked light's light stays in the walls as
    /// baked. False for any other light. Unreal: SetSourceLength.
    bool set_tube_length(Entity of, float metres) { return api().light_set_tube_length(ctx(), of.bits(), metres); }
    /// 0 if it isn't a point light, or is a bulb. Unreal: SourceLength.
    float tube_length(Entity of) const { return api().light_tube_length(ctx(), of.bits()); }
    /// Its Mobility (Properties > Light, or > Directional light), which game code
    /// can't change. A Baked light's light is baked into the level, so it can't be
    /// changed or moved while playing: its set_ functions (but set_visible),
    /// transform.set_of (to another place), teleport and attach_to give false and
    /// warn once. A Directional Light's as it's lit: Dynamic while a Sky's time of
    /// day moves it. Dynamic for a spot light game code added, the Ambient Light,
    /// and what isn't a light. Unreal: USceneComponent::Mobility.
    LightMobility mobility(Entity of) const { return static_cast<LightMobility>(api().light_mobility(ctx(), of.bits())); }
    /// How much light reaches `at` now, 0 in the dark: the level's lamps and spot
    /// lights that are on (each with Cast Shadows stopped by what blocks Sight on the
    /// way, characters left out), its Directional Light (the same if it casts
    /// shadows) and Ambient Light, as their brightness (a white lamp of Intensity 1
    /// right at it gives about 1). Light bounced off walls isn't in it. For a game's
    /// own measure of being seen, as perception's needs_light, or a light gem.
    /// Unreal has none; Unity: LightProbes.GetInterpolatedProbe.
    float brightness_at(Vec3 at) const { return api().light_brightness_at(ctx(), detail::c(at)); }
};

/// `sky`: the level's time of day and the wind, until play stops:
/// `sky.set_time_of_day(18.5f)`. Unreal: a directional light turned from code
/// with the sky following it. The sun itself is the level's Directional Light,
/// a light for the `light` functions: `light.set_cast_shadows(sun, false)`.
class SkyGroup : public detail::Group {
public:
    using Group::Group;

    /// Hours, 0 to 24 (18.5 is half past six in the evening; more or less goes
    /// round: 25 is 1): the sky's sun or moon, colours and stars, and the
    /// level's sun, ambient light, fog and clouds are those of that time from
    /// the next frame. How fast time goes by is the game's: call it as often as
    /// it should change. Lit per vertex, the light baked into static objects
    /// stays as it was baked; the sky, the fog, moving objects and what isn't
    /// baked follow; lit per pixel, a sun whose light is baked (its Mobility
    /// Baked) doesn't turn either, and says so once (`light.mobility` reads
    /// Baked). False if the level has no Sky, or `hours` isn't a number.
    /// Unreal: the directional light's SetActorRotation, or the Sun and Sky
    /// actor's Solar Time.
    bool set_time_of_day(float hours) { return api().sky_set_time_of_day(ctx(), hours); }
    /// Hours, 0 up to 24; none if the sky has no time of day (Properties), or
    /// the level has no Sky. Unreal: the Sun and Sky actor's Solar Time.
    std::optional<float> time_of_day() const {
        float hours = api().sky_time_of_day(ctx());
        if (hours < 0.0f) {
            return std::nullopt;
        }
        return hours;
    }
    /// How hard the wind blows, 0 (still air) to 10 (Level Settings > Wind
    /// strength); 1 is an ordinary wind, 3 a storm. Grass, trees and whatever
    /// else is set to sway lean and swing as much more. Set it a little more each
    /// frame for a storm that rises. Unreal:
    /// UWindDirectionalSourceComponent::SetStrength.
    void set_wind_strength(float strength) { api().sky_set_wind_strength(ctx(), strength); }
    /// Unreal: UWindDirectionalSourceComponent::Strength.
    float wind_strength() const { return api().sky_wind_strength(ctx()); }
    /// Where the wind blows to, in the world (Level Settings > Wind direction);
    /// only its way along the ground counts. False, and nothing changes, if it has
    /// none (zero, straight up or down) or isn't numbers. Unreal: SetActorRotation
    /// of the Wind Directional Source.
    bool set_wind_direction(Vec3 towards) { return api().sky_set_wind_direction(ctx(), detail::c(towards)); }
    /// A unit vector along the ground. Unreal: GetActorForwardVector of the Wind
    /// Directional Source.
    Vec3 wind_direction() const { return detail::cpp(api().sky_wind_direction(ctx())); }
};

/// `screen`: how the picture is drawn, and screen effects over a camera's
/// picture. Unreal: view modes, show flags, post-process materials.
class ScreenGroup : public detail::Group {
public:
    using Group::Group;
    /// Lit, only their light, wireframe… until play stops.
    void set_draw_mode(DrawMode mode) { api().screen_set_draw_mode(ctx(), static_cast<uint32_t>(mode)); }
    DrawMode draw_mode() const { return static_cast<DrawMode>(api().screen_draw_mode(ctx())); }
    /// Whether fog, the sky or particles are drawn, and things sway in the wind,
    /// until play stops.
    void set_show_flag(ShowFlag flag, bool on) { api().screen_set_show_flag(ctx(), static_cast<uint32_t>(flag), on); }
    bool show_flag(ShowFlag flag) const { return api().screen_show_flag(ctx(), static_cast<uint32_t>(flag)); }
    /// Runs `shader` (a .wgsl file in the game's assets, "Shaders/Grey.wgsl",
    /// or a screen effect material, "Materials/Grey.material.ron") over the
    /// picture of `camera`: the player's view (camera.object()) or a
    /// Camera placed in the level, after the effects already on it; if it's on
    /// already, only its weight changes. `weight` 0 (off) to 1 mixes it over
    /// the picture before it. Until remove_effect or play stops. False if
    /// `camera` isn't a camera. Unreal: UCameraComponent::AddOrUpdateBlendable.
    bool add_effect(Entity camera, const std::string& shader, float weight = 1.0f) {
        return api().screen_add_effect(ctx(), camera.bits(), shader.c_str(), weight);
    }
    /// False if it wasn't on. Unreal: UCameraComponent::RemoveBlendable.
    bool remove_effect(Entity camera, const std::string& shader) {
        return api().screen_remove_effect(ctx(), camera.bits(), shader.c_str());
    }
    /// Sets `name`, an f32 in the shader's Settings struct; the others keep
    /// the shader's defaults. False if the effect isn't on `camera` or (once
    /// the shader is loaded) has no such setting. Unreal:
    /// UMaterialInstanceDynamic::SetScalarParameterValue.
    bool set_effect_value(Entity camera, const std::string& shader, const std::string& name, float value) {
        return api().screen_set_effect_value(ctx(), camera.bits(), shader.c_str(), name.c_str(), value);
    }
    /// As set, else the shader's default once loaded, else 0. Unreal:
    /// UMaterialInstanceDynamic::GetScalarParameterValue.
    float effect_value(Entity camera, const std::string& shader, const std::string& name) const {
        return api().screen_effect_value(ctx(), camera.bits(), shader.c_str(), name.c_str());
    }
    /// Sets `name`, a vec2<f32> to vec4<f32> in the shader's Settings struct:
    /// x, y, z, w, as many as it has. One marked // colour takes red, green,
    /// blue (and alpha) as a colour picker shows them (sRGB); the shader gets
    /// it as linear light. False if the effect isn't on `camera` or (once the
    /// shader is loaded) has no such setting. Unreal:
    /// UMaterialInstanceDynamic::SetVectorParameterValue.
    bool set_effect_vector(Entity camera, const std::string& shader, const std::string& name, Vec4 value) {
        NosVec4 v{value.x, value.y, value.z, value.w};
        return api().screen_set_effect_vector(ctx(), camera.bits(), shader.c_str(), name.c_str(), v);
    }
    /// As set, else the shader's default once loaded, else 0. Unreal:
    /// UMaterialInstanceDynamic::GetVectorParameterValue.
    Vec4 effect_vector(Entity camera, const std::string& shader, const std::string& name) const {
        NosVec4 v = api().screen_effect_vector(ctx(), camera.bits(), shader.c_str(), name.c_str());
        return {v.x, v.y, v.z, v.w};
    }
    /// Sets the exposure, tone curve, bloom, ambient occlusion or volumetric fog
    /// of `camera`'s picture (the player's view, camera.object(), or a Camera
    /// placed in the level), over what the Effect Volumes it's in say, until
    /// reset_picture_value or play stops. Counts when lit per pixel. Kept in
    /// the setting's range; false if `camera` isn't a camera. Unreal: a
    /// camera's PostProcessSettings, with its bOverride_ switch on.
    bool set_picture_value(Entity camera, PictureSetting setting, float value) {
        return api().screen_set_picture_value(ctx(), camera.bits(), static_cast<uint32_t>(setting), value);
    }
    /// Lets the Effect Volumes decide it again; false if `camera`
    /// isn't a camera. Unreal: the bOverride_ switch off.
    bool reset_picture_value(Entity camera, PictureSetting setting) {
        return api().screen_reset_picture_value(ctx(), camera.bits(), static_cast<uint32_t>(setting));
    }
    /// As `camera`'s picture has it where it is now: its own, else the Effect
    /// Volumes' and the level's (but the level's exposure isn't in a placed
    /// Camera's picture: the TV showing it gets it); 0 if it isn't a camera.
    float picture_value(Entity camera, PictureSetting setting) const {
        return api().screen_picture_value(ctx(), camera.bits(), static_cast<uint32_t>(setting));
    }
};

/// `log`: messages in the log, after the actor's name. Unreal: UE_LOG.
class LogGroup : public detail::Group {
public:
    using Group::Group;
    void info(const std::string& message) { api().log_write(ctx(), 0, message.c_str()); }
    void warning(const std::string& message) { api().log_write(ctx(), 1, message.c_str()); }
    void error(const std::string& message) { api().log_write(ctx(), 2, message.c_str()); }
};

/// `console`: console commands of this actor's, typed in the editor's Console or the
/// game's console (Project Settings > Input > Console Key), and commands run as if
/// typed. Unreal: IConsoleManager, APlayerController::ConsoleCommand.
class ConsoleGroup : public detail::Group {
public:
    using Group::Group;
    /// Adds the command `name`, which calls `function` with the words typed after
    /// it ("time_of_day 18" gives {"18"}; "quoted words" are one). Typed in any case,
    /// until this actor ends or remove_command. `help` says what it does and what
    /// to type, for the help command and the editor's list. False (and said in the
    /// log) if the name isn't one word of letters, digits, _ . or -, or another's
    /// command has it; one of its own by that name is replaced. Unreal:
    /// IConsoleManager::RegisterConsoleCommand with an FConsoleCommandWithArgsDelegate.
    bool add_command(const std::string& name, const std::string& help, std::function<void(const std::vector<std::string>&)> function) {
        if (!api().console_add_command(ctx(), name.c_str(), help.c_str())) return false;
        functions_[lower(name)] = std::move(function);
        return true;
    }
    /// Takes away its command `name`; false if it has none by that name. Unreal:
    /// IConsoleManager::UnregisterConsoleObject.
    bool remove_command(const std::string& name) {
        functions_.erase(lower(name));
        return api().console_remove_command(ctx(), name.c_str());
    }
    /// Runs `line` as if typed in the console ("stats fps", "time_scale 0.5"), later this
    /// frame, after the actors' turns. Unreal: APlayerController::ConsoleCommand.
    void run(const std::string& line) { api().console_run(ctx(), line.c_str()); }

private:
    template <class>
    friend struct detail::Class;

    static std::string lower(std::string name) {
        for (char& c : name) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
        return name;
    }
    /// The engine says the command was typed.
    void call(const char* name, const char* const* words, uint32_t count) {
        auto found = functions_.find(lower(name ? name : ""));
        if (found == functions_.end()) return;
        std::vector<std::string> given;
        given.reserve(count);
        for (uint32_t i = 0; i < count; ++i) given.emplace_back(words[i] ? words[i] : "");
        // A copy: the function may remove or add commands.
        auto function = found->second;
        if (function) function(given);
    }

    std::map<std::string, std::function<void(const std::vector<std::string>&)>> functions_;
};

/// `motion` (on nos::Pawn): what the pawn is told to do this frame, and where
/// it looks. Unreal: APawn's movement input and control rotation.
class MotionGroup : public detail::Group {
public:
    using Group::Group;
    /// Moves this pawn in `direction` this frame, `scale` times as fast (1 is
    /// full speed). Call it every frame it should move; inputs in one frame add
    /// up. Unreal: AddMovementInput.
    void add_input(Vec3 direction, float scale = 1.0f) {
        api().motion_add_input(ctx(), detail::c(direction), scale);
    }
    /// Where this pawn looks: its yaw, then its pitch. Unreal: GetControlRotation.
    Quat control_rotation() const {
        NosQuat q = api().motion_control_rotation(ctx());
        return Quat{q.x, q.y, q.z, q.w};
    }
    /// Turns where it looks right (above 0) or left by `radians`; inputs in one
    /// frame add up. Unreal: AddControllerYawInput (degrees there).
    void add_yaw_input(float radians) { api().motion_add_yaw_input(ctx(), radians); }
    /// Turns it up (above 0) or down, within the player's view pitch limits
    /// (camera.set_view_pitch_limits). Unreal: AddControllerPitchInput.
    void add_pitch_input(float radians) { api().motion_add_pitch_input(ctx(), radians); }
};

/// `nav`: sending a nos::Character to a place or an object (on_move_done says how
/// the move ended), and ways across the level's navigation mesh, built in its
/// Navigation Bounds for a walker of the project's size (project.ron's navigation). Unreal:
/// AAIController's moves, and UNavigationSystemV1.
class NavGroup : public detail::Group {
public:
    using Group::Group;
    /// Goes to `place` until within `within` metres across. A new move replaces
    /// the one under way. With a navigation mesh it follows the shortest path
    /// across it, round what's in the way, and fails if it or the place is off
    /// the mesh or there's no way (while the mesh is still being built it waits,
    /// and ends Blocked if there's no way then); without one it goes straight
    /// there. Failed too if this isn't a character. Unreal: MoveToLocation.
    MoveResult move_to(Vec3 place, float within) {
        return static_cast<MoveResult>(api().nav_move_to(ctx(), detail::c(place), within));
    }
    /// The same toward another object, following it as it moves (its way found
    /// again as it moves on); the move ends Stopped if it's removed, Blocked if
    /// there's no longer a way to it. Unreal: MoveToActor.
    MoveResult move_to_object(Entity goal, float within) {
        return static_cast<MoveResult>(api().nav_move_to_object(ctx(), goal.bits(), within));
    }
    /// Stops the move under way: on_move_done(Stopped) later this frame, unless a
    /// new move was started by then. Unreal: StopMovement.
    void stop() { api().nav_stop(ctx()); }
    /// The shortest way from `from` to `to` across the level's navigation mesh:
    /// where it starts on the mesh, each corner it turns at, and where it ends.
    /// Empty if the level has no mesh (or it's still being built: is_building),
    /// either place is off it (further than 0.5 m across, 2.5 m up or down), or
    /// there's no way. Unreal: FindPathToLocationSynchronously (its PathPoints).
    std::vector<Vec3> find_path(Vec3 from, Vec3 to) {
        std::vector<NosVec3> points(16);
        uint32_t count = 0;
        // With more points than room, none are given: ask again with room for all.
        while ((count = api().nav_find_path(ctx(), detail::c(from), detail::c(to), points.data(),
                                            static_cast<uint32_t>(points.size()))) > points.size()) {
            points.resize(count);
        }
        std::vector<Vec3> path;
        for (uint32_t i = 0; i < count; ++i) path.push_back(detail::cpp(points[i]));
        return path;
    }
    /// The nearest place on the level's navigation mesh to `point`, looking as far
    /// as `extent` from it each way (half a box's size, metres; 0 for 0.5 across
    /// and 2.5 up and down); none if there's none there, or no mesh. Unreal:
    /// ProjectPointToNavigation (its query extent).
    std::optional<Vec3> project_point(Vec3 point, Vec3 extent = {0.0f, 0.0f, 0.0f}) {
        NosVec3 found{0.0f, 0.0f, 0.0f};
        if (!api().nav_project_point(ctx(), detail::c(point), detail::c(extent), &found)) return std::nullopt;
        return detail::cpp(found);
    }
    /// A random place on the level's navigation mesh that can be walked to from
    /// `origin`, at most `radius` metres from it across; none if `origin` is off
    /// the mesh, or there's no mesh. The same places each play. Unreal:
    /// GetRandomReachablePointInRadius.
    std::optional<Vec3> random_point(Vec3 origin, float radius) {
        NosVec3 found{0.0f, 0.0f, 0.0f};
        if (!api().nav_random_point(ctx(), detail::c(origin), radius, &found)) return std::nullopt;
        return detail::cpp(found);
    }
    /// Whether the level has Navigation Bounds whose mesh isn't built yet: it's
    /// built in the background as play starts, once everything is solid, and as
    /// another level opens; moves asked for meanwhile wait for it. Unreal:
    /// IsNavigationBeingBuilt.
    bool is_building() { return api().nav_is_building(ctx()); }
    /// Sets whether the level's navigation mesh is built round `of` (an object or
    /// a component, and all that's on it), as its Affects Navigation setting in
    /// the level does; off for what opens or moves out of the way, as a door.
    /// While playing, a change has the mesh built again in the background (moves
    /// wait for it). False if `of` is gone. Unreal: SetCanEverAffectNavigation.
    bool set_affects_navigation(Entity of, bool on) { return api().nav_set_affects_navigation(ctx(), of.bits(), on); }
    /// Whether its own setting has the mesh built round `of` (what it's on may
    /// still leave it out); false if it's gone. Unreal: CanEverAffectNavigation.
    bool affects_navigation(Entity of) { return api().nav_affects_navigation(ctx(), of.bits()); }
    /// Pauses this character's move under way: it stands where it is (not counted
    /// as blocked) until resume(), or until stop() or a new move ends it. For a door
    /// to open on its way (on_move_reached_link), or anything else to wait for.
    /// False if there's no move under way. Unreal: AAIController::PauseMove.
    bool pause() { return api().nav_pause(ctx()); }
    /// Goes on with the move pause() paused, along the way it had; false if there's
    /// no move under way. Unreal: AAIController::ResumeMove.
    bool resume() { return api().nav_resume(ctx()); }
    /// Whether this character's move is under way: Idle (none), Waiting (for the
    /// level's mesh to be built), Paused or Moving. Unreal: AAIController::GetMoveStatus.
    MoveStatus move_status() { return static_cast<MoveStatus>(api().nav_move_status(ctx())); }
    /// Sets whether `of` is a Navigation Link, as its setting in Properties >
    /// Collision does: moves that come to it tell their class
    /// (on_move_reached_link), as for a door to open. Where it is: the boxes its
    /// meshes fill, as they are at the time. False if `of` is gone. Unreal: a Nav
    /// Link Proxy's smart link, or a nav area on a door.
    bool set_navigation_link(Entity of, bool on) { return api().nav_set_navigation_link(ctx(), of.bits(), on); }
    /// Whether `of` is a Navigation Link; false if it's gone. Unreal:
    /// ANavLinkProxy::IsSmartLinkEnabled.
    bool is_navigation_link(Entity of) { return api().nav_is_navigation_link(ctx(), of.bits()); }
    /// The Navigation Links the way from `from` to `to` goes through for the
    /// project's walker, in the order it comes to them: along find_path's way, or
    /// straight on a level without Navigation Bounds; empty if there's no way, or
    /// the mesh is still being built. Unreal: a path's custom links
    /// (FNavPathPoint::CustomNavLinkId).
    std::vector<Entity> links_on_path(Vec3 from, Vec3 to) {
        std::vector<NosEntity> found(8);
        uint32_t count = 0;
        // With more links than room, none are given: ask again with room for all.
        while ((count = api().nav_links_on_path(ctx(), detail::c(from), detail::c(to), found.data(),
                                                static_cast<uint32_t>(found.size()))) > found.size()) {
            found.resize(count);
        }
        std::vector<Entity> links;
        for (uint32_t i = 0; i < count; ++i) links.push_back(Entity(found[i]));
        return links;
    }
};

/// `movement` (on nos::Character): how it moves. Unreal: UCharacterMovementComponent.
class MovementGroup : public detail::Group {
public:
    using Group::Group;
    /// Walking speed, metres per second. Unreal: MaxWalkSpeed.
    float max_walk_speed() const { return max_walk_speed_of(self()); }
    void set_max_walk_speed(float speed) { set_max_walk_speed_of(self(), speed); }
    /// Another character's; 0 if it isn't one. Unreal: Other->GetCharacterMovement()->MaxWalkSpeed.
    float max_walk_speed_of(Entity of) const { return api().movement_max_walk_speed_of(ctx(), of.bits()); }
    /// False if it isn't a character.
    bool set_max_walk_speed_of(Entity of, float speed) {
        return api().movement_set_max_walk_speed_of(ctx(), of.bits(), speed);
    }
    /// How fast and which way it went in its last movement, m/s: as far as it got
    /// (walking into a wall, only what it slid along it), zero standing still. Its
    /// length is its speed, for an animation's blend by speed. Before collision is
    /// ready and with time stopped (time scale 0) it keeps the last value; held by
    /// a tool or teleported without keeping its velocity, zero. Unreal: GetVelocity.
    Vec3 velocity() const { return velocity_of(self()); }
    /// Another character's; zero if it isn't one. Unreal: Other->GetVelocity().
    Vec3 velocity_of(Entity of) const { return detail::cpp(api().movement_velocity_of(ctx(), of.bits())); }
    /// The floor it stands on, as its last movement found it: the object, where it
    /// touches it, the way the floor faces there, and what it's made of
    /// (Hit::physics_material, Hit::surface: which footstep sound to play);
    /// distance 0. Nothing in the air (jumping, falling) or before it first moved.
    /// Unreal: UCharacterMovementComponent::CurrentFloor (its HitResult).
    std::optional<Hit> floor() const { return floor_of(self()); }
    /// Another character's floor; nothing if it isn't one. Unreal:
    /// Other->GetCharacterMovement()->CurrentFloor.
    std::optional<Hit> floor_of(Entity of) const {
        NosHit out{};
        if (!api().movement_floor_of(ctx(), of.bits(), &out)) return std::nullopt;
        return detail::hit(api(), ctx(), out);
    }
    /// Jumps in this frame's movement, as high as its jump height, if it stands
    /// on something; in the air, nothing. Unreal: ACharacter::Jump.
    void jump() { api().movement_jump(ctx()); }
    /// Takes back a jump asked for this frame and not made yet. Unreal:
    /// ACharacter::StopJumping.
    void stop_jumping() { api().movement_stop_jumping(ctx()); }
    /// Turns to face the way it walks; off, it faces the way it looks
    /// (motion.control_rotation()). Unreal: bOrientRotationToMovement.
    void set_orient_to_movement(bool on) { api().movement_set_orient_to_movement(ctx(), on); }
    bool orient_to_movement() const { return api().movement_orient_to_movement(ctx()); }
};

/// `sight` (on nos::Pawn): what it can see from its eyes. Unreal:
/// AController::LineOfSightTo.
class SightGroup : public detail::Group {
public:
    using Group::Group;
    /// Nothing solid between this pawn's eyes and `target`: its eyes, or else its
    /// middle. Leaves out the two of them; doesn't look at which way it faces.
    /// False if it's gone. Unreal: LineOfSightTo(Other).
    bool has_line_to(Entity target) const { return api().sight_has_line_to(ctx(), target.bits()); }
    /// The same from another place, such as a camera. Unreal: LineOfSightTo(Other, ViewPoint).
    bool has_line_from(Vec3 from, Entity target) const {
        return api().sight_has_line_from(ctx(), detail::c(from), target.bits());
    }
};

/// `hearing`: noises made with a place and a loudness, and the objects that hear
/// them (on_noise_heard). Not sounds: play one too for the player to hear it.
/// Unreal: AActor::MakeNoise, a UPawnSensingComponent's hearing.
class HearingGroup : public detail::Group {
public:
    using Group::Group;
    /// Makes a noise at `at`, made by this actor, for the objects that listen
    /// (set_range): heard within a listener's range times `loudness` (1 as far as
    /// its range, 2 twice as far; 0 or less, by none) and, if `max_range` is more
    /// than 0, no further than that from `at`. `tag` says what kind of noise it is
    /// ("steps"); may be empty. Told after this frame's movement, waiting while
    /// the game is paused. Unreal: AActor::MakeNoise.
    void emit(Vec3 at, float loudness = 1.0f, float max_range = 0.0f, const std::string& tag = "") {
        emit_by(self(), at, loudness, max_range, tag);
    }
    /// The same, made by another object (`maker`, who listeners are told made it,
    /// and who doesn't hear it itself). Unreal: UAISense_Hearing::ReportNoiseEvent
    /// with its Instigator.
    void emit_by(Entity maker, Vec3 at, float loudness = 1.0f, float max_range = 0.0f, const std::string& tag = "") {
        api().hearing_emit(ctx(), maker.bits(), detail::c(at), loudness, max_range, tag.c_str());
    }
    /// Has `of` (an object, or a component with a class) listen: it hears a noise
    /// of loudness 1 within `range` metres with nothing solid between, and its class
    /// is told (on_noise_heard); 0 or less and it hears nothing. Until play stops.
    /// False if `of` is gone. Unreal: a UPawnSensingComponent's LOSHearingThreshold,
    /// AI Perception's hearing range.
    bool set_range(Entity of, float range) { return api().hearing_set_range(ctx(), of.bits(), range); }
    /// How far `of` hears a noise of loudness 1, in metres; 0 if it doesn't listen
    /// or is gone.
    float range(Entity of) const { return api().hearing_range(ctx(), of.bits()); }
    /// How much of its range `of` still hears with something solid between (a
    /// wall, a closed door), 0 to 1: 0 nothing through walls, 1 (as it starts)
    /// walls make no difference. Until play stops. False if it's gone. Unreal:
    /// HearingThreshold against LOSHearingThreshold.
    bool set_through_walls(Entity of, float amount) {
        return api().hearing_set_through_walls(ctx(), of.bits(), amount);
    }
    /// That share, 0 to 1; 1 if it was never set or `of` is gone.
    float through_walls(Entity of) const { return api().hearing_through_walls(ctx(), of.bits()); }
};

/// `perception`: what this actor's object sees and hears (Properties > Perception, or
/// set here until play stops), told in on_perception_changed. Sight sees pawns from
/// its eyes the way it faces; hearing is the `hearing` group's, with each noise heard
/// sensed and its maker lost after a while without one. Unreal: UAIPerceptionComponent.
class PerceptionGroup : public detail::Group {
public:
    using Group::Group;
    /// What it senses now by `sense`, in the order it first sensed them. Unreal:
    /// GetCurrentlyPerceivedActors.
    std::vector<Entity> perceived(Sense sense) const {
        return detail::entities([&](NosEntity* out, uint32_t max) {
            return api().perception_perceived(ctx(), static_cast<uint32_t>(sense), out, max);
        });
    }
    /// What it last knew of `what` by `sense`: sensed now or lost, where, how long
    /// ago; none if it never sensed it (or forgot). Unreal: GetActorsPerception.
    std::optional<Stimulus> stimulus_of(Entity what, Sense sense) const {
        NosStimulus known{};
        std::string tag(32, '\0');
        uint32_t size = static_cast<uint32_t>(tag.size());
        uint32_t told = api().perception_stimulus_of(ctx(), what.bits(), static_cast<uint32_t>(sense), &known, tag.data(), size);
        if (told == 0) return std::nullopt;
        if (told > size) {
            tag.assign(told, '\0');
            api().perception_stimulus_of(ctx(), what.bits(), static_cast<uint32_t>(sense), &known, tag.data(), told);
        }
        tag.resize(told - 1);
        return Stimulus{Entity(known.what), static_cast<Sense>(known.sense), known.sensed, detail::cpp(known.at),
                        known.strength, known.age, tag};
    }
    /// Turns one of its senses on or off, until play stops. Off, it forgets what it
    /// sensed by it without being told; hearing turned on listens with the range it
    /// had (set_hearing). False if it's gone. Unreal: SetSenseEnabled.
    bool set_sense_enabled(Sense sense, bool on) {
        return api().perception_set_sense_enabled(ctx(), static_cast<uint32_t>(sense), on);
    }
    /// Whether one of its senses is on. Unreal: IsSenseEnabled.
    bool is_sense_enabled(Sense sense) const { return api().perception_is_sense_enabled(ctx(), static_cast<uint32_t>(sense)); }
    /// Sets how it sees (out of range brought in), until play stops. False if it's
    /// gone. Unreal: ConfigureSense with a UAISenseConfig_Sight.
    bool set_sight(const SightSense& sight) {
        NosSightSense c{sight.distance, sight.lose_distance, sight.angle, sight.line_of_sight, sight.needs_light, sight.dark_distance};
        return api().perception_set_sight(ctx(), c);
    }
    /// How it sees (Properties > Perception > Sight, or the defaults).
    SightSense sight() const {
        NosSightSense c = api().perception_sight(ctx());
        return SightSense{c.distance, c.lose_distance, c.angle, c.line_of_sight, c.needs_light, c.dark_distance};
    }
    /// Sets how it hears, until play stops: range and share through walls go into its
    /// hearing while the sense is on. False if it's gone. Unreal: ConfigureSense with
    /// a UAISenseConfig_Hearing.
    bool set_hearing(const HearingSense& hearing) {
        return api().perception_set_hearing(ctx(), NosHearingSense{hearing.range, hearing.through_walls, hearing.remember_for});
    }
    /// How it hears (hearing.range says the same range while the sense is on).
    HearingSense hearing() const {
        NosHearingSense c = api().perception_hearing(ctx());
        return HearingSense{c.range, c.through_walls, c.remember_for};
    }
    /// Forgets all it sensed, without being told: what it still sees is seen (and
    /// told) again next time it looks. Unreal: ForgetAll.
    void forget_all() { api().perception_forget_all(ctx()); }
};

/// `rendering`: whether objects are shown, were drawn lately and cast shadows.
/// Unreal: AActor's rendering functions, a primitive component's shadow settings.
class RenderingGroup : public detail::Group {
public:
    using Group::Group;
    /// Shows or hides an object, until play stops (Hidden in game in its
    /// Properties). Hidden, it isn't drawn in any view and stops no light lit per
    /// pixel; if it's a light it gives none, and a panel can't be pressed. All else
    /// goes on: it's solid, rays hit it, physics moves it, its class runs, its
    /// sounds play, and what's baked (per vertex, and per pixel in lightmaps) stays
    /// until the next bake: its shadow, and the light a Baked lamp left on the walls.
    /// What's attached to it is shown or hidden with it, unless `with_attached` is
    /// false: then it stays as it is. False if it's gone. Unreal:
    /// SetActorHiddenInGame, and SetHiddenInGame with bPropagateToChildren.
    bool set_visible(Entity of, bool visible, bool with_attached = true) {
        return api().rendering_set_visible(ctx(), of.bits(), visible, with_attached);
    }
    /// Not hidden by set_visible or Hidden in game; false if it's gone. Not whether
    /// anyone sees it: that's was_drawn_of. A light that's switched off is
    /// light.is_visible. Unreal: IsHidden, the other way round.
    bool is_visible(Entity of) const { return api().rendering_is_visible(ctx(), of.bits()); }
    /// A 3D camera (the player's view, a security camera on screen) drew this
    /// actor in the last `within` seconds. In the view is enough: behind a wall
    /// still counts, so ask sight.has_line_to too. Unreal: WasRecentlyRendered(Tolerance).
    bool was_drawn(float within = 0.2f) const { return was_drawn_of(self(), within); }
    /// The same for another object; false if it's gone. Unreal: Other->WasRecentlyRendered.
    bool was_drawn_of(Entity of, float within = 0.2f) const {
        return api().rendering_was_drawn_of(ctx(), of.bits(), within);
    }
    /// Whether an object stops lights' light, leaving a shadow: its meshes and
    /// what's attached to it, until play stops (every object does but the
    /// Player's stand-in body unless set; Properties > Blocks light). Off for
    /// a player model with the view inside it. Lit per vertex a static
    /// object's shadows change with the next bake. False if it's gone.
    /// Unreal: UPrimitiveComponent::SetCastShadow.
    bool set_cast_shadows(Entity of, bool on) { return api().rendering_set_cast_shadows(ctx(), of.bits(), on); }
    /// False if it's gone. Unreal: UPrimitiveComponent::CastShadow.
    bool casts_shadows(Entity of) const { return api().rendering_casts_shadows(ctx(), of.bits()); }
    /// The Light groups an object is in, 1, 2 and 3, with all its parts, until
    /// play stops (Properties > Light groups): only lights that share one with it
    /// light it (light.set_groups), in both lighting methods. In none only the
    /// level's sun and the light from all around do, and lit per vertex the light
    /// that surfaces near it give back, whatever lit them. Every object and light
    /// is in group 1 alone until set. What's attached to it has its own. It still stops
    /// the light of the others, leaving a shadow (set_cast_shadows). Lit per
    /// vertex, a static object's light changes with the next bake. False if it's
    /// gone. Unreal: UPrimitiveComponent::SetLightingChannels.
    bool set_light_groups(Entity of, bool one, bool two, bool three) {
        return api().rendering_set_light_groups(ctx(), of.bits(), one, two, three);
    }
    /// Whether it's in this Light group, 1 to 3 (false for any other number), or
    /// the object it's a part of is; only in 1 unless set; false if it's gone.
    /// Unreal: LightingChannels.
    bool in_light_group(Entity of, int32_t group) const { return api().rendering_in_light_group(ctx(), of.bits(), group); }
    /// Shows the material file `material` (a path in assets/, .material.ron) in a slot
    /// of an object, in place of what the slot had, until play stops or it's set again.
    /// `slot` is the name of a material its model has from Blender, or "Material" for a
    /// shape's one (material_slots); "" for every slot it has. `material` "" gives the
    /// slot its own back. Its Material settings in Properties change the file's as they
    /// did its own; lit per vertex, a static object's baked light follows with the next
    /// bake. A part stands for its object. False if it's gone, or `material` isn't a
    /// material's file (said in the log). With "" for every slot before its model is
    /// there (play's first frames), it's put in each slot as the model comes, and
    /// material_of says it meanwhile. Unreal: UPrimitiveComponent::SetMaterialByName.
    bool set_material(Entity of, const std::string& slot, const std::string& material) {
        return api().rendering_set_material(ctx(), of.bits(), slot.c_str(), material.c_str());
    }
    /// The material file shown in a slot, "" where it shows its own (Blender's, or the
    /// shape's settings) or it's gone.
    /// Unreal: UPrimitiveComponent::GetMaterialByName.
    std::string material_of(Entity of, const std::string& slot) const {
        std::string material(64, '\0');
        uint32_t length = api().rendering_material_of(ctx(), of.bits(), slot.c_str(), material.data(), static_cast<uint32_t>(material.size()));
        if (length >= material.size()) {
            material.assign(length + 1, '\0');
            api().rendering_material_of(ctx(), of.bits(), slot.c_str(), material.data(), static_cast<uint32_t>(material.size()));
        }
        material.resize(length);
        return material;
    }
    /// The slots of an object's model: the names of the materials its parts have from
    /// Blender, each once, in the order of its parts; "Material" for a shape's one.
    /// None until its model is there. Unreal: UPrimitiveComponent::GetMaterialSlotNames.
    std::vector<std::string> material_slots(Entity of) const {
        std::vector<std::string> slots;
        for (uint32_t i = 0;; ++i) {
            std::string slot(32, '\0');
            uint32_t length = api().rendering_material_slot_at(ctx(), of.bits(), i, slot.data(), static_cast<uint32_t>(slot.size()));
            if (length == 0) break;
            if (length >= slot.size()) {
                slot.assign(length + 1, '\0');
                api().rendering_material_slot_at(ctx(), of.bits(), i, slot.data(), static_cast<uint32_t>(slot.size()));
            }
            slot.resize(length);
            slots.push_back(slot);
        }
        return slots;
    }
    /// Sets the number parameter `name` (a Glow, Roughness or Metal its material names)
    /// of the material file a slot of an object shows, for that object alone: it's given
    /// its own copy of the material, the other objects showing the file untouched, until
    /// play stops or the slot is given another material. `slot` as in set_material, ""
    /// for every slot whose material has the parameter. A Glow of 0 is no glow. False if
    /// it's gone, the slot shows its own material (that has no parameters), or its
    /// material has no parameter of that name for a number; a file still being read
    /// takes it as it comes. Unreal: UMaterialInstanceDynamic::SetScalarParameterValue.
    bool set_material_number(Entity of, const std::string& slot, const std::string& name, float value) {
        return api().rendering_set_material_number(ctx(), of.bits(), slot.c_str(), name.c_str(), value);
    }
    /// The number parameter `name` as it is for that object (its own value, else its
    /// material's); 0 if it hasn't one, or its file isn't read yet. `slot` "" for the
    /// first slot whose material has it. Unreal: GetScalarParameterValue.
    float material_number(Entity of, const std::string& slot, const std::string& name) const {
        return api().rendering_material_number(ctx(), of.bits(), slot.c_str(), name.c_str());
    }
    /// Sets the colour parameter `name` as set_material_number does: a Colour (with how
    /// solid it is), or a Tiling or Moves its r and g. Unreal: SetVectorParameterValue.
    bool set_material_colour(Entity of, const std::string& slot, const std::string& name, Colour colour) {
        NosColour c{colour.r, colour.g, colour.b, colour.a};
        return api().rendering_set_material_colour(ctx(), of.bits(), slot.c_str(), name.c_str(), c);
    }
    /// The colour parameter `name` as material_number gives a number (a pair's two
    /// numbers in r and g); all 0 if it hasn't one. Unreal: GetVectorParameterValue.
    Colour material_colour(Entity of, const std::string& slot, const std::string& name) const {
        NosColour c = api().rendering_material_colour(ctx(), of.bits(), slot.c_str(), name.c_str());
        return {c.r, c.g, c.b, c.a};
    }
    /// Sets the texture parameter `name` as set_material_number does: an image in
    /// assets/, "" for none. Unreal: SetTextureParameterValue.
    bool set_material_texture(Entity of, const std::string& slot, const std::string& name, const std::string& texture) {
        return api().rendering_set_material_texture(ctx(), of.bits(), slot.c_str(), name.c_str(), texture.c_str());
    }
    /// The texture parameter `name` as material_number gives a number: its image's path,
    /// "" for none or if it hasn't one. Unreal: GetTextureParameterValue.
    std::string material_texture(Entity of, const std::string& slot, const std::string& name) const {
        std::string texture(64, '\0');
        uint32_t length = api().rendering_material_texture(ctx(), of.bits(), slot.c_str(), name.c_str(), texture.data(), static_cast<uint32_t>(texture.size()));
        if (length >= texture.size()) {
            texture.assign(length + 1, '\0');
            api().rendering_material_texture(ctx(), of.bits(), slot.c_str(), name.c_str(), texture.data(), static_cast<uint32_t>(texture.size()));
        }
        texture.resize(length);
        return texture;
    }
};

/// `timers`: this actor's functions called later, once or again and again:
/// `timers.after(2.0f, [this] { close(); })`. They only call while the actor is
/// there: removed or play stopped, its timers are gone. Unreal: FTimerManager
/// (GetWorldTimerManager()).
class TimersGroup : public detail::Group {
public:
    using Group::Group;
    /// Calls `function` once, `seconds` from now (0 or less: next frame). Gives
    /// its handle, for cancel. Unreal: SetTimer.
    TimerHandle after(float seconds, std::function<void()> function) {
        return keep(api().timers_after(ctx(), seconds), std::move(function));
    }
    /// Calls `function` every `seconds`, the first time `seconds` from now,
    /// until cancelled; at most once a frame. None for 0 seconds or less.
    /// Unreal: SetTimer with bLoop.
    TimerHandle every(float seconds, std::function<void()> function) {
        return keep(api().timers_every(ctx(), seconds), std::move(function));
    }
    /// It won't be called (again). Nothing if it ran out already. Unreal: ClearTimer.
    void cancel(TimerHandle timer) {
        functions_.erase(timer.bits());
        api().timers_cancel(ctx(), timer.bits());
    }
    /// It will still be called: false once a one-off timer was called (also
    /// while it runs) or any was cancelled. Unreal: IsTimerActive.
    bool is_active(TimerHandle timer) const { return api().timers_is_active(ctx(), timer.bits()); }
    /// Seconds until it's called next; nothing if it isn't active. Unreal: GetTimerRemaining.
    std::optional<float> remaining(TimerHandle timer) const {
        float left = api().timers_remaining(ctx(), timer.bits());
        if (left < 0) return std::nullopt;
        return left;
    }

private:
    template <class>
    friend struct detail::Class;

    TimerHandle keep(uint64_t bits, std::function<void()> function) {
        if (bits != 0 && function) functions_[bits] = std::move(function);
        return TimerHandle(bits);
    }
    /// The engine says the timer ran out.
    void call(uint64_t bits) {
        auto found = functions_.find(bits);
        if (found == functions_.end()) return;
        // A copy: the function may cancel or set timers while it runs.
        std::function<void()> function = found->second;
        if (!api().timers_is_active(ctx(), bits)) functions_.erase(found);
        function();
    }

    std::map<uint64_t, std::function<void()>> functions_;
};

/// `routines`: this actor's steps run one after another with waits between
/// them: `routines.start(nos::Routine().wait(2.0f).then([this] { close(); }))`.
/// Removed or play stopped, its routines are gone. Unreal: latent actions
/// (FLatentActionManager); Unity: coroutines.
class RoutinesGroup : public detail::Group {
public:
    using Group::Group;
    /// Starts `routine`: its steps up to the first wait run in this actor's
    /// turn, after its timers and before its on_tick: the same frame if it's
    /// started from on_begin, on_event or a timer, the next frame if from
    /// on_tick or a step of a routine. Gives its handle, for cancel; none if it has no steps. Unreal:
    /// calling a latent function (Delay); Unity: StartCoroutine.
    RoutineHandle start(Routine routine) {
        // Forget those that ended.
        for (auto it = functions_.begin(); it != functions_.end();) {
            it = api().routines_is_active(ctx(), it->first) ? std::next(it) : functions_.erase(it);
        }
        std::vector<NosRoutineStep> steps;
        steps.reserve(routine.steps_.size());
        for (const auto& step : routine.steps_) steps.push_back({step.kind, step.seconds, step.event.c_str()});
        uint64_t bits = api().routines_start(ctx(), steps.data(), static_cast<uint32_t>(steps.size()));
        if (bits != 0) {
            std::vector<std::function<bool()>> functions;
            for (auto& step : routine.steps_) functions.push_back(std::move(step.function));
            functions_[bits] = std::move(functions);
        }
        return RoutineHandle(bits);
    }
    /// None of its steps run any more. Nothing if it's done. Unity: StopCoroutine.
    void cancel(RoutineHandle routine) {
        functions_.erase(routine.bits());
        api().routines_cancel(ctx(), routine.bits());
    }
    /// Stops every routine of this actor. Unreal: RemoveActionsForObject;
    /// Unity: StopAllCoroutines.
    void cancel_all() {
        functions_.clear();
        api().routines_cancel_all(ctx());
    }
    /// It still runs: false once its last step is done (true while that step
    /// runs) or it was cancelled. Unreal: FindExistingAction.
    bool is_active(RoutineHandle routine) const { return api().routines_is_active(ctx(), routine.bits()); }

private:
    template <class>
    friend struct detail::Class;

    /// The engine says the routine is at step `index` (a call or a
    /// wait_until): true to go on.
    bool step(uint64_t bits, uint32_t index) {
        auto found = functions_.find(bits);
        if (found == functions_.end() || index >= found->second.size()) return true;
        // A copy: the step may cancel or start routines while it runs.
        std::function<bool()> function = found->second[index];
        bool done = !function || function();
        // Its last step done: forgotten (one ending with a wait is, at the next start).
        auto again = functions_.find(bits);
        if (done && again != functions_.end() && index + 1 == again->second.size()) functions_.erase(again);
        return done;
    }

    std::map<uint64_t, std::vector<std::function<bool()>>> functions_;
};

/// `settings`: the player's settings, kept in their own files: the screen's over
/// the project's defaults, the sound volumes, and the game's own values for the
/// player (a mouse speed). The screen's and the volumes' setters choose; apply()
/// uses what's chosen and saves it (the values too). The getters give what's
/// chosen. Unreal: UGameUserSettings and a game's config properties on it.
class SettingsGroup : public detail::Group {
public:
    using Group::Group;
    /// Pixels: a window's inside, or the monitor's mode in full screen
    /// (borderless uses the monitor's own). Unreal: SetScreenResolution.
    void set_screen_resolution(UVec2 size) { api().settings_set_screen_resolution(ctx(), {size.x, size.y}); }
    /// Unreal: GetScreenResolution.
    UVec2 screen_resolution() const { return cpp(api().settings_screen_resolution(ctx())); }
    /// The main monitor's own size; 0 x 0 without a screen. Unreal: GetDesktopResolution.
    UVec2 desktop_resolution() const { return cpp(api().settings_desktop_resolution(ctx())); }
    /// Sizes the main monitor can be switched to, smallest first. Unreal:
    /// GetSupportedFullscreenResolutions.
    std::vector<UVec2> supported_resolutions() const {
        std::vector<NosUVec2> found(api().settings_supported_resolutions(ctx(), nullptr, 0));
        found.resize(api().settings_supported_resolutions(ctx(), found.data(), static_cast<uint32_t>(found.size())));
        std::vector<UVec2> sizes;
        for (NosUVec2 size : found) sizes.push_back(cpp(size));
        return sizes;
    }
    /// Unreal: SetFullscreenMode.
    void set_window_mode(WindowMode mode) { api().settings_set_window_mode(ctx(), static_cast<uint32_t>(mode)); }
    /// Unreal: GetFullscreenMode.
    WindowMode window_mode() const { return static_cast<WindowMode>(api().settings_window_mode(ctx())); }
    /// Frames a second at most; 0 for no limit. Unreal: SetFrameRateLimit.
    void set_frame_rate_limit(float fps) { api().settings_set_frame_rate_limit(ctx(), fps); }
    float frame_rate_limit() const { return api().settings_frame_rate_limit(ctx()); }
    /// Wait for the screen between frames. Unreal: SetVSyncEnabled.
    void set_vsync_enabled(bool on) { api().settings_set_vsync_enabled(ctx(), on); }
    bool vsync_enabled() const { return api().settings_vsync_enabled(ctx()); }
    /// The 3D picture's share of the screen's size, 0.1 to 1: less gives big
    /// sharp pixels. Unreal: SetResolutionScaleNormalized.
    void set_render_scale(float scale) { api().settings_set_render_scale(ctx(), scale); }
    float render_scale() const { return api().settings_render_scale(ctx()); }
    /// Lit per pixel, whether light brighter than the screen can show is fitted
    /// in (with the levels' exposure and tone curve) or cut off. Unreal: the
    /// Tonemapper show flag.
    void set_tone_mapping_enabled(bool on) { api().settings_set_tone_mapping_enabled(ctx(), on); }
    bool tone_mapping_enabled() const { return api().settings_tone_mapping_enabled(ctx()); }
    /// Lit per pixel, how the glow around bright things is drawn, or Off.
    /// Unreal: SetPostProcessingQuality.
    void set_bloom_quality(EffectQuality quality) { api().settings_set_bloom_quality(ctx(), static_cast<uint32_t>(quality)); }
    /// Unreal: GetPostProcessingQuality.
    EffectQuality bloom_quality() const { return static_cast<EffectQuality>(api().settings_bloom_quality(ctx())); }
    /// Lit per pixel, how the darkening of corners and of places where things
    /// touch (ambient occlusion) is drawn, or Off. Unreal:
    /// SetPostProcessingQuality (r.AmbientOcclusionLevels).
    void set_ambient_occlusion_quality(EffectQuality quality) {
        api().settings_set_ambient_occlusion_quality(ctx(), static_cast<uint32_t>(quality));
    }
    /// Unreal: GetPostProcessingQuality.
    EffectQuality ambient_occlusion_quality() const {
        return static_cast<EffectQuality>(api().settings_ambient_occlusion_quality(ctx()));
    }
    /// Lit per pixel, how finely volumetric fog (air that light shows up in) is
    /// worked out, or Off; only levels that have some show it. Unreal:
    /// SetShadowQuality (its group has r.VolumetricFog).
    void set_volumetric_fog_quality(EffectQuality quality) {
        api().settings_set_volumetric_fog_quality(ctx(), static_cast<uint32_t>(quality));
    }
    /// Unreal: GetShadowQuality.
    EffectQuality volumetric_fog_quality() const {
        return static_cast<EffectQuality>(api().settings_volumetric_fog_quality(ctx()));
    }
    /// How finely materials are drawn, in either lighting method: what their By
    /// Quality blocks choose by, so Low can leave out what costs (a reflection).
    /// Unreal: SetShadingQuality (r.MaterialQualityLevel).
    void set_material_quality(MaterialQuality quality) {
        api().settings_set_material_quality(ctx(), static_cast<uint32_t>(quality));
    }
    /// Unreal: GetShadingQuality.
    MaterialQuality material_quality() const {
        return static_cast<MaterialQuality>(api().settings_material_quality(ctx()));
    }
    /// Uses what's chosen and saves it. Unreal: ApplySettings.
    void apply() { api().settings_apply(ctx()); }
    /// Saves what's chosen without using it; false if it couldn't be written.
    /// Unreal: SaveSettings.
    bool save() { return api().settings_save(ctx()); }
    /// Chooses the project's screen settings and full volumes again (then
    /// apply); the game's values stay. Unreal: SetToDefaults.
    void reset_to_defaults() { api().settings_reset_to_defaults(ctx()); }

    /// The volume of every sound, 0 to 1: heard once applied, saved for the
    /// player. Unreal: a game's overall volume (Lyra: SetOverallVolume); Unity:
    /// AudioListener.volume.
    void set_master_volume(float volume) { api().settings_set_master_volume(ctx(), volume); }
    /// 1 unless chosen.
    float master_volume() const { return api().settings_master_volume(ctx()); }
    /// The volume of a sound group by its name in Project Settings > Sound
    /// (empty: the Default Group), 0 to 1, on top of its own and of
    /// sound.set_group_volume: heard once applied, saved for the player.
    /// Unreal: a volume setting pushed to a Sound Class
    /// (SetSoundMixClassOverride); Unity: AudioMixer.SetFloat.
    void set_sound_group_volume(const std::string& group, float volume) {
        api().settings_set_sound_group_volume(ctx(), group.c_str(), volume);
    }
    /// 1 unless chosen.
    float sound_group_volume(const std::string& group) const {
        return api().settings_sound_group_volume(ctx(), group.c_str());
    }

    /// A number of the game's kept for the player by a name of its own
    /// ("mouse_speed"; capitals count, an empty one is none), apart from saved
    /// games; kept for later runs once saved (save() or apply()). What isn't a
    /// number (NaN, infinite) is left out. Unreal: a config property of a
    /// UGameUserSettings subclass, then SaveConfig; Unity: PlayerPrefs.SetFloat.
    void set_number(const std::string& name, float value) { api().settings_set_number(ctx(), name.c_str(), value); }
    /// The number kept, or `fallback` if none is. Unity: PlayerPrefs.GetFloat.
    float number(const std::string& name, float fallback = 0.0f) const {
        return api().settings_number(ctx(), name.c_str(), fallback);
    }
    /// A flag of the game's kept for the player ("invert_mouse"), as a number is.
    void set_flag(const std::string& name, bool on = true) { api().settings_set_flag(ctx(), name.c_str(), on); }
    /// The flag kept, or `fallback` if none is.
    bool flag(const std::string& name, bool fallback = false) const {
        return api().settings_flag(ctx(), name.c_str(), fallback);
    }
    /// A text of the game's kept for the player (a language), as a number is;
    /// "" is kept as empty. Unity: PlayerPrefs.SetString.
    void set_text(const std::string& name, const std::string& value) {
        api().settings_set_text(ctx(), name.c_str(), value.c_str());
    }
    /// The text kept, or `fallback` if none is. Unity: PlayerPrefs.GetString.
    std::string text(const std::string& name, const std::string& fallback = "") const {
        return detail::text([&](char* out, uint32_t size) {
            return api().settings_text(ctx(), name.c_str(), fallback.c_str(), out, size);
        });
    }

private:
    static UVec2 cpp(NosUVec2 v) { return {v.x, v.y}; }
};

/// `game`: the game's own flags, counts, numbers and texts by name ("tape taken"), kept across
/// levels until play stops, saved with `saves`. A flag is off and a count 0
/// unless set; capitals count; an empty name is none. Unreal: a UGameInstance's
/// variables, Gameplay Tags for flags.
class GameGroup : public detail::Group {
public:
    using Group::Group;
    /// Unreal: FGameplayTagContainer::AddTag / RemoveTag.
    void set_flag(const std::string& name, bool on = true) { api().game_set_flag(ctx(), name.c_str(), on); }
    /// Unreal: FGameplayTagContainer::HasTagExact.
    bool flag(const std::string& name) const { return api().game_flag(ctx(), name.c_str()); }
    /// Unreal: an int32 of the UGameInstance.
    void set_count(const std::string& name, int value) { api().game_set_count(ctx(), name.c_str(), value); }
    int count(const std::string& name) const { return api().game_count(ctx(), name.c_str()); }
    /// Adds `amount` (less than 0 takes away), kept within an int; gives the count now.
    int add_to_count(const std::string& name, int amount = 1) { return api().game_add_to_count(ctx(), name.c_str(), amount); }
    /// Any number (where the player stood); 0 unless set; what isn't a number
    /// (NaN, infinite) is left out. Unreal: a float of the UGameInstance; Unity:
    /// PlayerPrefs.SetFloat.
    void set_number(const std::string& name, float value) { api().game_set_number(ctx(), name.c_str(), value); }
    float number(const std::string& name) const { return api().game_number(ctx(), name.c_str()); }
    /// A text (the level the player is in, what they carry); "" unless set, ""
    /// takes it away. Unreal: an FString of the UGameInstance; Unity:
    /// PlayerPrefs.SetString.
    void set_text(const std::string& name, const std::string& value) { api().game_set_text(ctx(), name.c_str(), value.c_str()); }
    std::string text(const std::string& name) const {
        return detail::text([&](char* out, uint32_t size) { return api().game_text(ctx(), name.c_str(), out, size); });
    }
    /// Every flag off, every count and number 0, every text "", as play starts: a new game.
    void clear() { api().game_clear(ctx()); }
};

/// `saves`: the game's values (`game`: flags, counts, numbers, texts) saved in a
/// slot, a file of the player's save folder (in the editor's Play a folder of its
/// own), and read back. A slot's name is 1 to 64 English letters, digits, spaces, _
/// and -. Unreal: UGameplayStatics' save game functions.
class SavesGroup : public detail::Group {
public:
    using Group::Group;
    /// Written whole or not at all, over what the slot held; false if it couldn't
    /// be (the log says why). Unreal: SaveGameToSlot.
    bool save(const std::string& slot) { return api().saves_save(ctx(), slot.c_str()); }
    /// The slot's in place of the game's now; false (and they stay) if there's no
    /// such save or it can't be read. Unreal: LoadGameFromSlot.
    bool load(const std::string& slot) { return api().saves_load(ctx(), slot.c_str()); }
    /// Unreal: DoesSaveGameExist.
    bool exists(const std::string& slot) const { return api().saves_exists(ctx(), slot.c_str()); }
    /// True if there was a save and it's gone. Unreal: DeleteGameInSlot.
    bool remove(const std::string& slot) { return api().saves_remove(ctx(), slot.c_str()); }
};

/// `animation`: a model's animation states (a .states.ron file of assets/, a
/// class's field), the values that choose between them and the state it's in.
/// `model` is the model (an object or a model component), or an object whose first
/// model component it is: `self` for a character's body. Unreal: the UAnimInstance
/// of a USkeletalMeshComponent (an Animation Blueprint's state machine and variables).
class AnimationGroup : public detail::Group {
public:
    using Group::Group;
    /// Plays the file's animation states on the model in place of its clip, from
    /// their start, until play stops; "" takes them off. False (and said in the log)
    /// if there's no animated model, or the file can't be read or has no states.
    /// Unreal: USkeletalMeshComponent::SetAnimInstanceClass.
    bool set_states(Entity model, const std::string& file) {
        return api().animation_set_states(ctx(), model.bits(), file.c_str());
    }
    /// The file of the states it plays; empty for none. Unreal: GetAnimClass.
    std::string states(Entity model) const {
        return read([&](char* out, uint32_t size) { return api().animation_states(ctx(), model.bits(), out, size); });
    }
    /// The state it's in; empty if it plays none. Unreal: UAnimInstance::GetCurrentStateName.
    std::string state(Entity model) const {
        return read([&](char* out, uint32_t size) { return api().animation_state(ctx(), model.bits(), out, size); });
    }
    /// Seconds since it came into that state; 0 if it plays none. Unreal:
    /// GetInstanceCurrentStateElapsedTime.
    float time_in_state(Entity model) const { return api().animation_time_in_state(ctx(), model.bits()); }
    /// Sets a number of its values (a flag's on for any but 0), counted from this
    /// frame's transitions; nothing if it has none of that name (said once). Unreal:
    /// setting a float variable of the anim instance.
    void set_number(Entity model, const std::string& name, float value) {
        api().animation_set_number(ctx(), model.bits(), name.c_str(), value);
    }
    /// One of its values (a flag 1 when on); 0 if there's none.
    float number(Entity model, const std::string& name) const {
        return api().animation_number(ctx(), model.bits(), name.c_str());
    }
    /// Turns a flag of its values on or off. Unreal: setting a bool variable.
    void set_flag(Entity model, const std::string& name, bool on = true) {
        api().animation_set_flag(ctx(), model.bits(), name.c_str(), on);
    }
    /// Whether a flag of its values is on; off if there's none.
    bool flag(Entity model, const std::string& name) const {
        return api().animation_flag(ctx(), model.bits(), name.c_str());
    }

private:
    template <class F>
    static std::string read(F&& ask) {
        std::string words(32, '\0');
        uint32_t length = ask(words.data(), static_cast<uint32_t>(words.size()));
        if (length >= words.size()) {
            words.assign(length + 1, '\0');
            ask(words.data(), static_cast<uint32_t>(words.size()));
        }
        words.resize(length);
        return words;
    }
};

/// `sequences`: sequences (cutscenes, files of assets/ made on the Timeline) played
/// from code: camera cuts, object moves, clips, sounds (voice lines with their
/// subtitles), subtitle lines and events, each at its time, with the game's time.
/// The actor that plays one gets on_sequence_finished as it ends. Unreal:
/// ULevelSequencePlayer.
class SequencesGroup : public detail::Group {
public:
    using Group::Group;
    /// Plays the sequence of `file` (best a field of the class) from its start, from
    /// this frame; gives its player, for the others. None (and said in the log) if
    /// the file can't be read. Unreal: CreateLevelSequencePlayer, then Play.
    Entity play(const std::string& file) { return Entity(api().sequences_play(ctx(), file.c_str())); }
    /// Holds it where it is until resume; the sounds it started play on. Unreal: Pause.
    void pause(Entity player) { api().sequences_pause(ctx(), player.bits()); }
    /// Has a paused one go on. Unreal: Play on a paused one.
    void resume(Entity player) { api().sequences_resume(ctx(), player.bits()); }
    /// Ends it where it got to: its sounds stop, the view is the player's own again
    /// at once if it cut to a camera; not told as finished. Unreal: Stop.
    void stop(Entity player) { api().sequences_stop(ctx(), player.bits()); }
    /// Skips the rest (a cutscene the player skips): moves and clips put as at its
    /// end at once, its sounds and their lines stopped, the view the player's own,
    /// and on_sequence_finished told in this frame's sequence step. What it skips
    /// over isn't done. Unreal: GoToEndAndStop.
    void skip_to_end(Entity player) { api().sequences_skip_to_end(ctx(), player.bits()); }
    /// Jumps to `seconds` from its start: moves, the camera cut and clips as there;
    /// its sounds playing stop, what it jumps over isn't done. Unreal:
    /// SetPlaybackPosition with Jump.
    void set_time(Entity player, float seconds) { api().sequences_set_time(ctx(), player.bits(), seconds); }
    /// Seconds from its start to where it is; 0 once it ended. Unreal: GetCurrentTime.
    float time(Entity player) const { return api().sequences_time(ctx(), player.bits()); }
    /// How long it is; 0 once it ended. Unreal: GetDuration.
    float length(Entity player) const { return api().sequences_length(ctx(), player.bits()); }
    /// Started, not ended, not paused. Unreal: IsPlaying.
    bool is_playing(Entity player) const { return api().sequences_is_playing(ctx(), player.bits()); }
    /// Paused (pause). Unreal: IsPaused.
    bool is_paused(Entity player) const { return api().sequences_is_paused(ctx(), player.bits()); }
};

/// `files`: text files of the game's assets/ read whole, and its files found by
/// name, for what the game reads at run time that isn't an asset of a kind the
/// engine loads (a credits list, a text file of its own). A path is one in assets/
/// ("Sounds/CREDITS.md"; a \ is read as /); one that leaves it (.., a drive, from the
/// root) reads nothing, said in the log. Unreal: FFileHelper and IFileManager.
class FilesGroup : public detail::Group {
public:
    using Group::Group;
    /// The file's text, whole, without a UTF-8 BOM; none if there's no such file,
    /// it isn't UTF-8 text or the path leaves assets/. Read anew each time. Unreal:
    /// FFileHelper::LoadFileToString; Unity: Resources.Load<TextAsset>.
    std::optional<std::string> load_text(const std::string& path) const {
        std::string out(256, '\0');
        uint32_t got = api().files_load_text(ctx(), path.c_str(), out.data(), static_cast<uint32_t>(out.size()));
        // (Again with room for all of it, as long as it grew between the two.)
        while (got > out.size()) {
            out.assign(got, '\0');
            got = api().files_load_text(ctx(), path.c_str(), out.data(), static_cast<uint32_t>(out.size()));
        }
        if (got == 0) return std::nullopt;
        out.resize(got - 1);
        return out;
    }
    /// The files of a folder of assets/ ("" for all of it) called `name`, in any
    /// case, * standing for any letters and ? for one ("CREDITS.md", "*.level.ron";
    /// "" for all), with those in its folders too if `subfolders`: their paths from
    /// assets/ ("Sounds/CREDITS.md"), in order; hidden ones (.name) left out.
    /// Unreal: IFileManager::FindFilesRecursive (FindFiles without subfolders);
    /// Unity: Directory.GetFiles.
    std::vector<std::string> find(const std::string& folder, const std::string& name, bool subfolders = true) const {
        std::string all = detail::text([&](char* out, uint32_t size) {
            return api().files_find(ctx(), folder.c_str(), name.c_str(), subfolders, out, size);
        });
        std::vector<std::string> paths;
        for (size_t at = 0; at < all.size();) {
            size_t end = all.find('\n', at);
            if (end == std::string::npos) end = all.size();
            paths.push_back(all.substr(at, end - at));
            at = end + 1;
        }
        return paths;
    }
};

/// How particles.spawn_at_with and spawn_attached_with play a particle system; the
/// default as spawn_at does. Unreal: SpawnSystemAtLocation's bAutoDestroy and
/// bAutoActivate; Unity: Stop Action Destroy and Play On Awake.
struct ParticleSpawnOptions {
    /// It goes by itself once it's done. Off, it stays, done (is_active false), to be
    /// activated again, until the level closes, play stops or world.despawn destroys it
    /// (Unreal: DestroyComponent).
    bool auto_destroy = true;
    /// It starts giving off particles at once. Off, it waits, giving off nothing, until
    /// activate; it isn't done (or gone) before that.
    bool auto_activate = true;
};

/// `particles`: particle systems (.particles.ron files of emitters, kept in
/// assets/) played at a place or on an object, and any particles started and stopped:
/// a Particles object or component of the level, or a system spawned, its system's user
/// parameters set there. Unreal: UNiagaraFunctionLibrary and UNiagaraComponent.
class ParticlesGroup : public detail::Group {
public:
    using Group::Group;
    /// Plays the particle system `system` (a .particles.ron of assets/, best a field
    /// of AssetKind::ParticleSystem) at `at`: its emitters give off particles from
    /// there, turned and scaled with it. It goes by itself once it's done (every
    /// emitter's duration over and its last particles gone; one that gives them off
    /// for as long as it's on: once deactivated and its last gone), with the old level
    /// when another opens, and when play stops. Gives it, for activate and the others;
    /// none (said in the log) if the file can't be read or has no emitters. Unreal:
    /// UNiagaraFunctionLibrary::SpawnSystemAtLocation with Auto Destroy; Unity:
    /// Instantiate of a particle system.
    Entity spawn_at(const std::string& system, const nos::Transform& at) {
        return Entity(api().particles_spawn_at(ctx(), system.c_str(), detail::c(at)));
    }
    /// Plays `system` as spawn_at does, attached to `to` at `point` (a bone or point of
    /// its model by name, as transform.attach_to; "" for the object itself) and
    /// `offset` from there: it moves and turns with it, its particles out staying
    /// where they were given off. If `to` is destroyed it's let go of where it is, and
    /// goes once done. None (said in the log) if the file can't be read or has no
    /// emitters, or `to` isn't there or has no such point. Unreal:
    /// UNiagaraFunctionLibrary::SpawnSystemAttached (KeepRelativeOffset).
    Entity spawn_attached(const std::string& system, Entity to, const std::string& point = "", const nos::Transform& offset = {}) {
        return Entity(api().particles_spawn_attached(ctx(), system.c_str(), to.bits(), point.c_str(), detail::c(offset)));
    }
    /// Plays `system` at `at` as spawn_at does, as `options` say: without auto_destroy it
    /// stays once done (is_active false), to be activated again, until the level closes,
    /// play stops or world.despawn destroys it; without auto_activate it gives off nothing until activated (and
    /// isn't done, or gone, before that). Unreal:
    /// UNiagaraFunctionLibrary::SpawnSystemAtLocation's bAutoDestroy and bAutoActivate.
    Entity spawn_at_with(const std::string& system, const nos::Transform& at, const ParticleSpawnOptions& options) {
        return Entity(api().particles_spawn_at_with(ctx(), system.c_str(), detail::c(at), options.auto_destroy, options.auto_activate));
    }
    /// Plays `system` attached to `to` as spawn_attached does, as `options` say (as
    /// spawn_at_with). Unreal: UNiagaraFunctionLibrary::SpawnSystemAttached's
    /// bAutoDestroy and bAutoActivate.
    Entity spawn_attached_with(const std::string& system, Entity to, const std::string& point, const nos::Transform& offset, const ParticleSpawnOptions& options) {
        return Entity(api().particles_spawn_attached_with(ctx(), system.c_str(), to.bits(), point.c_str(), detail::c(offset), options.auto_destroy,
                                                          options.auto_activate));
    }
    /// Starts `particles` giving off particles again: a Particles object or component
    /// of the level, or a system spawn_at gave. If it was off (or done) it starts from
    /// its beginning, its delay and burst again; with `reset` it does so when it's on
    /// too, and the particles it has out go at once. Nothing for what isn't particles.
    /// Unreal: UNiagaraComponent::Activate(bReset).
    void activate(Entity particles, bool reset = false) { api().particles_activate(ctx(), particles.bits(), reset); }
    /// Stops `particles` giving off new ones; those out live on and die as they would.
    /// activate starts it again; one spawn_at gave goes once its last are gone. Play
    /// starting and stopping turns every Particles object back on. Unreal:
    /// UNiagaraComponent::Deactivate.
    void deactivate(Entity particles) { api().particles_deactivate(ctx(), particles.bits()); }
    /// Whether `particles` is on: giving off particles or waiting for its delay, until
    /// it's deactivated or every emitter is done (its duration over, without repeating,
    /// and its last particles gone). False for what isn't particles. Unreal:
    /// UNiagaraComponent::IsActive.
    bool is_active(Entity particles) const { return api().particles_is_active(ctx(), particles.bits()); }
    /// Sets the number `name`, a user parameter of the particle system `particles` plays
    /// (a Particles object or component of the level, or a system spawned), to `value`
    /// there: the emitter settings it scales (its Rate, Burst, Life, Size or Speed) follow
    /// it from the next frame, for as long as it plays or until set again; play stopping
    /// gives every one its default again. Nothing (said in the log) if it plays no
    /// particle system, its system has no number of that name, or `value` isn't a number.
    /// Unreal: UNiagaraComponent::SetVariableFloat.
    void set_number(Entity particles, const std::string& name, float value) {
        api().particles_set_number(ctx(), particles.bits(), name.c_str(), value);
    }
    /// Sets the colour `name`, a user parameter of the particle system `particles` plays,
    /// to `colour` there, as set_number does a number: the particles' colour it tints
    /// (times each of red, green, blue and alpha) follows it. Unreal:
    /// UNiagaraComponent::SetVariableLinearColor.
    void set_colour(Entity particles, const std::string& name, nos::Colour colour) {
        api().particles_set_colour(ctx(), particles.bits(), name.c_str(), {colour.r, colour.g, colour.b, colour.a});
    }
};

// --- Classes to build on -------------------------------------------------------

/// A class of game object, like Unreal's AActor: override the events it needs
/// and call the engine through the members below, grouped by system. They only
/// work inside its events.
class Actor {
public:
    /// What the engine adds to the object first; see nos::Pawn, nos::Character.
    static constexpr const char* base = nullptr;

    Actor() = default;
    Actor(const Actor&) = delete;
    Actor& operator=(const Actor&) = delete;
    virtual ~Actor() = default;

    /// Once, when play starts or the actor is spawned. Unreal: BeginPlay.
    virtual void on_begin() {}
    /// Every frame, with the seconds since the last one. Add
    /// `static constexpr bool ticks = false;` if unused. Not while the game is
    /// paused (world.set_paused), but with `static constexpr bool
    /// ticks_when_paused = true;`, for a pause menu that reads the key that
    /// closes it: it reads the input actions then too, while its timers and
    /// routines wait. Unreal: Tick, PrimaryActorTick.bTickEvenWhenPaused.
    virtual void on_tick(float /*dt*/) {}
    /// Another actor sent it an event (events.send).
    ///
    /// Also the events put on a clip of its model in the Model tab, as the clip plays
    /// past them, once each time, also backwards: `from` is the object whose clip it
    /// is, so `self` for its own model, or the part of it without a class of its own
    /// that the model is on. Of two clips that blend, those of the one that comes in.
    /// Unreal: AnimNotify_ functions.
    virtual void on_event(const std::string& /*name*/, Entity /*from*/) {}
    /// When play stops or the actor is removed. Unreal: EndPlay.
    virtual void on_end() {}
    /// Something came into the collision volume on this actor's object: `other`
    /// is that object. Unreal: NotifyActorBeginOverlap.
    virtual void on_overlap_begin(Entity /*other*/) {}
    /// Something left the volume, or was removed while in it. Unreal:
    /// NotifyActorEndOverlap.
    virtual void on_overlap_end(Entity /*other*/) {}
    /// Something came into one of the collision volumes of this actor's object:
    /// `component` is which (one of its components, or `self` for its own volume),
    /// `other` what came in. Told for each volume, before on_overlap_begin, which is
    /// told only for the first of them. Unreal:
    /// UPrimitiveComponent::OnComponentBeginOverlap, its OverlappedComponent.
    virtual void on_component_overlap_begin(Entity /*component*/, Entity /*other*/) {}
    /// Something left one of its object's volumes, or was removed while in it, or
    /// the component was removed (components.remove) while it was in it: told before
    /// on_overlap_end, which waits until it's in none. Unreal:
    /// UPrimitiveComponent::OnComponentEndOverlap.
    virtual void on_component_overlap_end(Entity /*component*/, Entity /*other*/) {}
    /// This actor's object and a solid thing hit each other (both are told),
    /// once as they start touching, not every frame they touch: `other` is that
    /// object (a wall or floor of the level too); `hit` is on it (hit.object is
    /// `other`): its point where they touched, its normal the way `other` pushed
    /// this one (away from its surface, length 1), distance 0, and what the part
    /// of `other` that was touched is made of (hit.physics_material, hit.surface;
    /// a character's capsule is made of none); `impulse` is how hard, in
    /// newton-seconds (0 when a character's own walking is stopped: it's moved,
    /// not pushed). For objects that simulate physics and characters, and what
    /// they hit. Unreal: NotifyHit, OnComponentHit (OtherActor, NormalImpulse, Hit).
    virtual void on_hit(Entity /*other*/, const Hit& /*hit*/, float /*impulse*/) {}
    /// This actor's object fell below the level's kill height (Level Settings >
    /// World > Kill height): once as it falls below, again only after it was
    /// above it. For characters and objects that simulate physics. Unless a
    /// class does something else (puts the player back where it began), it's
    /// removed, as by world.despawn, until play stops. Unreal: FellOutOfWorld,
    /// whose own also destroys it.
    virtual void on_fell_out_of_level() { world.despawn(self); }
    /// This actor's object (or component) listens (hearing.set_range) and heard a
    /// noise made with hearing.emit: where, how loud it was made, who made it, its
    /// tag. Once per noise, never one it made itself; after the frame's movement.
    /// Unreal: UPawnSensingComponent::OnHearNoise.
    virtual void on_noise_heard(const Noise& /*noise*/) {}
    /// Something this actor's object perceives (Properties > Perception, or
    /// perception.) was sensed or lost by one of its senses: what, which, sensed or
    /// lost, where, how strongly. Sight tells as a pawn comes into view and as it
    /// leaves it; hearing each noise heard, and its maker lost once nothing more is
    /// heard of it for a while. After the frame's movement. Unreal:
    /// UAIPerceptionComponent::OnTargetPerceptionUpdated.
    virtual void on_perception_changed(const Stimulus& /*stimulus*/) {}
    /// A sequence this actor started (sequences.play) came to its end, or was
    /// skipped to it (skip_to_end); not one stopped. `player` is what play gave, gone
    /// by now. Unreal: UMovieSceneSequencePlayer::OnFinished.
    virtual void on_sequence_finished(Entity /*player*/) {}
    /// A line of subtitles to show, told to every class: a voice line's (a sound with
    /// subtitle lines in its import settings, played from anywhere) as it gets to it,
    /// or a sequence's own; for how many seconds, by which voice, from which object.
    /// One with no text takes that voice's line off before its time. The engine
    /// shows nothing itself: a widget of the game does. Unreal:
    /// UAudioComponent::OnQueueSubtitles.
    virtual void on_subtitle(const Subtitle& /*subtitle*/) {}

private:
    template <class>
    friend struct detail::Class;
    friend class Pawn;
    friend class Character;
    // Before the groups, which refer to it.
    detail::Link link_;

protected:
    /// This actor's object, to pass to the engine or to other actors.
    Entity self;

    InputGroup input{link_};
    EventsGroup events{link_};
    SoundGroup sound{link_};
    WidgetsGroup widgets{link_};
    TransformGroup transform{link_};
    WorldGroup world{link_};
    TagsGroup tags{link_};
    PhysicsGroup physics{link_};
    CameraGroup camera{link_};
    DataGroup data{link_};
    TablesGroup tables{link_};
    CurvesGroup curves{link_};
    ComponentsGroup components{link_};
    LightGroup light{link_};
    SkyGroup sky{link_};
    ScreenGroup screen{link_};
    LogGroup log{link_};
    ConsoleGroup console{link_};
    RenderingGroup rendering{link_};
    TimersGroup timers{link_};
    RoutinesGroup routines{link_};
    SettingsGroup settings{link_};
    GameGroup game{link_};
    SavesGroup saves{link_};
    AnimationGroup animation{link_};
    NavGroup nav{link_};
    HearingGroup hearing{link_};
    PerceptionGroup perception{link_};
    SequencesGroup sequences{link_};
    FilesGroup files{link_};
    ParticlesGroup particles{link_};
};

/// A class that goes on a component of an object (Properties' Components list,
/// + Add, components.add), not on an object itself: so one object holds several
/// classes, each with its own settings. It runs on the component, which is `self`:
/// its place is the component's (transform.get is from its object), and its
/// on_overlap_begin / _end are for the component's own collision volume. Its object
/// is components.owner_of(self). The components of an object placed in the level
/// begin (on_begin) before the object's own class, as Unreal's components'
/// BeginPlay runs in their actor's, before its own. Unreal: a UActorComponent
/// subclass (a USceneComponent: ours have a place), BeginPlay and TickComponent as
/// on_begin and on_tick.
class Component : public Actor {
public:
    static constexpr const char* base = "Component";
};

/// An actor that can be told where to go and look, like Unreal's APawn. A
/// nos::Character carries it out.
class Pawn : public Actor {
public:
    static constexpr const char* base = "Pawn";

protected:
    MotionGroup motion{link_};
    SightGroup sight{link_};
};

/// A pawn that walks, collides and climbs steps, like Unreal's ACharacter (with
/// its movement component and an AI controller's moves). Its size is set on the
/// object.
class Character : public Pawn {
public:
    static constexpr const char* base = "Character";

    /// A move from nav.move_to ended: arrived, blocked or stopped. Unreal:
    /// AAIController::OnMoveCompleted.
    virtual void on_move_done(MoveEnd /*how*/) {}
    /// A move from nav.move_to came to an object set as a Navigation Link
    /// (Properties > Collision, or nav.set_navigation_link): `link`, as a door
    /// across the way. Told once per link each move, a little before it would touch
    /// it. The move goes on unless this pauses it (nav.pause(), then nav.resume()
    /// once the door is open, or nav.stop()). Unreal: ANavLinkProxy::OnSmartLinkReached
    /// (told to the link there), INavLinkCustomInterface::OnLinkMoveStarted.
    virtual void on_move_reached_link(Entity /*link*/) {}

protected:
    MovementGroup movement{link_};
};

// --- Fields the editor shows -------------------------------------------------

/// The unit of a number field, shown after its number in Details (`4.5 m`);
/// other units of its kind can be typed in (`50 cm`). Unreal: the Units
/// metadata (EUnit).
enum class Unit : uint32_t {
    None = NOS_UNIT_NONE,
    Metres = NOS_UNIT_METRES,
    Degrees = NOS_UNIT_DEGREES,
    Radians = NOS_UNIT_RADIANS,
    Seconds = NOS_UNIT_SECONDS,
    Kilograms = NOS_UNIT_KILOGRAMS,
    MetresPerSecond = NOS_UNIT_METRES_PER_SECOND,
    DegreesPerSecond = NOS_UNIT_DEGREES_PER_SECOND,
    Percent = NOS_UNIT_PERCENT,
    Pixels = NOS_UNIT_PIXELS,
};

/// What kind of file of assets/ a text field names: Details shows an asset
/// picker over those files. Unreal: a TSoftObjectPtr<USoundBase> property.
enum class AssetKind : uint32_t {
    None = NOS_ASSET_NONE,
    /// A sound file, or a folder of them (a random one plays each time).
    Sound = NOS_ASSET_SOUND,
    Texture = NOS_ASSET_TEXTURE,
    Video = NOS_ASSET_VIDEO,
    Model = NOS_ASSET_MODEL,
    /// A screen effect: its shader (.wgsl) or a screen effect material, for
    /// screen.add_effect.
    Shader = NOS_ASSET_SHADER,
    /// A prefab (.prefab.ron), for world.spawn_prefab. Unreal: a TSubclassOf<AActor>.
    Prefab = NOS_ASSET_PREFAB,
    /// An Animation States file (.states.ron), for animation.set_states. Unreal: a
    /// TSubclassOf<UAnimInstance> (an Animation Blueprint).
    AnimationStates = NOS_ASSET_ANIMATION_STATES,
    /// A sequence (.sequence.ron, a cutscene), for sequences.play. Unreal: a
    /// TSoftObjectPtr<ULevelSequence>.
    Sequence = NOS_ASSET_SEQUENCE,
    /// A material (.material.ron), for rendering.set_material. Unreal: a
    /// TSoftObjectPtr<UMaterialInterface>.
    Material = NOS_ASSET_MATERIAL,
    /// A level (.level.ron), for world.load_level. Unreal: a TSoftObjectPtr<UWorld>.
    Level = NOS_ASSET_LEVEL,
    /// A particle system (.particles.ron), for particles.spawn_at. Unreal: a
    /// TObjectPtr<UNiagaraSystem>.
    ParticleSystem = NOS_ASSET_PARTICLE_SYSTEM,
    /// A data table (.table.ron), for tables.row. Unreal: a TObjectPtr<UDataTable>.
    DataTable = NOS_ASSET_DATA_TABLE,
    /// A curve (.curve.ron), for curves.value. Unreal: a TObjectPtr<UCurveFloat> (or
    /// UCurveLinearColor, UCurveVector).
    Curve = NOS_ASSET_CURVE,
};

/// The /// comment above a field in a game's header, as nos_header_tool reads
/// it at build time (Unreal's header tool reads them the same way): Details shows
/// it as the field's tooltip where f.add(...) gives none.
struct FieldComment {
    /// The class, with its namespaces ("Door", "game::Door").
    const char* class_name;
    /// The field, as f.add names it.
    const char* field;
    const char* text;
};

/// The comments of a game's headers: `count` at `list`.
struct FieldComments {
    const FieldComment* list = nullptr;
    size_t count = 0;
};

/// No comments read: a game without nos_header_tool. The header it makes
/// (nos_field_comments.h, included before NOS_GAME_CLASSES) gives a
/// game_field_comments(int), which NOS_CLASS then takes instead.
inline FieldComments game_field_comments(long) { return {}; }

/// What Details shows about a field besides its value, given by f.add(...) in a
/// class's `fields`; its setters chain:
///     f.add("range", &Lamp::range).tooltip("How far it lights.").units(nos::Unit::Metres).clamp_min(0);
/// Unreal: the meta of a UPROPERTY. Texts given here (a tooltip, an edit
/// condition) must be string literals, as a field's name: the engine keeps them.
class FieldInfo {
public:
    /// Shown when the mouse is over the field's name. Unreal: ToolTip.
    FieldInfo& tooltip(const char* text) {
        c_.tooltip = text;
        return *this;
    }
    /// Shown in Details instead of the name made from the field's ("signed_by"
    /// is shown "Signed By"). Only what's shown: levels keep the field's name.
    /// Unreal: DisplayName.
    FieldInfo& display_name(const char* text) {
        c_.display_name = text;
        return *this;
    }
    /// Shown after its number (or each number of an array). Unreal: Units.
    FieldInfo& units(Unit unit) {
        c_.units = static_cast<uint32_t>(unit);
        return *this;
    }
    /// The least it can be set to in Details. Unreal: ClampMin.
    FieldInfo& clamp_min(double least) {
        c_.clamp_min = least;
        c_.flags |= NOS_FIELD_CLAMP_MIN;
        return *this;
    }
    /// The most it can be set to in Details. Unreal: ClampMax.
    FieldInfo& clamp_max(double most) {
        c_.clamp_max = most;
        c_.flags |= NOS_FIELD_CLAMP_MAX;
        return *this;
    }
    /// Greyed out in Details unless the class's bool field `field` is true
    /// ("!field": false). Unreal: EditCondition.
    FieldInfo& edit_condition(const char* field) {
        c_.edit_condition = field;
        return *this;
    }
    /// Hidden, not greyed out, while its edit condition isn't met. Unreal:
    /// EditConditionHides.
    FieldInfo& edit_condition_hides() {
        c_.flags |= NOS_FIELD_EDIT_CONDITION_HIDES;
        return *this;
    }
    /// A text (or an array of texts) naming a file of assets/ of this kind:
    /// Details shows an asset picker. Unreal: a TSoftObjectPtr<USoundBase>.
    FieldInfo& asset(AssetKind kind) {
        c_.asset = static_cast<uint32_t>(kind);
        return *this;
    }

    /// As the engine reads it.
    const NosField& c() const { return c_; }

private:
    template <class>
    friend class Fields;
    NosField c_{};
};

template <class T>
class Fields {
public:
    FieldInfo& add(const char* name, float T::*m) { push(name, NOS_FLOAT).f = m; return last(); }
    FieldInfo& add(const char* name, int T::*m) { push(name, NOS_INT).i = m; return last(); }
    FieldInfo& add(const char* name, bool T::*m) { push(name, NOS_BOOL).b = m; return last(); }
    FieldInfo& add(const char* name, std::string T::*m) { push(name, NOS_TEXT).s = m; return last(); }
    /// Arrays, shown in Details with a row per element. Unreal: a
    /// UPROPERTY TArray<float>, TArray<int32>, TArray<bool>, TArray<FString>.
    FieldInfo& add(const char* name, std::vector<float> T::*m) { push(name, NOS_ARRAY | NOS_FLOAT).fs = m; return last(); }
    FieldInfo& add(const char* name, std::vector<int> T::*m) { push(name, NOS_ARRAY | NOS_INT).is = m; return last(); }
    FieldInfo& add(const char* name, std::vector<bool> T::*m) { push(name, NOS_ARRAY | NOS_BOOL).bs = m; return last(); }
    FieldInfo& add(const char* name, std::vector<std::string> T::*m) {
        push(name, NOS_ARRAY | NOS_TEXT).ss = m;
        return last();
    }
    /// Another object of the level, chosen in Details with an object picker
    /// (only objects whose class is `of_class`, if given) and saved by its name.
    /// When the actor is created the field is that object, or none (false) if
    /// the level has no object of that name and class. Unreal: a UPROPERTY
    /// TObjectPtr<AActor>, or TObjectPtr<ADoor> for f.add("door", &Keypad::door, "Door").
    /// `of_class`, like `name`, must be a string literal (or live as long as the
    /// program): the engine keeps the pointer.
    FieldInfo& add(const char* name, Entity T::*m, const char* of_class = nullptr) {
        static_assert(!std::is_base_of_v<GameData, T>, "a kind of data can't name an object: its file is of no one level");
        Member& member = push(name, NOS_OBJECT);
        member.e = m;
        member.info.c_.object_class = of_class;
        return member.info;
    }
    /// An array of them. Unreal: a UPROPERTY TArray<TObjectPtr<AActor>>.
    FieldInfo& add(const char* name, std::vector<Entity> T::*m, const char* of_class = nullptr) {
        static_assert(!std::is_base_of_v<GameData, T>, "a kind of data can't name an object: its file is of no one level");
        Member& member = push(name, NOS_ARRAY | NOS_OBJECT);
        member.es = m;
        member.info.c_.object_class = of_class;
        return member.info;
    }

    /// Another object of the level and one of its events, chosen in Details: an
    /// object picker, then a dropdown of the events that object answers. Saved by
    /// the object's name and the event's. Unity: a UnityEvent's persistent call.
    FieldInfo& add(const char* name, EventCall T::*m) {
        static_assert(!std::is_base_of_v<GameData, T>, "a kind of data can't name an object: its file is of no one level");
        push(name, NOS_EVENT_CALL).c = m;
        return last();
    }
    /// An array of them, each its own object and event. Unity: a UnityEvent.
    FieldInfo& add(const char* name, std::vector<EventCall> T::*m) {
        static_assert(!std::is_base_of_v<GameData, T>, "a kind of data can't name an object: its file is of no one level");
        push(name, NOS_ARRAY | NOS_EVENT_CALL).cs = m;
        return last();
    }

    /// A data asset of the kind D, chosen in Details among the files of that kind
    /// and saved by its path. B is T, or a class it derives from that has the
    /// member. Unreal: a UPROPERTY TObjectPtr<UItemData>.
    template <class D, class B>
    FieldInfo& add(const char* name, DataRef<D> B::*m) {
        static_assert(std::is_base_of_v<B, T>, "the member isn't one of this class");
        Member& member = push(name, NOS_DATA_REF);
        member.info.c_.data_kind = &detail::data_kind<D>;
        member.get_data = [m](const T& t, NosValue* out, std::vector<NosValue>&) { out->text = (t.*m).path().c_str(); };
        member.set_data = [m](T& t, const NosValue* v) { t.*m = from<D>(*v); };
        return member.info;
    }
    /// An array of them. Unreal: a UPROPERTY TArray<TObjectPtr<UItemData>>.
    template <class D, class B>
    FieldInfo& add(const char* name, std::vector<DataRef<D>> B::*m) {
        static_assert(std::is_base_of_v<B, T>, "the member isn't one of this class");
        Member& member = push(name, NOS_ARRAY | NOS_DATA_REF);
        member.info.c_.data_kind = &detail::data_kind<D>;
        member.get_data = [m](const T& t, NosValue* out, std::vector<NosValue>& items) {
            items.assign((t.*m).size(), NosValue{});
            for (size_t n = 0; n < items.size(); ++n) items[n].text = (t.*m)[n].path().c_str();
            out->items = items.data();
            out->count = static_cast<uint32_t>(items.size());
        };
        member.set_data = [m](T& t, const NosValue* v) {
            (t.*m).clear();
            for (uint32_t n = 0; v->items && n < v->count; ++n) (t.*m).push_back(from<D>(v->items[n]));
        };
        return member.info;
    }

    /// A data table whose rows are of the kind D (AnyRow: any) and one of its rows,
    /// chosen in Details: a picker of the tables of that kind, then a dropdown of the
    /// chosen table's rows. B is T, or a class it derives from that has the member.
    /// Unreal: a UPROPERTY(meta = (RowType = "D")) FDataTableRowHandle.
    template <class D, class B>
    FieldInfo& add(const char* name, RowRef<D> B::*m) {
        static_assert(std::is_base_of_v<B, T>, "the member isn't one of this class");
        Member& member = push(name, NOS_ROW_REF);
        member.info.c_.data_kind = row_kind<D>();
        member.get_data = [m](const T& t, NosValue* out, std::vector<NosValue>&) { give_row(t.*m, *out); };
        member.set_data = [m](T& t, const NosValue* v) { t.*m = take_row<D>(*v); };
        return member.info;
    }
    /// An array of them.
    template <class D, class B>
    FieldInfo& add(const char* name, std::vector<RowRef<D>> B::*m) {
        static_assert(std::is_base_of_v<B, T>, "the member isn't one of this class");
        Member& member = push(name, NOS_ARRAY | NOS_ROW_REF);
        member.info.c_.data_kind = row_kind<D>();
        member.get_data = [m](const T& t, NosValue* out, std::vector<NosValue>& items) {
            items.assign((t.*m).size(), NosValue{});
            for (size_t n = 0; n < items.size(); ++n) give_row((t.*m)[n], items[n]);
            out->items = items.data();
            out->count = static_cast<uint32_t>(items.size());
        };
        member.set_data = [m](T& t, const NosValue* v) {
            (t.*m).clear();
            for (uint32_t n = 0; v->items && n < v->count; ++n) (t.*m).push_back(take_row<D>(v->items[n]));
        };
        return member.info;
    }

    struct Member {
        /// Its name, kind and what Details shows about it, as the engine reads them.
        FieldInfo info;
        float T::*f = nullptr;
        int T::*i = nullptr;
        bool T::*b = nullptr;
        std::string T::*s = nullptr;
        std::vector<float> T::*fs = nullptr;
        std::vector<int> T::*is = nullptr;
        std::vector<bool> T::*bs = nullptr;
        std::vector<std::string> T::*ss = nullptr;
        Entity T::*e = nullptr;
        std::vector<Entity> T::*es = nullptr;
        EventCall T::*c = nullptr;
        std::vector<EventCall> T::*cs = nullptr;
        /// A DataRef or a RowRef of any kind, or an array of them.
        std::function<void(const T&, NosValue*, std::vector<NosValue>&)> get_data;
        std::function<void(T&, const NosValue*)> set_data;
        uint32_t kind() const { return info.c().kind; }
    };
    /// A deque, so the FieldInfo an add gave stays where it is after the next add.
    const std::deque<Member>& list() const { return list_; }

private:
    template <class D>
    static DataRef<D> from(const NosValue& v) {
        return DataRef<D>(std::string(v.text ? v.text : ""), v.data);
    }
    /// Where the kind of a RowRef's rows is: null for any.
    template <class D>
    static const NosClass* const* row_kind() {
        if constexpr (std::is_same_v<D, AnyRow>) {
            return nullptr;
        } else {
            static_assert(std::is_base_of_v<GameData, D>, "a RowRef's rows are of a kind of data (nos::GameData), or AnyRow");
            return &detail::data_kind<D>;
        }
    }
    template <class D>
    static void give_row(const RowRef<D>& at, NosValue& out) {
        out.text = at.table.c_str();
        out.row = at.row.c_str();
    }
    template <class D>
    static RowRef<D> take_row(const NosValue& v) {
        return RowRef<D>{std::string(v.text ? v.text : ""), std::string(v.row ? v.row : "")};
    }
    Member& push(const char* name, uint32_t kind) {
        list_.emplace_back();
        Member& member = list_.back();
        member.info.c_.name = name;
        member.info.c_.kind = kind;
        return member;
    }
    FieldInfo& last() { return list_.back().info; }
    std::deque<Member> list_;
};

namespace detail {

/// What went wrong making the game's classes, for nos_game_error: "" if nothing.
inline std::string& game_error() {
    static std::string text;
    return text;
}

template <class T, class = void>
struct has_fields : std::false_type {};
template <class T>
struct has_fields<T, std::void_t<decltype(T::fields(std::declval<Fields<T>&>()))>> : std::true_type {};

template <class T, class = void>
struct has_answers : std::false_type {};
template <class T>
struct has_answers<T, std::void_t<decltype(T::answers(std::declval<EventList&>()))>> : std::true_type {};

template <class T, class = void>
struct ticks : std::true_type {};
template <class T>
struct ticks<T, std::void_t<decltype(T::ticks)>> : std::bool_constant<T::ticks> {};

template <class T, class = void>
struct ticks_when_paused : std::false_type {};
template <class T>
struct ticks_when_paused<T, std::void_t<decltype(T::ticks_when_paused)>> : std::bool_constant<T::ticks_when_paused> {};

/// Runs an event; a C++ exception is logged instead of crashing the engine.
template <class F>
void guarded(NosContext* ctx, F&& f) {
    try {
        f();
    } catch (const std::exception& e) {
        ctx->api->log_write(ctx->inner, 2, e.what());
    } catch (...) {
        ctx->api->log_write(ctx->inner, 2, "unknown C++ exception");
    }
}

/// What a class and a kind of data share: making one, and its fields.
template <class T>
struct Values {
    static const Fields<T>& fields() {
        static const Fields<T> f = [] {
            Fields<T> made;
            if constexpr (has_fields<T>::value) T::fields(made);
            return made;
        }();
        return f;
    }
    /// Whether `class_name`, as a comment of nos_header_tool names it
    /// ("game::Door"), is the class registered as `name` ("Door" or "game::Door").
    static bool same_class(const char* class_name, const char* name) {
        if (std::strcmp(class_name, name) == 0) return true;
        size_t full = std::strlen(class_name), part = std::strlen(name);
        return full > part + 2 && std::strcmp(class_name + full - part, name) == 0 &&
               class_name[full - part - 1] == ':' && class_name[full - part - 2] == ':';
    }
    /// The fields as the engine reads them; a field without a tooltip gets the
    /// /// comment above it in the class's header, if nos_header_tool read one.
    static std::vector<NosField> c_fields(const char* name, FieldComments comments) {
        std::vector<NosField> list;
        for (auto& m : fields().list()) {
            NosField field = m.info.c();
            for (size_t i = 0; field.tooltip == nullptr && i < comments.count; ++i) {
                const FieldComment& c = comments.list[i];
                if (c.class_name && c.field && same_class(c.class_name, name) && std::strcmp(c.field, field.name) == 0) {
                    field.tooltip = c.text;
                }
            }
            list.push_back(field);
        }
        return list;
    }
    static T& self(void* o) { return *static_cast<T*>(o); }

    /// Null if its constructor threw: the engine leaves the class, or the
    /// object, out (an exception mustn't cross into the engine).
    static void* create() {
        try {
            return new T();
        } catch (...) {
            return nullptr;
        }
    }
    static void destroy(void* o) { delete static_cast<T*>(o); }
    /// An array's elements as get_field hands them over, until its next call.
    static std::vector<NosValue>& items() {
        static thread_local std::vector<NosValue> list;
        return list;
    }
    /// Copies `vector` into items(), each element put in a value by `put`.
    template <class V, class Put>
    static void give(const V& vector, NosValue* out, Put put) {
        auto& list = items();
        list.assign(vector.size(), NosValue{});
        for (size_t n = 0; n < vector.size(); ++n) put(list[n], vector[n]);
        out->items = list.data();
        out->count = static_cast<uint32_t>(list.size());
    }
    /// The array in `v` into `vector`, each element read by `read`.
    template <class V, class Read>
    static void take(V& vector, const NosValue* v, Read read) {
        vector.clear();
        for (uint32_t n = 0; v->items && n < v->count; ++n) vector.push_back(read(v->items[n]));
    }
    static void get_field(void* o, uint32_t i, NosValue* out) {
        auto& m = fields().list().at(i);
        T& t = self(o);
        switch (m.kind()) {
            case NOS_FLOAT: out->number = t.*m.f; break;
            case NOS_INT: out->number = t.*m.i; break;
            case NOS_BOOL: out->boolean = t.*m.b; break;
            case NOS_TEXT: out->text = (t.*m.s).c_str(); break;
            case NOS_ARRAY | NOS_FLOAT: give(t.*m.fs, out, [](NosValue& v, float x) { v.number = x; }); break;
            case NOS_ARRAY | NOS_INT: give(t.*m.is, out, [](NosValue& v, int x) { v.number = x; }); break;
            case NOS_ARRAY | NOS_BOOL: give(t.*m.bs, out, [](NosValue& v, bool x) { v.boolean = x; }); break;
            case NOS_ARRAY | NOS_TEXT:
                give(t.*m.ss, out, [](NosValue& v, const std::string& x) { v.text = x.c_str(); });
                break;
            case NOS_OBJECT: out->entity = (t.*m.e).bits(); break;
            case NOS_ARRAY | NOS_OBJECT: give(t.*m.es, out, [](NosValue& v, Entity x) { v.entity = x.bits(); }); break;
            case NOS_EVENT_CALL:
                out->entity = (t.*m.c).object.bits();
                out->text = (t.*m.c).event.c_str();
                break;
            case NOS_ARRAY | NOS_EVENT_CALL:
                give(t.*m.cs, out, [](NosValue& v, const EventCall& x) {
                    v.entity = x.object.bits();
                    v.text = x.event.c_str();
                });
                break;
            case NOS_DATA_REF:
            case NOS_ARRAY | NOS_DATA_REF:
            case NOS_ROW_REF:
            case NOS_ARRAY | NOS_ROW_REF: m.get_data(t, out, items()); break;
            default: break;
        }
    }
    static void set_field(void* o, uint32_t i, const NosValue* v) {
        auto& m = fields().list().at(i);
        T& t = self(o);
        auto number = [](const NosValue& x) { return static_cast<float>(x.number); };
        auto whole = [](const NosValue& x) { return static_cast<int>(std::lround(x.number)); };
        auto boolean = [](const NosValue& x) { return x.boolean; };
        auto text = [](const NosValue& x) { return std::string(x.text ? x.text : ""); };
        auto object = [](const NosValue& x) { return Entity(x.entity); };
        auto call = [](const NosValue& x) { return EventCall{Entity(x.entity), std::string(x.text ? x.text : "")}; };
        switch (m.kind()) {
            case NOS_FLOAT: t.*m.f = number(*v); break;
            case NOS_INT: t.*m.i = whole(*v); break;
            case NOS_BOOL: t.*m.b = boolean(*v); break;
            case NOS_TEXT: t.*m.s = text(*v); break;
            case NOS_ARRAY | NOS_FLOAT: take(t.*m.fs, v, number); break;
            case NOS_ARRAY | NOS_INT: take(t.*m.is, v, whole); break;
            case NOS_ARRAY | NOS_BOOL: take(t.*m.bs, v, boolean); break;
            case NOS_ARRAY | NOS_TEXT: take(t.*m.ss, v, text); break;
            case NOS_OBJECT: t.*m.e = object(*v); break;
            case NOS_ARRAY | NOS_OBJECT: take(t.*m.es, v, object); break;
            case NOS_EVENT_CALL: t.*m.c = call(*v); break;
            case NOS_ARRAY | NOS_EVENT_CALL: take(t.*m.cs, v, call); break;
            case NOS_DATA_REF:
            case NOS_ARRAY | NOS_DATA_REF:
            case NOS_ROW_REF:
            case NOS_ARRAY | NOS_ROW_REF: m.set_data(t, v); break;
            default: break;
        }
    }
};

/// A class's table as the engine has it, and what only its own library uses: its
/// object as an Actor, for components.get.
struct ActorTable {
    NosClass table;
    const Actor* (*actor)(const void* object);
};

template <class T>
struct Class : Values<T> {
    using V = Values<T>;
    /// Runs one of the actor's events with its link to the engine set, and puts
    /// back the link it had afterwards: empty, so the groups only work inside
    /// events, or the one of an event still running when they nest (its on_tick
    /// removes another actor, whose on_end removes this one).
    template <class F>
    static void event(void* o, NosContext* c, F&& f) {
        Actor& actor = V::self(o);
        const Link saved = actor.link_;
        actor.link_ = Link{c->api, c->inner};
        guarded(c, [&] {
            actor.self = Entity(c->api->self_entity(c->inner));
            f(actor);
        });
        actor.link_ = saved;
    }
    static void on_begin(void* o, NosContext* c) {
        event(o, c, [](Actor& a) { a.on_begin(); });
    }
    static void on_tick(void* o, NosContext* c, float dt) {
        event(o, c, [dt](Actor& a) { a.on_tick(dt); });
    }
    static void on_event(void* o, NosContext* c, const char* name, NosEntity from) {
        event(o, c, [&](Actor& a) { a.on_event(name ? name : "", Entity(from)); });
    }
    static void on_end(void* o, NosContext* c) {
        event(o, c, [](Actor& a) { a.on_end(); });
    }
    static void on_move_done(void* o, NosContext* c, uint32_t how) {
        if constexpr (std::is_base_of_v<Character, T>) {
            event(o, c, [how](Actor& a) { static_cast<Character&>(a).on_move_done(static_cast<MoveEnd>(how)); });
        }
    }
    static void on_move_reached_link(void* o, NosContext* c, NosEntity link) {
        if constexpr (std::is_base_of_v<Character, T>) {
            event(o, c, [link](Actor& a) { static_cast<Character&>(a).on_move_reached_link(Entity(link)); });
        }
    }
    static void on_timer(void* o, NosContext* c, uint64_t timer) {
        event(o, c, [timer](Actor& a) { a.timers.call(timer); });
    }
    static void on_overlap_begin(void* o, NosContext* c, NosEntity other) {
        event(o, c, [other](Actor& a) { a.on_overlap_begin(Entity(other)); });
    }
    static void on_overlap_end(void* o, NosContext* c, NosEntity other) {
        event(o, c, [other](Actor& a) { a.on_overlap_end(Entity(other)); });
    }
    static void on_component_overlap_begin(void* o, NosContext* c, NosEntity component, NosEntity other) {
        event(o, c, [=](Actor& a) { a.on_component_overlap_begin(Entity(component), Entity(other)); });
    }
    static void on_component_overlap_end(void* o, NosContext* c, NosEntity component, NosEntity other) {
        event(o, c, [=](Actor& a) { a.on_component_overlap_end(Entity(component), Entity(other)); });
    }
    static void on_clicked(void* o, NosContext* c, NosEntity button) {
        event(o, c, [button](Actor& a) { a.widgets.clicked(button); });
    }
    static void on_changed(void* o, NosContext* c, NosEntity control, uint32_t what, float number, const char* text,
                           uint32_t how) {
        event(o, c, [&](Actor& a) { a.widgets.changed(control, what, number, text, how); });
    }
    static bool on_routine_step(void* o, NosContext* c, uint64_t routine, uint32_t step) {
        bool done = false, ran = false;
        event(o, c, [&](Actor& a) {
            done = a.routines.step(routine, step);
            ran = true;
        });
        // It threw (logged): the routine ends, as the step would throw again.
        if (!ran) c->api->routines_cancel(c->inner, routine);
        return done;
    }
    static void on_hit(void* o, NosContext* c, NosEntity other, const NosHit* hit, float impulse) {
        if (!hit) return;
        event(o, c, [&](Actor& a) { a.on_hit(Entity(other), detail::hit(*c->api, c->inner, *hit), impulse); });
    }
    static void on_fell_out_of_level(void* o, NosContext* c) {
        event(o, c, [](Actor& a) { a.on_fell_out_of_level(); });
    }
    static void on_noise_heard(void* o, NosContext* c, const NosNoise* noise) {
        if (!noise) return;
        Noise heard{cpp(noise->at), noise->loudness, Entity(noise->maker), noise->tag ? noise->tag : ""};
        event(o, c, [&](Actor& a) { a.on_noise_heard(heard); });
    }
    static void on_sequence_finished(void* o, NosContext* c, NosEntity player) {
        event(o, c, [player](Actor& a) { a.on_sequence_finished(Entity(player)); });
    }
    static void on_subtitle(void* o, NosContext* c, const NosSubtitle* s) {
        if (!s) return;
        Subtitle told{s->text ? s->text : "", s->seconds, Entity(s->voice), Entity(s->speaker)};
        event(o, c, [&](Actor& a) { a.on_subtitle(told); });
    }
    static void on_console_command(void* o, NosContext* c, const char* name, const char* const* words, uint32_t count) {
        event(o, c, [&](Actor& a) { a.console.call(name, words, count); });
    }
    static void on_perception_changed(void* o, NosContext* c, const NosStimulus* s) {
        if (!s) return;
        Stimulus told{Entity(s->what), static_cast<Sense>(s->sense), s->sensed, cpp(s->at), s->strength, s->age, s->tag ? s->tag : ""};
        event(o, c, [&](Actor& a) { a.on_perception_changed(told); });
    }

    static const NosClass* table(const char* name, FieldComments comments) {
        static_assert(std::is_base_of_v<Actor, T>, "an actor class derives from nos::Actor");
        static_assert(std::is_default_constructible_v<T>, "an actor class needs a constructor without arguments");
        static const std::vector<NosField> c = V::c_fields(name, comments);
        static const EventList answered = [] {
            EventList made;
            if constexpr (has_answers<T>::value) T::answers(made);
            return made;
        }();
        static const ActorTable t = {
            {
                name,
                c.data(),
                static_cast<uint32_t>(c.size()),
                ticks<T>::value,
                ticks_when_paused<T>::value,
                false,
                T::base,
                V::create, V::destroy, V::get_field, V::set_field,
                on_begin, on_tick, on_event, on_end, on_move_done, on_timer,
                on_overlap_begin, on_overlap_end, on_component_overlap_begin, on_component_overlap_end,
                on_clicked, on_changed, on_routine_step, on_hit,
                on_fell_out_of_level, on_noise_heard, on_perception_changed, on_move_reached_link,
                on_sequence_finished, on_subtitle, on_console_command,
                answered.c().empty() ? nullptr : answered.c().data(),
                static_cast<uint32_t>(answered.c().size()),
            },
            [](const void* o) -> const Actor* { return static_cast<const T*>(o); },
        };
        return &t.table;
    }
};

/// A kind of data's table: its fields as a class's, and events never called.
template <class T>
struct Data : Values<T> {
    using V = Values<T>;
    static const NosClass* table(const char* name, FieldComments comments) {
        static_assert(std::is_base_of_v<GameData, T>, "a kind of data derives from nos::GameData");
        static_assert(std::is_default_constructible_v<T>, "a kind of data needs a constructor without arguments");
        static const std::vector<NosField> c = V::c_fields(name, comments);
        auto nothing = [](void*, NosContext*) {};
        auto with_entity = [](void*, NosContext*, NosEntity) {};
        auto with_two = [](void*, NosContext*, NosEntity, NosEntity) {};
        static const NosClass t = {
            name,
            c.data(),
            static_cast<uint32_t>(c.size()),
            false,
            false,
            true,
            nullptr,
            V::create, V::destroy, V::get_field, V::set_field,
            nothing,
            [](void*, NosContext*, float) {},
            [](void*, NosContext*, const char*, NosEntity) {},
            nothing,
            [](void*, NosContext*, uint32_t) {},
            [](void*, NosContext*, uint64_t) {},
            with_entity, with_entity, with_two, with_two, with_entity,
            [](void*, NosContext*, NosEntity, uint32_t, float, const char*, uint32_t) {},
            [](void*, NosContext*, uint64_t, uint32_t) { return false; },
            [](void*, NosContext*, NosEntity, const NosHit*, float) {},
            nothing,
            [](void*, NosContext*, const NosNoise*) {},
            [](void*, NosContext*, const NosStimulus*) {},
            with_entity,
            with_entity,
            [](void*, NosContext*, const NosSubtitle*) {},
            [](void*, NosContext*, const char*, const char* const*, uint32_t) {},
            nullptr,
            0,
        };
        data_kind<T> = &t;
        return &t;
    }
};

}  // namespace detail

template <class T>
const T* ComponentsGroup::get(Entity of) const {
    const NosClass* its_class = nullptr;
    const void* object = api().components_get(ctx(), of.bits(), &its_class);
    if (!object || !its_class) return nullptr;
    // The engine gives only classes of this library, each the start of its
    // ActorTable (detail::Class::table).
    return dynamic_cast<const T*>(reinterpret_cast<const detail::ActorTable*>(its_class)->actor(object));
}

/// The engine's description of a class, under its name in the editor, with the
/// /// comments nos_header_tool read from the game's headers (none: {}).
template <class T>
const NosClass* class_of(const char* name, FieldComments comments = {}) {
    return detail::Class<T>::table(name, comments);
}

/// The engine's description of a kind of data, as class_of a class's.
template <class T>
const NosClass* data_of(const char* name, FieldComments comments = {}) {
    return detail::Data<T>::table(name, comments);
}

}  // namespace nos

/// One class for NOS_GAME_CLASSES, shown under its C++ name. Its fields'
/// tooltips default to the /// comments above them where the game's build ran
/// nos_header_tool and included the header it made, nos_field_comments.h.
#define NOS_CLASS(T) ::nos::class_of<T>(#T, ::nos::game_field_comments(0))

/// One kind of data for NOS_GAME_CLASSES (a struct deriving from nos::GameData),
/// shown and saved under its C++ name; its fields' comments as NOS_CLASS's.
#define NOS_DATA(T) ::nos::data_of<T>(#T, ::nos::game_field_comments(0))

/// A function the game's library gives the engine (engine.h lists them).
#if defined(_WIN32)
#define NOS_GAME_EXPORT extern "C" __declspec(dllexport)
#else
#define NOS_GAME_EXPORT extern "C" __attribute__((visibility("default")))
#endif

/// How the game's code is built, for nos_game_build: with Visual C++'s debug
/// runtime (_DEBUG; a CMake Debug build) or, with other compilers, without
/// NDEBUG, it's NOS_GAME_BUILD_DEBUG.
#if defined(_MSC_VER)
#if defined(_DEBUG)
#define NOS_GAME_BUILD NOS_GAME_BUILD_DEBUG
#else
#define NOS_GAME_BUILD NOS_GAME_BUILD_RELEASE
#endif
#elif defined(NDEBUG)
#define NOS_GAME_BUILD NOS_GAME_BUILD_RELEASE
#else
#define NOS_GAME_BUILD NOS_GAME_BUILD_DEBUG
#endif

/// Hands the game's classes and kinds of data to the engine, with the API version and build it
/// was made with (engine.h, "What a game's library gives the engine"). Once per
/// game, in one .cpp file. An exception while making the classes (in a class's
/// fields()) is caught and its text given to the engine.
#define NOS_GAME_CLASSES(...)                                                        \
    NOS_GAME_EXPORT const NosClass* const* nos_game_classes(uint32_t* count) {       \
        *count = 0;                                                                  \
        try {                                                                        \
            static const NosClass* const list[] = {__VA_ARGS__};                     \
            *count = static_cast<uint32_t>(sizeof(list) / sizeof(list[0]));          \
            ::nos::detail::game_error().clear();                                     \
            return list;                                                             \
        } catch (const std::exception& e) {                                          \
            ::nos::detail::game_error() = e.what();                                  \
        } catch (...) {                                                              \
            ::nos::detail::game_error() = "an exception that isn't a std::exception"; \
        }                                                                            \
        return nullptr;                                                              \
    }                                                                                \
    NOS_GAME_EXPORT uint32_t nos_game_api_version(void) { return NOS_API_VERSION; }  \
    NOS_GAME_EXPORT uint32_t nos_game_build(void) { return NOS_GAME_BUILD; }         \
    NOS_GAME_EXPORT const char* nos_game_error(void) { return ::nos::detail::game_error().c_str(); }
