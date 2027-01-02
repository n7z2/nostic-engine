/* The engine's C interface for game code. Mirrors crates/nos_engine/src/actor/cpp.rs:
 * change both together, and raise NOS_API_VERSION when anything the engine and a
 * game's library share changes: NosApi, NosClass, and every struct and enum number
 * in this file. A game's library is built apart (Binaries/<Name>.dll) and may be
 * older than the engine: the version is all that tells them apart, so a library
 * built before is refused rather than run wrongly (tests/cpp_parity.rs pins this
 * file to the version).
 * C++ games include <nos/actor.hpp> instead, which wraps all of this. */
#ifndef NOS_ENGINE_H
#define NOS_ENGINE_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NOS_API_VERSION 92

/* An object in the level; 0 means none. */
typedef uint64_t NosEntity;

typedef struct NosVec3 { float x, y, z; } NosVec3;
typedef struct NosQuat { float x, y, z, w; } NosQuat;
/* Four numbers, such as a screen effect's vector or colour setting. */
typedef struct NosVec4 { float x, y, z, w; } NosVec4;
/* A size in pixels, such as a screen resolution. */
typedef struct NosUVec2 { uint32_t x, y; } NosUVec2;
typedef struct NosTransform {
    NosVec3 translation;
    NosQuat rotation;
    NosVec3 scale;
} NosTransform;

/* What physics_cast_ray hit (also on_hit's other object, and a character's floor:
   movement_floor_of): the level object (its root), where, the way the surface
   faces, how far from the start (0 for on_hit and a floor), and the number for
   this play of the physics material of the part it hit (0 for none): its path and
   surface type from physics_material_path and physics_material_surface. Its tags:
   tags_has. */
typedef struct NosHit {
    NosEntity object;
    NosVec3 point;
    NosVec3 normal;
    float distance;
    uint32_t physics_material;
} NosHit;

/* A noise a class heard, for its on_noise_heard: where it was made, how loud (1
   heard as far as the listener's range, 2 twice as far), who made it (it may be
   gone), its tag (the game's own word; may be empty), alive through the call. */
typedef struct NosNoise {
    NosVec3 at;
    float loudness;
    NosEntity maker;
    const char* tag;
} NosNoise;

/* A line of subtitles, for on_subtitle: what's said (alive through the call; empty
   to take that voice's line off before its time), for how many seconds, the voice
   saying it (0 for a sequence's own line) and the object it's on (0 for none).
   Unreal: an FSubtitleCue as UAudioComponent::OnQueueSubtitles gives it. */
typedef struct NosSubtitle {
    const char* text;
    float seconds;
    NosEntity voice;
    NosEntity speaker;
} NosSubtitle;

/* A sense of perception (Properties > Perception). Unreal: UAISense_Sight,
   UAISense_Hearing. */
enum { NOS_SENSE_SIGHT = 0, NOS_SENSE_HEARING = 1 };

/* Something sensed or lost by one sense, for on_perception_changed and
   perception_stimulus_of: what (the pawn seen, or who made the noise; it may be
   gone), the sense (NOS_SENSE_*), whether it's sensed now (false once lost),
   where (the pawn's middle, where it was last seen once lost, or where the noise
   was made), how strongly (1 for sight, the noise's loudness), seconds since it
   was last sensed, and the noise's tag (empty for sight; alive through the call,
   NULL from perception_stimulus_of). Unreal: FAIStimulus. */
typedef struct NosStimulus {
    NosEntity what;
    uint32_t sense;
    bool sensed;
    NosVec3 at;
    float strength;
    float age;
    const char* tag;
} NosStimulus;

/* How an object sees: within `distance` metres (once seen, `lose_distance`),
   `angle` degrees either way from straight ahead (180 all round), with a clear
   line to it if `line_of_sight`, and with `needs_light` above 0 only as far as
   it's lit for (light_brightness_at at its middle; at that or brighter all the
   way), down to `dark_distance` in the dark. Unreal: UAISenseConfig_Sight. */
typedef struct NosSightSense {
    float distance;
    float lose_distance;
    float angle;
    bool line_of_sight;
    float needs_light;
    float dark_distance;
} NosSightSense;

/* How an object hears for perception: hearing_set_range's range and
   hearing_set_through_walls' share, and seconds after the last noise heard from
   something that it's lost. Unreal: UAISenseConfig_Hearing. */
typedef struct NosHearingSense {
    float range;
    float through_walls;
    float remember_for;
} NosHearingSense;

/* A box lined up with the world's axes. */
typedef struct NosBounds {
    NosVec3 center;
    NosVec3 half_size;
} NosBounds;

/* A collision volume for physics_set_volume: blocks nothing, tells the class
   what comes in and goes out (Unreal: Box, Sphere and Capsule Collision).
   `half_size` for NOS_VOLUME_BOX, `radius` for NOS_VOLUME_SPHERE, `radius` and
   `half_height` (rounded end included) for NOS_VOLUME_CAPSULE; `offset` from the
   object in its own directions; `filter` names the collision filter saying
   what sets it off ("Overlap All Movable", "Overlap Characters" or one of
   Project Settings > Collision; NULL or "" for Overlap All Movable), counting
   what sets off volumes (Static walls and floors don't unless set to); only
   objects with the tag `only_tag` (NULL or "" for any). */
enum { NOS_VOLUME_BOX = 0, NOS_VOLUME_SPHERE = 1, NOS_VOLUME_CAPSULE = 2 };
typedef struct NosVolume {
    uint32_t shape;
    NosVec3 half_size;
    float radius;
    float half_height;
    NosVec3 offset;
    const char* filter;
    const char* only_tag;
} NosVolume;

/* What a collision filter does with a kind of object or ray (Unreal:
   ECollisionResponse): passes through it unnoticed, passes through it but sets
   off a volume, or is stopped by it (rays of that kind hit it). */
enum { NOS_RESPONSE_IGNORE = 0, NOS_RESPONSE_OVERLAP = 1, NOS_RESPONSE_BLOCK = 2 };

/* How far a sound carries, for sound_play_with (Unreal: Sound Attenuation):
   full volume within `radius` (NOS_SOUND_SPHERE) or a box of `size`
   (NOS_SOUND_BOX, turning with what it's on), then `falloff` metres to
   silence along `curve`; `through_walls` 0 (nothing) to 1 (all) gets through
   walls and closed doors. */
enum { NOS_SOUND_SPHERE = 0, NOS_SOUND_BOX = 1 };
enum { NOS_FALLOFF_LINEAR = 0, NOS_FALLOFF_NATURAL = 1, NOS_FALLOFF_STEEP = 2 };
typedef struct NosAttenuation {
    uint32_t shape;
    float radius;
    NosVec3 size;
    float falloff;
    uint32_t curve;
    float through_walls;
} NosAttenuation;

/* A sound and how it plays, for sound_play_with: `sound` a file of assets/ or
   a folder to pick from; volume and pitch 1 as recorded, `vary_*` a random
   share more or less each time; looping with a random pause between
   `pause_min` and `pause_max` seconds; `fade` seconds in and out; `group` a
   sound group of Project Settings > Sound (NULL or "" for the default one);
   without `has_attenuation` equally loud everywhere. */
typedef struct NosSoundSource {
    const char* sound;
    float volume;
    float pitch;
    float vary_volume;
    float vary_pitch;
    bool looping;
    float pause_min;
    float pause_max;
    float fade;
    const char* group;
    bool has_attenuation;
    NosAttenuation attenuation;
} NosSoundSource;

/* Where a sound comes from: nowhere in particular (NOS_SOUND_EVERYWHERE), the
   point `at` (NOS_SOUND_AT), or following the object `on` (NOS_SOUND_ON). */
enum { NOS_SOUND_EVERYWHERE = 0, NOS_SOUND_AT = 1, NOS_SOUND_ON = 2 };
typedef struct NosSoundPlace {
    uint32_t kind;
    NosVec3 at;
    NosEntity on;
} NosSoundPlace;

/* One step of a routine for routines_start: NOS_ROUTINE_WAIT waits `seconds`;
   NOS_ROUTINE_CALL calls the class's on_routine_step with the step's number,
   then goes on; NOS_ROUTINE_WAIT_UNTIL calls it once a frame until it gives
   true; NOS_ROUTINE_WAIT_FOR_EVENT waits until the actor is sent `event`. */
enum {
    NOS_ROUTINE_WAIT = 0,
    NOS_ROUTINE_CALL = 1,
    NOS_ROUTINE_WAIT_UNTIL = 2,
    NOS_ROUTINE_WAIT_FOR_EVENT = 3
};
typedef struct NosRoutineStep {
    uint32_t kind;
    float seconds;
    const char* event;
} NosRoutineStep;

/* A field's value written as in code ("2.5", "true", "\"text\"", another
   object by its name in quotes), for NosLevelObjectData. */
typedef struct NosFieldText {
    const char* name;
    const char* value;
} NosFieldText;

/* An object for world_spawn: an empty one named `name` at `transform`, with
   `tag_count` tags, and the class `class_name` (NULL or "" for none) with
   `field_count` fields that differ from the class's defaults. */
typedef struct NosLevelObjectData {
    const char* name;
    NosTransform transform;
    const char* const* tags;
    uint32_t tag_count;
    const char* class_name;
    const NosFieldText* fields;
    uint32_t field_count;
} NosLevelObjectData;

/* What nav_move_to gives back (Unreal: EPathFollowingRequestResult). */
enum { NOS_MOVE_FAILED = 0, NOS_MOVE_AT_GOAL = 1, NOS_MOVE_DONE = 2 };

/* How a move ended, for on_move_done (Unreal: EPathFollowingResult). */
enum { NOS_MOVE_ARRIVED = 0, NOS_MOVE_BLOCKED = 1, NOS_MOVE_STOPPED = 2 };

/* Whether a move is under way, from nav_move_status (Unreal: EPathFollowingStatus). */
enum { NOS_MOVE_IDLE = 0, NOS_MOVE_WAITING = 1, NOS_MOVE_PAUSED = 2, NOS_MOVE_MOVING = 3 };

/* How the game's window covers the screen, for settings_set_window_mode
   (Unreal: EWindowMode Windowed, WindowedFullscreen, Fullscreen). */
enum { NOS_WINDOWED = 0, NOS_BORDERLESS = 1, NOS_FULLSCREEN = 2 };

/* How good an effect is drawn, for settings_set_bloom_quality,
   settings_set_ambient_occlusion_quality and settings_set_volumetric_fog_quality
   (Unreal: a scalability group's quality). */
enum { NOS_QUALITY_OFF = 0, NOS_QUALITY_LOW = 1, NOS_QUALITY_MEDIUM = 2, NOS_QUALITY_HIGH = 3 };

/* How finely materials are drawn, for settings_set_material_quality: what their
   By Quality blocks choose by (Unreal: the material quality level). */
enum { NOS_MATERIAL_LOW = 0, NOS_MATERIAL_MEDIUM = 1, NOS_MATERIAL_HIGH = 2 };

/* What widgets_add makes (Unreal: UCanvasPanel, UHorizontalBox, UVerticalBox,
   UOverlay, UUniformGridPanel, UScrollBox, UTextBlock, UImage, UBorder,
   UButton, UProgressBar, USpacer, UCheckBox, USlider, UEditableTextBox, a
   UImage of a scene capture). */
enum {
    NOS_WIDGET_CANVAS = 0,
    NOS_WIDGET_ROW = 1,
    NOS_WIDGET_COLUMN = 2,
    NOS_WIDGET_OVERLAY = 3,
    NOS_WIDGET_GRID = 4,
    NOS_WIDGET_SCROLL_BOX = 5,
    NOS_WIDGET_TEXT = 6,
    NOS_WIDGET_IMAGE = 7,
    NOS_WIDGET_BOX = 8,
    NOS_WIDGET_BUTTON = 9,
    NOS_WIDGET_PROGRESS_BAR = 10,
    NOS_WIDGET_SPACER = 11,
    NOS_WIDGET_CHECK_BOX = 12,
    NOS_WIDGET_SLIDER = 13,
    NOS_WIDGET_TEXT_BOX = 14,
    NOS_WIDGET_MODEL = 15
};

/* Where in a canvas an element is placed from, for widgets_set_anchor. */
enum {
    NOS_ANCHOR_TOP_LEFT = 0,
    NOS_ANCHOR_TOP = 1,
    NOS_ANCHOR_TOP_RIGHT = 2,
    NOS_ANCHOR_LEFT = 3,
    NOS_ANCHOR_CENTRE = 4,
    NOS_ANCHOR_RIGHT = 5,
    NOS_ANCHOR_BOTTOM_LEFT = 6,
    NOS_ANCHOR_BOTTOM = 7,
    NOS_ANCHOR_BOTTOM_RIGHT = 8,
    NOS_ANCHOR_STRETCH = 9
};

/* Where along a side, for widgets_set_alignment. */
enum { NOS_ALIGN_START = 0, NOS_ALIGN_CENTRE = 1, NOS_ALIGN_END = 2, NOS_ALIGN_FILL = 3 };

/* NosAttachRules: from what it's attached to, with the offset given; or as it is in
   the world now. */
enum { NOS_ATTACH_SNAP = 0, NOS_ATTACH_KEEP = 1 };

/* How transform_attach_to puts an object onto another: each NOS_ATTACH_*. */
typedef struct NosAttachRules {
    uint32_t location;
    uint32_t rotation;
    uint32_t scale;
} NosAttachRules;

/* How a fade or move speeds up and slows down, for widgets_play_fade and
   widgets_play_move (Unreal: EEasingFunc Linear, EaseIn, EaseOut, EaseInOut). */
enum { NOS_EASE_LINEAR = 0, NOS_EASE_IN = 1, NOS_EASE_OUT = 2, NOS_EASE_IN_OUT = 3 };

/* How a control changed, for widgets_on_changed and on_changed (Unreal:
   OnCheckStateChanged, OnValueChanged, OnTextChanged, OnTextCommitted). */
enum { NOS_CHANGED_CHECKED = 0, NOS_CHANGED_VALUE = 1, NOS_CHANGED_TEXT = 2, NOS_COMMITTED_TEXT = 3 };

/* How the player was done with a text box, for NOS_COMMITTED_TEXT (Unreal:
   ETextCommit OnEnter, OnUserMovedFocus, OnCleared). Escape keeps what's typed. */
enum { NOS_TEXT_COMMIT_ENTER = 0, NOS_TEXT_COMMIT_FOCUS_LOST = 1, NOS_TEXT_COMMIT_ESCAPE = 2 };

/* Who gets the player's mouse and keys, for input_set_mode (Unreal: SetInputMode
   with FInputModeGameOnly, FInputModeGameAndUI, FInputModeUIOnly). */
enum { NOS_INPUT_MODE_GAME = 0, NOS_INPUT_MODE_GAME_AND_WIDGETS = 1, NOS_INPUT_MODE_WIDGETS = 2 };

/* A colour: red, green, blue, alpha, 0 to 1, as a colour picker shows them (sRGB). */
typedef struct NosColour {
    float r, g, b, a;
} NosColour;

/* A field's kind. NOS_OBJECT is another object of the level, a NosEntity (Unreal:
   a TObjectPtr<AActor> property). NOS_DATA_REF is a data asset of a kind the game
   declares (Unreal: a TObjectPtr<UItemData> property). NOS_EVENT_CALL is another object
   of the level and one of its events, a nos::EventCall (Unity: a UnityEvent's persistent
   call). NOS_ROW_REF is a data table and one of its rows, a nos::RowRef<T> (Unreal: an
   FDataTableRowHandle property). NOS_ARRAY added to one of the others is an
   array of it: NOS_ARRAY | NOS_FLOAT is a std::vector<float> (Unreal: a TArray<T>
   property). */
enum { NOS_FLOAT = 0, NOS_INT = 1, NOS_BOOL = 2, NOS_TEXT = 3, NOS_OBJECT = 4, NOS_DATA_REF = 5, NOS_EVENT_CALL = 6, NOS_ROW_REF = 7, NOS_ARRAY = 16 };

/* NosField::units: the unit of a number, shown after it in Details (Unreal: the
   Units metadata, EUnit). */
enum {
    NOS_UNIT_NONE = 0,
    NOS_UNIT_METRES = 1,
    NOS_UNIT_DEGREES = 2,
    NOS_UNIT_RADIANS = 3,
    NOS_UNIT_SECONDS = 4,
    NOS_UNIT_KILOGRAMS = 5,
    NOS_UNIT_METRES_PER_SECOND = 6,
    NOS_UNIT_DEGREES_PER_SECOND = 7,
    NOS_UNIT_PERCENT = 8,
    NOS_UNIT_PIXELS = 9
};

/* NosField::asset: the kind of file of assets/ a text names, so Details shows an
   asset picker (Unreal: a TSoftObjectPtr<USoundBase> property). */
enum { NOS_ASSET_NONE = 0, NOS_ASSET_SOUND = 1, NOS_ASSET_TEXTURE = 2, NOS_ASSET_VIDEO = 3, NOS_ASSET_MODEL = 4, NOS_ASSET_SHADER = 5, NOS_ASSET_PREFAB = 6, NOS_ASSET_ANIMATION_STATES = 7, NOS_ASSET_SEQUENCE = 8, NOS_ASSET_MATERIAL = 9, NOS_ASSET_LEVEL = 10, NOS_ASSET_PARTICLE_SYSTEM = 11, NOS_ASSET_DATA_TABLE = 12, NOS_ASSET_CURVE = 13 };

/* NosField::flags, together: clamp_min is set, clamp_max is set, hidden (not
   greyed out) while its edit condition isn't met. */
enum { NOS_FIELD_CLAMP_MIN = 1, NOS_FIELD_CLAMP_MAX = 2, NOS_FIELD_EDIT_CONDITION_HIDES = 4 };

/* A field Details shows and levels save, and what Details shows about it besides
   its value (Unreal: the UPROPERTY's meta). */
typedef struct NosField {
    const char* name;
    uint32_t kind;
    /* For NOS_OBJECT (or an array of it): the class the object must have, or
       NULL for any. Unreal: the class in TObjectPtr<ADoor>. */
    const char* object_class;
    /* For NOS_DATA_REF (or an array of it): where the table of the kind of data it
       takes is, there once nos_game_classes has run; NULL there for a kind it
       doesn't list. For NOS_ROW_REF the same for the kind of the table's rows, or
       NULL itself for rows of any kind (Unreal: the RowType meta). */
    const struct NosClass* const* data_kind;
    /* Shown when the mouse is over its name, or NULL. Unreal: ToolTip. */
    const char* tooltip;
    /* NOS_UNIT_*, for a number (or an array of them). Unreal: Units. */
    uint32_t units;
    /* NOS_ASSET_*, for a text (or an array of them). */
    uint32_t asset;
    /* NOS_FIELD_* */
    uint32_t flags;
    /* The least and most Details sets it to, where flags says so. Unreal:
       ClampMin, ClampMax. */
    double clamp_min;
    double clamp_max;
    /* Another bool field that must be true ("!name": false) for this one to be
       edited, or NULL. Unreal: EditCondition. */
    const char* edit_condition;
    /* Shown in Details instead of the name made from `name` (signed_by is shown
       "Signed By"), or NULL. Unreal: DisplayName. */
    const char* display_name;
} NosField;

/* A field's value: `number` for floats and ints, `boolean`, `text`, or for
   NOS_OBJECT `entity` (0 for none; set_field also gives the object's name in
   `text`), or for NOS_DATA_REF `text`, its path in assets/, and for set_field
   `data`, its values (NULL for none), alive until play stops, or for NOS_EVENT_CALL
   `entity`, the object (0 for none), and `text`, the event, or for NOS_ROW_REF `text`,
   the table's path in assets/ (or its name), and `row`, the row's name; for an array,
   its `count` elements at `items`, each a value of the element's kind (what get_field
   gives stays valid until the class's next call). */
typedef struct NosValue {
    double number;
    bool boolean;
    const char* text;
    const struct NosValue* items;
    uint32_t count;
    NosEntity entity;
    const void* data;
    const char* row;
} NosValue;

typedef struct NosApi NosApi;

typedef struct NosContext {
    const NosApi* api;
    void* inner;
} NosContext;

/* The engine's functions, as `group_function` after the groups C++ actors
   have as members (input, world, tags...). The first argument is always the
   context's `inner`. */
struct NosApi {
    uint32_t version;
    /* This actor's object. */
    NosEntity (*self_entity)(void*);

    float (*world_delta_seconds)(void*);
    /* Seconds since play started, not counting those the game was paused. */
    float (*world_time_seconds)(void*);
    /* Pauses the game (its time, physics, sounds but those of a sound group
       that plays while paused, every class's on_tick but those with
       ticks_when_paused, the animations of widgets in the world) or
       lets it go on, from the next frame; over when play stops. A key pressed
       during the pause and still held as it ends goes down for the game then:
       input_release_held_keys keeps it up until it's pressed again. Unreal:
       SetGamePaused, IsGamePaused. */
    void (*world_set_paused)(void*, bool paused);
    bool (*world_is_paused)(void*);
    /* Gravity in metres per second each second along the up axis (below 0
       falls down), from the next physics step until play stops; what isn't a
       number is left out. The one in effect: the level's own, else -9.81.
       Unreal: AWorldSettings::GlobalGravityZ, UWorld::GetGravityZ. */
    void (*world_set_gravity)(void*, float gravity);
    float (*world_gravity)(void*);
    /* How fast the game's time goes, from the next frame until play stops: 1
       as it is, 0.5 half as fast; kept within 0.0001 and 20, what isn't a
       number left out. Unreal: UGameplayStatics::SetGlobalTimeDilation,
       GetGlobalTimeDilation. */
    void (*world_set_time_scale)(void*, float scale);
    float (*world_time_scale)(void*);
    NosEntity (*world_find)(void*, const char* name);
    NosEntity (*world_player_pawn)(void*);
    /* The objects made for Level Settings > Game's rules and HUD classes (else
       the project's) as play started; 0 for none. Unreal:
       UGameplayStatics::GetGameMode, APlayerController::GetHUD. */
    NosEntity (*world_game_rules)(void*);
    NosEntity (*world_hud)(void*);
    /* A level object's name as the Scene lists it (world_find finds it by), into
       `out`, giving its whole length; 0 if it isn't one. Unreal: AActor::GetActorLabel. */
    uint32_t (*world_name_of)(void*, NosEntity object, char* out, uint32_t size);
    /* Opens a level, a file in assets/ (NUL-ended UTF-8, "levels/Hall.level.ron"), at
       the start of the next frame: every object but those kept across levels ends
       and goes, the new level's begin once its files are read. False, and nothing
       changes, if there's no such level. Unreal: UGameplayStatics::OpenLevel. */
    bool (*world_load_level)(void*, const char* path);
    /* The open level's file and the project's start level, in assets/, into `out`
       (each gives its whole length; 0 for none). Unreal:
       UGameplayStatics::GetCurrentLevelName, UGameMapsSettings::GetGameDefaultMap. */
    uint32_t (*world_level)(void*, char* out, uint32_t size);
    uint32_t (*world_start_level)(void*, char* out, uint32_t size);
    /* Ends the game at the end of the frame; in the editor's Play, stops Play.
       Unreal: UKismetSystemLibrary::QuitGame. */
    void (*world_quit)(void*);
    /* An object kept (or not) when another level opens, with what's attached to it
       and the screen's widgets its class made. Unity: DontDestroyOnLoad. */
    void (*world_keep_across_levels)(void*, NosEntity object, bool keep);
    bool (*world_is_kept_across_levels)(void*, NosEntity object);
    /* Whether the open level's files are still being read (its objects haven't
       begun), and how much of them is, 0 to 1. Unreal: IsAsyncLoading,
       GetAsyncLoadPercentage. */
    bool (*world_is_loading_level)(void*);
    float (*world_level_loading_progress)(void*);
    /* What's attached to it is let go of where it is. */
    void (*world_despawn)(void*, NosEntity what);
    /* Puts up to `max` objects with the tag in `out`, in the Outliner's order;
       returns how many there are in all. "Item.Key" matches Item.Key.Red too. */
    uint32_t (*world_all_with_tag)(void*, const char* tag, NosEntity* out, uint32_t max);
    /* Adds the object until play stops; its class's on_begin runs next frame.
       0 if its class isn't known. */
    NosEntity (*world_spawn)(void*, const NosLevelObjectData* data);
    /* Adds the objects of the prefab file `path` (in assets/) with its middle
       at `at` and puts them in `out`, if there are no more than `max`; returns
       how many it made (0 if the file can't be read). With more than `max` it
       makes none and returns how many there are, to ask again with more room. */
    uint32_t (*world_spawn_prefab)(void*, const char* path, NosTransform at, NosEntity* out, uint32_t max);

    bool (*input_is_down)(void*, const char* key);
    bool (*input_just_pressed)(void*, const char* key);
    /* NOS_INPUT_MODE_*; another number is left alone. Keys held count as up
       until pressed again. Unreal: SetInputMode. */
    void (*input_set_mode)(void*, uint32_t mode);
    uint32_t (*input_mode)(void*);
    /* While the mouse is free for widgets. Unreal: bShowMouseCursor. */
    void (*input_set_mouse_cursor_visible)(void*, bool visible);
    bool (*input_is_mouse_cursor_visible)(void*);
    /* Held keys and mouse buttons count as up until pressed again. Unreal:
       FlushPressedKeys. */
    void (*input_release_held_keys)(void*);
    /* Input actions and mapping contexts (Unreal: Enhanced Input). Binds the key
       (by name, or "MouseLeft", "MouseRight", "MouseMiddle") to the action in
       the context, giving `value` while held; false for a key it doesn't know.
       Unreal: UInputMappingContext::MapKey. */
    bool (*input_bind_key)(void*, const char* context, const char* action, const char* key, NosVec3 value);
    /* False if it wasn't bound. Unreal: UnmapKey. */
    bool (*input_unbind_key)(void*, const char* context, const char* action, const char* key);
    /* Unreal: UnmapAllKeysFromAction. */
    void (*input_unbind_action)(void*, const char* context, const char* action);
    /* On, with a priority: its keys aren't lower ones'. With ignore_held_keys,
       a key held now counts in it once pressed again. Unreal: AddMappingContext
       with bIgnoreAllPressedKeysUntilRelease. */
    void (*input_add_context)(void*, const char* context, int32_t priority, bool ignore_held_keys);
    /* Unreal: RemoveMappingContext. */
    void (*input_remove_context)(void*, const char* context);
    /* Unreal: HasMappingContext. */
    bool (*input_has_context)(void*, const char* context);
    /* The held keys' values added up. Unreal: GetActionValue. */
    void (*input_action_value)(void*, const char* action, NosVec3* out);
    /* Every frame it's held; the frame it went down; the frame it went up.
       Unreal: ETriggerEvent Triggered, Started, Completed. */
    bool (*input_is_action_down)(void*, const char* action);
    bool (*input_action_started)(void*, const char* action);
    bool (*input_action_completed)(void*, const char* action);
    /* The keys bound to it in the contexts that are on, highest priority
       first: how many, and key number `index`'s name into `out` (as tags_at).
       Unreal: QueryKeysMappedToAction. */
    uint32_t (*input_key_count_for_action)(void*, const char* action);
    uint32_t (*input_key_for_action)(void*, const char* action, uint32_t index, char* out, uint32_t size);
    /* What the key gives the action in the context while held (the value it
       was bound with) into `out`; false if it isn't bound there. Unreal: the
       key mapping's modifiers (UInputMappingContext::GetMappings). */
    bool (*input_binding_value)(void*, const char* context, const char* action, const char* key, NosVec3* out);
    /* The player's own key for a row: in the context, the action's keys that
       give `value` played as `key` (by name) instead, kept once the player's
       settings are saved. False for a key it doesn't know or an empty context
       or action. Unreal: UEnhancedInputUserSettings::MapPlayerKey. */
    bool (*input_bind_player_key)(void*, const char* context, const char* action, const char* key, NosVec3 value);
    /* The row played as no key; false for an empty context or action. Unreal:
       UnMapPlayerKey. */
    bool (*input_unbind_player_key)(void*, const char* context, const char* action, NosVec3 value);
    /* The row back to the game's keys; false if the player had chosen none.
       Unreal: ResetAllPlayerKeysInRow. */
    bool (*input_reset_player_key)(void*, const char* context, const char* action, NosVec3 value);
    /* Every row back to the game's keys. Unreal: ResetKeyProfileToDefault. */
    void (*input_reset_player_keys)(void*);
    /* Takes the mouse for the game or frees it (the cursor shows), at once; only
       in NOS_INPUT_MODE_GAME. Unreal: FViewport::CaptureMouse, HasMouseCapture. */
    void (*input_set_mouse_captured)(void*, bool captured);
    bool (*input_is_mouse_captured)(void*);
    /* The keys and mouse buttons that went down this frame, keys first, also in
       NOS_INPUT_MODE_WIDGETS (none while a text box has the keys): how many, and
       key number `index`'s name into `out` (as tags_at). Unreal: a focused
       widget's NativeOnKeyDown, BindKey(EKeys::AnyKey). */
    uint32_t (*input_key_count_just_pressed)(void*);
    uint32_t (*input_key_just_pressed)(void*, uint32_t index, char* out, uint32_t size);

    void (*events_send)(void*, NosEntity to, const char* name);
    /* The events an object answers: its class's (NosClass::events), then the
       engine's own for what it is (turn_on, turn_off, toggle; play, stop; show,
       hide); 0 if it's gone. */
    uint32_t (*events_answered_count)(void*, NosEntity of);
    /* Object, index, out, size: the event's name (as tags_at). */
    uint32_t (*events_answered_at)(void*, NosEntity of, uint32_t index, char* out, uint32_t size);

    NosEntity (*sound_play)(void*, const char* sound);
    void (*sound_start)(void*, NosEntity object);
    void (*sound_fade_out)(void*, NosEntity what, float seconds);
    /* The voice, 0 if it doesn't play (no sound, a shape, curve or place it
       doesn't know, NOS_SOUND_ON an object that's gone or removed until Stop). */
    NosEntity (*sound_play_with)(void*, const NosSoundSource* sound, NosSoundPlace place);

    /* Widgets made from code. A new root over the player's view. */
    NosEntity (*widgets_create_on_screen)(void*, int32_t z_order);
    /* A new element (NOS_WIDGET_*) in `parent`, last; 0 if it can't hold one. */
    NosEntity (*widgets_add)(void*, NosEntity parent, uint32_t type, const char* name);
    void (*widgets_remove)(void*, NosEntity element);
    /* `under` itself or the first element in it called `name`; 0 if none. */
    NosEntity (*widgets_find)(void*, NosEntity under, const char* name);
    void (*widgets_set_text)(void*, NosEntity element, const char* text);
    void (*widgets_set_visible)(void*, NosEntity element, bool visible);
    void (*widgets_set_colour)(void*, NosEntity element, NosColour colour);
    void (*widgets_set_image)(void*, NosEntity element, const char* image);
    void (*widgets_set_progress)(void*, NosEntity element, float value);
    /* NOS_ANCHOR_*. */
    void (*widgets_set_anchor)(void*, NosEntity element, uint32_t anchor);
    /* Design pixels (of a 480-line picture; on a panel, its own pixels). */
    void (*widgets_set_position)(void*, NosEntity element, float x, float y);
    /* 0 for as big as what it holds. */
    void (*widgets_set_size)(void*, NosEntity element, float width, float height);
    /* NOS_ALIGN_*. */
    void (*widgets_set_alignment)(void*, NosEntity element, uint32_t across, uint32_t down);
    void (*widgets_set_padding)(void*, NosEntity element, float left, float top, float right, float bottom);
    void (*widgets_set_gap)(void*, NosEntity element, float across, float down);
    void (*widgets_set_columns)(void*, NosEntity element, uint32_t columns);
    /* A font file in assets/ ("" for the engine's own), its size (0 keeps it). */
    void (*widgets_set_font)(void*, NosEntity element, const char* font, float size);
    /* Alpha 0 takes it away. */
    void (*widgets_set_shadow)(void*, NosEntity element, float x, float y, NosColour colour);
    /* NOS_ALIGN_*: where a text's lines are in a box wider than they are. */
    void (*widgets_set_text_alignment)(void*, NosEntity element, uint32_t align);
    /* The class's on_clicked gets the button each time it's clicked; false if
       it isn't a button. */
    bool (*widgets_on_clicked)(void*, NosEntity button);
    /* A new root on a Panel placed in the level, in its own pixels; 0 if it isn't one. */
    NosEntity (*widgets_create_on_panel)(void*, NosEntity panel);
    /* A new root over a placed Security Camera's picture; 0 if it isn't one. */
    NosEntity (*widgets_create_on_camera)(void*, NosEntity camera);
    /* The pointer for panels along the line, this frame, leaving out this actor
       and `ignore`; the Panel it's on, 0 if none. */
    NosEntity (*widgets_aim_pointer)(void*, NosVec3 start, NosVec3 end, const NosEntity* ignore,
                                     uint32_t ignore_count);
    /* Its button down and up, like the mouse's left button. */
    void (*widgets_press_pointer)(void*);
    void (*widgets_release_pointer)(void*);
    /* An edge round a text's letters, size design pixels thick; 0 or alpha 0 takes it away. */
    void (*widgets_set_outline)(void*, NosEntity element, float size, NosColour colour);
    /* The edge of a box, button, check box or text box. */
    void (*widgets_set_edge)(void*, NosEntity element, float width, NosColour colour);
    void (*widgets_set_corners)(void*, NosEntity element, float radius);
    void (*widgets_set_button_colours)(void*, NosEntity button, NosColour normal, NosColour hovered,
                                       NosColour pressed);
    void (*widgets_set_checked)(void*, NosEntity check_box, bool checked);
    bool (*widgets_is_checked)(void*, NosEntity check_box);
    /* Whether the mouse is over the element (its box, shown, on its widget's
       picture). Unreal: UWidget::IsHovered. */
    bool (*widgets_is_hovered)(void*, NosEntity element);
    void (*widgets_set_value)(void*, NosEntity slider, float value);
    /* A slider's value or a progress bar's; 0 for anything else. */
    float (*widgets_value)(void*, NosEntity element);
    void (*widgets_set_range)(void*, NosEntity slider, float min, float max, float step);
    void (*widgets_set_hint)(void*, NosEntity text_box, const char* hint);
    void (*widgets_set_max_length)(void*, NosEntity text_box, uint32_t letters);
    /* Copies a text's or text box's writing into out (size bytes with the NUL),
       cut if it doesn't fit; gives its whole length in bytes without the NUL.
       A cut may split a UTF-8 letter: if the length is size or more, call again
       with a buffer of length + 1. */
    uint32_t (*widgets_text)(void*, NosEntity element, char* out, uint32_t size);
    /* The class's on_changed gets the control's changes of kind `what`
       (NOS_CHANGED_* or NOS_COMMITTED_TEXT); false if it isn't that kind's
       control (a check box for NOS_CHANGED_CHECKED, a slider for _VALUE, a text
       box for _TEXT and NOS_COMMITTED_TEXT). */
    bool (*widgets_on_changed)(void*, NosEntity control, uint32_t what);
    void (*widgets_set_opacity)(void*, NosEntity element, float opacity);
    void (*widgets_set_translation)(void*, NosEntity element, float x, float y);
    void (*widgets_play_blink)(void*, NosEntity element, float every, float shown);
    /* NOS_EASE_*. */
    void (*widgets_play_fade)(void*, NosEntity element, float from, float to, float seconds, uint32_t ease);
    void (*widgets_play_move)(void*, NosEntity element, float from_x, float from_y, float to_x, float to_y,
                              float seconds, uint32_t ease);
    void (*widgets_stop_animations)(void*, NosEntity element);
    bool (*widgets_is_animating)(void*, NosEntity element);
    /* A 3D model in a NOS_WIDGET_MODEL element, in a small scene of its own. */
    void (*widgets_set_model)(void*, NosEntity element, const char* model);
    void (*widgets_set_model_animation)(void*, NosEntity element, const char* clip);
    void (*widgets_set_model_turn)(void*, NosEntity element, float yaw, float pitch, float roll);
    /* Yaw (x), pitch (y) and roll (z) in degrees; 0 for anything else. */
    NosVec3 (*widgets_model_turn)(void*, NosEntity element);
    void (*widgets_turn_model)(void*, NosEntity element, float yaw, float pitch, float roll);
    void (*widgets_set_model_spin)(void*, NosEntity element, float degrees_per_second);
    void (*widgets_set_model_zoom)(void*, NosEntity element, float zoom);
    float (*widgets_model_zoom)(void*, NosEntity element);
    /* Degrees around it and above it, and the lens's across the shorter side. */
    void (*widgets_set_model_view)(void*, NosEntity element, float around, float above, float lens);
    /* direction as the viewer sees it: x to the right, y up, z towards them. */
    void (*widgets_set_model_light)(void*, NosEntity element, NosVec3 direction, NosColour colour,
                                    float strength, float ambient);
    /* How fast dragging turns it and the wheel zooms it; 0 for not at all. */
    void (*widgets_set_model_mouse)(void*, NosEntity element, float turning, float zooming);
    void (*widgets_set_model_limits)(void*, NosEntity element, float min_pitch, float max_pitch, float min_zoom,
                                     float max_zoom);

    /* Fills `out` (may be NULL); false if the object is gone. */
    bool (*transform_get_of)(void*, NosEntity of, NosTransform* out);
    bool (*transform_set_of)(void*, NosEntity of, NosTransform transform);
    /* Puts an object somewhere else at once, with what physics or its own
       movement moves; `keep_velocity`, or it stands still (put
       somewhere in its on_begin, without its start speed either). False if it's
       gone, or `to` has a number that isn't one (NaN, infinite). */
    bool (*transform_teleport)(void*, NosEntity of, NosTransform to, bool keep_velocity);
    float (*transform_distance_to)(void*, NosEntity to);
    /* The box its meshes fill; fills `out` (may be NULL), false if it has none. */
    bool (*transform_bounds_of)(void*, NosEntity of, NosBounds* out);
    /* Moves and turns `child` with `parent`, `offset` from it, until detached
       or play stops. */
    void (*transform_attach)(void*, NosEntity child, NosEntity parent, NosTransform offset);
    void (*transform_detach)(void*, NosEntity child);
    /* The same at `point` of `parent`, a bone or empty of its model or a point added
       to it in the editor by its name ("" for the object itself), `offset` from it in metres, or keeping its
       place, turn or size as `rules` say. False if it wasn't attached. Unreal:
       AttachToActor with a SocketName and FAttachmentTransformRules. */
    bool (*transform_attach_to)(void*, NosEntity child, NosEntity parent, const char* point,
                                NosTransform offset, NosAttachRules rules);
    /* The points of `of`'s model: how many, and the name of number `index` into
       `out` (as tags_at). Unreal: GetAllSocketNames. */
    uint32_t (*transform_attach_point_count)(void*, NosEntity of);
    uint32_t (*transform_attach_point_at)(void*, NosEntity of, uint32_t index, char* out, uint32_t size);
    /* Where a point is in the world; fills `out` (may be NULL), false if there's
       none. Unreal: GetSocketTransform. */
    bool (*transform_attach_point)(void*, NosEntity of, const char* point, NosTransform* out);
    /* What it's attached to, 0 for nothing. Unreal: GetAttachParentActor. */
    NosEntity (*transform_attach_parent)(void*, NosEntity child);
    /* What's attached to it: puts up to `max` in `out` and returns how many there
       are in all. Unreal: GetAttachedActors. */
    uint32_t (*transform_attached_to)(void*, NosEntity parent, NosEntity* out, uint32_t max);
    /* Lets an attached `child` catch up with its place: each speed is the share
       of the way it closes a second (1 - e^(-speed * seconds)); 0 keeps it in
       its place at once (the default). Until play stops. Unreal:
       USpringArmComponent::CameraLagSpeed, CameraRotationLagSpeed. */
    void (*transform_set_attach_lag)(void*, NosEntity child, float location_speed, float rotation_speed);

    /* Tags: "Item.Key" matches Item.Key.Red too. */
    bool (*tags_has)(void*, NosEntity of, const char* tag);
    uint32_t (*tags_count)(void*, NosEntity of);
    /* Copies tag `index` into `out` (`size` bytes with the NUL), cut if it doesn't
       fit; returns its whole length without the NUL, 0 if there's none. */
    uint32_t (*tags_at)(void*, NosEntity of, uint32_t index, char* out, uint32_t size);
    /* Until play stops. */
    void (*tags_add)(void*, NosEntity of, const char* tag);
    void (*tags_remove)(void*, NosEntity of, const char* tag);

    /* The solid objects in a box, leaving out this actor and `ignore_count`
       objects at `ignore`, nearest first; puts up to `max` in `out` and returns
       how many there are in all. */
    uint32_t (*physics_overlap_box)(void*, NosVec3 center, NosVec3 half_size, NosQuat rotation,
                                    const NosEntity* ignore, uint32_t ignore_count, NosEntity* out,
                                    uint32_t max);
    /* Not colliding: walked through and missed by rays, until play stops. */
    void (*physics_set_collision_enabled)(void*, NosEntity of, bool enabled);
    /* The first solid thing on the line from `start` to `end`, leaving out this
       actor and `ignore_count` objects at `ignore`; fills `out` (may be NULL)
       and returns true if it hit. Unreal: LineTraceSingleByChannel. */
    bool (*physics_cast_ray)(void*, NosVec3 start, NosVec3 end, const NosEntity* ignore,
                             uint32_t ignore_count, NosHit* out);
    /* As physics_cast_ray, a ray of the kind `kind` ("Sight", "Camera" or one of
       Project Settings > Collision; NULL or "" for Sight): what blocks that
       kind stops it. */
    bool (*physics_cast_ray_of_kind)(void*, NosVec3 start, NosVec3 end, const char* kind,
                                     const NosEntity* ignore, uint32_t ignore_count, NosHit* out);
    /* Its collision filter by name ("Default", "Custom", a built-in one or the
       game's) until play stops; an unknown name is left out. Unreal:
       SetCollisionProfileName. */
    void (*physics_set_collision_filter)(void*, NosEntity of, const char* filter);
    /* The name of the filter it collides as, copied into `out` (`size` bytes
       with the NUL, cut if it doesn't fit); returns its whole length. */
    uint32_t (*physics_collision_filter_of)(void*, NosEntity of, char* out, uint32_t size);
    /* Makes its filter Custom with `response` (NOS_RESPONSE_*) to the object or
       ray kind `kind`, until play stops. Unreal: SetCollisionResponseToChannel. */
    void (*physics_set_collision_response)(void*, NosEntity of, const char* kind, uint32_t response);
    /* A NOS_RESPONSE_*; NOS_RESPONSE_IGNORE for a kind there's none of. */
    uint32_t (*physics_collision_response_of)(void*, NosEntity of, const char* kind);
    /* Whether it sets off volumes, until play stops. Unreal: SetGenerateOverlapEvents. */
    void (*physics_set_overlap_events)(void*, NosEntity of, bool on);
    bool (*physics_overlap_events_of)(void*, NosEntity of);
    /* Whether its class hears its hits, until play stops. Unreal:
       SetNotifyRigidBodyCollision. */
    void (*physics_set_hit_events)(void*, NosEntity of, bool on);
    bool (*physics_hit_events_of)(void*, NosEntity of);
    /* Gives `of` a collision volume, or changes its one, until play stops; an
       unknown shape is left alone. Unreal: adding a UBoxComponent. */
    void (*physics_set_volume)(void*, NosEntity of, const NosVolume* volume);
    /* Unreal: DestroyComponent. */
    void (*physics_remove_volume)(void*, NosEntity of);
    /* What is in the volume of `of`, in the order it came in; puts up to `max`
       in `out` and returns how many there are in all. Unreal: GetOverlappingActors. */
    uint32_t (*physics_overlapping_of)(void*, NosEntity of, NosEntity* out, uint32_t max);
    /* `other` is in the volume of `of`. Unreal: IsOverlappingActor. */
    bool (*physics_is_overlapping_of)(void*, NosEntity of, NosEntity other);
    /* Pushes an object that simulates physics, in the world's directions;
       each returns false (and warns once) for one that doesn't. A force
       (newtons; an acceleration with accel_change) and a torque (newton-metres)
       last this frame; an impulse (newton-seconds; a change of speed with
       velocity_change) is given once. Unreal: UPrimitiveComponent::AddForce,
       AddForceAtLocation, AddImpulse, AddImpulseAtLocation, AddTorqueInRadians. */
    bool (*physics_add_force)(void*, NosEntity of, NosVec3 force, bool accel_change);
    bool (*physics_add_force_at)(void*, NosEntity of, NosVec3 force, NosVec3 at);
    bool (*physics_add_impulse)(void*, NosEntity of, NosVec3 impulse, bool velocity_change);
    bool (*physics_add_impulse_at)(void*, NosEntity of, NosVec3 impulse, NosVec3 at);
    bool (*physics_add_torque)(void*, NosEntity of, NosVec3 torque, bool accel_change);
    /* Metres per second. Unreal: SetPhysicsLinearVelocity. */
    bool (*physics_set_velocity)(void*, NosEntity of, NosVec3 velocity);
    /* 0 for one that doesn't simulate physics. Unreal: GetPhysicsLinearVelocity. */
    NosVec3 (*physics_velocity)(void*, NosEntity of);
    /* Unreal: IsSimulatingPhysics. */
    bool (*physics_is_simulating)(void*, NosEntity of);
    /* On: it falls and tumbles from where it is, standing still, let go of first if
       it was attached. Off: it stays where it is, solid. Until play stops. False if
       it's gone or can't be on (Static, a character, no shape). Unreal:
       SetSimulatePhysics. */
    bool (*physics_set_simulating)(void*, NosEntity of, bool on);

    /* Where the player's view is and the way it faces. */
    NosTransform (*camera_view_point)(void*);
    /* The player's camera, to attach things to; 0 if there's none. */
    NosEntity (*camera_object)(void*);
    /* The root of the arm the view is on, to attach things to: at the player's
       eyes, turned where they look, in first and third person; 0 if there's no
       player. Unreal: the character's USpringArmComponent itself. */
    NosEntity (*camera_arm_object)(void*);
    /* How far behind the player's eyes the view is, in metres: 0 is first
       person; below 0 counts as 0. Unreal: USpringArmComponent::TargetArmLength. */
    void (*camera_set_arm_length)(void*, float metres);
    float (*camera_arm_length)(void*);
    /* How far down and up the player can look, in radians (down below 0),
       within straight down and up; where they look now is brought within.
       -89.9 to 89.9 degrees unless set. Unreal: APlayerCameraManager::ViewPitchMin,
       ViewPitchMax. */
    void (*camera_set_view_pitch_limits)(void*, float min, float max);
    float (*camera_view_pitch_min)(void*);
    float (*camera_view_pitch_max)(void*);

    /* Lights. Gives `of` a spot light drawn per pixel, along its -Z, until play
       stops (one is drawn at a time); false if it's gone or already a light.
       Unreal: AddComponentByClass with a USpotLightComponent. */
    bool (*light_add_spot_light)(void*, NosEntity of);
    /* The setters last until play stops and give false if `of` isn't a light.
       The level's Directional Light and Ambient Light are lights too: shown,
       intensity and colour, and the Directional Light's shadows and fog glow.
       Off or on again, keeping its settings. Unreal: SetVisibility. */
    bool (*light_set_visible)(void*, NosEntity of, bool visible);
    bool (*light_is_visible)(void*, NosEntity of);
    /* 0 or more; the getter gives 0 if it isn't a light. Unreal: SetIntensity. */
    bool (*light_set_intensity)(void*, NosEntity of, float intensity);
    float (*light_intensity)(void*, NosEntity of);
    /* Alpha left out; the getter gives transparent black if it isn't a light.
       Unreal: SetLightColor. */
    bool (*light_set_colour)(void*, NosEntity of, NosColour colour);
    NosColour (*light_colour)(void*, NosEntity of);
    /* Metres it reaches, 0.01 or more. Unreal: SetAttenuationRadius. */
    bool (*light_set_range)(void*, NosEntity of, float metres);
    float (*light_range)(void*, NosEntity of);
    /* A spot light's degrees from its middle to its edge, 0 to 89; false and 0
       for any other light. Unreal: SetOuterConeAngle. */
    bool (*light_set_cone_angle)(void*, NosEntity of, float degrees);
    float (*light_cone_angle)(void*, NosEntity of);
    /* Whether things cast shadows in its light (every light does unless set
       otherwise): in real time when lit per pixel, a tube light's from its
       middle; baked shadows (per vertex, and per pixel in lightmaps) stay as
       baked. The getter gives false if it isn't a light. Unreal:
       SetCastShadows. */
    bool (*light_set_cast_shadows)(void*, NosEntity of, bool on);
    bool (*light_casts_shadows)(void*, NosEntity of);
    /* How much its light shows in volumetric fog (lit per pixel), as a share of
       what it'd be: 0 none, 1 as it is, at most 100. The getter gives 0 if it
       isn't a light. Unreal: SetVolumetricScatteringIntensity. */
    bool (*light_set_fog_glow)(void*, NosEntity of, float share);
    float (*light_fog_glow)(void*, NosEntity of);
    /* Whether its light fades evenly to its range, when lit per pixel, instead
       of as a real lamp's, which is very bright close by; until play stops.
       Unreal: SetUseInverseSquaredFalloff, turned off. */
    bool (*light_set_fades_evenly)(void*, NosEntity of, bool on);
    bool (*light_fades_evenly)(void*, NosEntity of);
    /* How fast its light dies off towards its reach where it fades evenly (lit
       per vertex always, per pixel with light_set_fades_evenly): 0.5 (slowly)
       to 16 (at once), 2 until set (NaN as 2). The getter gives 0 if it isn't a
       light. Unreal: SetLightFalloffExponent. */
    bool (*light_set_fade_curve)(void*, NosEntity of, float curve);
    float (*light_fade_curve)(void*, NosEntity of);
    /* Its shiny spots, lit per pixel: 0 none, 1 as a real light's until set
       (NaN as 1), at most 2. The getter gives 0 if it isn't a light. Unreal:
       SetSpecularScale. */
    bool (*light_set_shine)(void*, NosEntity of, float share);
    float (*light_shine)(void*, NosEntity of);
    /* How much of a placed light's light comes back from what it lights: 0
       none, 1 until set (NaN as 1), at most 6. While playing, per pixel and of
       a point light; a baked light's (per vertex or in lightmaps) stays as
       baked. False and 0 for one from
       light_add_spot_light and what isn't a light. Unreal:
       SetIndirectLightingIntensity. */
    bool (*light_set_bounce)(void*, NosEntity of, float share);
    float (*light_bounce)(void*, NosEntity of);
    /* How big what shines is, lit per pixel: metres across, 0 (a point) until
       set (NaN as 0), at most 2. Bigger has softer shadow edges and wider shiny
       spots; its shadows in volumetric fog don't soften. The getter gives 0 if
       it isn't a light. Unreal: SetSourceRadius, half of it. */
    bool (*light_set_bulb_size)(void*, NosEntity of, float metres);
    float (*light_bulb_size)(void*, NosEntity of);
    /* Where its shadows are looked up, lit per pixel: metres towards the light,
       0 to 0.5; 0.04 until set, a spot light's 0.02 (NaN as that). More against
       speckles, less where shadows don't touch what casts them; moves its
       shadows in volumetric fog too. The getter gives 0 if it isn't a light.
       Unreal: SetShadowBias. */
    bool (*light_set_shadow_offset)(void*, NosEntity of, float metres);
    float (*light_shadow_offset)(void*, NosEntity of);
    /* The same off the surface the way it faces, in shadow map pixels from
       corner to corner (1.4 of their sides), 0 to 10; 1 until set, a spot
       light's 1.8 (NaN as that). Against stripes where its light only grazes a
       surface; does nothing in volumetric fog. Unreal: SetShadowSlopeBias. */
    bool (*light_set_shadow_offset_on_slopes)(void*, NosEntity of, float pixels);
    float (*light_shadow_offset_on_slopes)(void*, NosEntity of);
    /* Whether its shadows cut its light in volumetric fog (on until set); off
       saves time where nobody sees it. The getter gives false if it isn't a
       light. Unreal: SetCastVolumetricShadow. */
    bool (*light_set_shadows_in_fog)(void*, NosEntity of, bool on);
    bool (*light_shadows_in_fog)(void*, NosEntity of);
    /* Its Warmth in kelvin, 1000 (deep orange) to 15000 (blue), 6500 white
       until set (NaN as 6500): its colour once light_set_colour_from_warmth is
       on. The getter gives 0 if it isn't a light. Unreal: SetTemperature. */
    bool (*light_set_warmth)(void*, NosEntity of, float kelvin);
    float (*light_warmth)(void*, NosEntity of);
    /* Whether it shines its colour times its Warmth's colour, or its colour
       alone; both lighting methods. Unreal: SetUseTemperature. */
    bool (*light_set_colour_from_warmth)(void*, NosEntity of, bool on);
    bool (*light_colour_from_warmth)(void*, NosEntity of);
    /* The Light groups it's in, 1, 2 and 3 (only 1 until set): it lights only
       objects that share one with it (rendering_set_light_groups), in both
       lighting methods. Others still stop its light, leaving a shadow. A baked
       light's stays as baked, per vertex and per pixel in lightmaps. False if
       it isn't a light. Unreal:
       ULightComponent::SetLightingChannels. */
    bool (*light_set_groups)(void*, NosEntity of, bool one, bool two, bool three);
    /* In group 1, 2 or 3; false for any other number. Unreal: LightingChannels. */
    bool (*light_in_group)(void*, NosEntity of, int32_t group);
    /* A point light's tube, metres along its X axis, 0 (a bulb) to 50; false
       and 0 for any other light. Unreal: SetSourceLength. */
    bool (*light_set_tube_length)(void*, NosEntity of, float metres);
    float (*light_tube_length)(void*, NosEntity of);
    /* Its Mobility: 0 Dynamic, 1 Baked, 2 Both; 0 for what isn't a placed lamp
       or Directional Light. A Directional Light's as it's lit: 0 while a Sky's
       time of day moves it. A Baked light can't be changed or moved by game code:
       its light_set_ functions (but light_set_visible), transform_set_of (to
       another place), transform_teleport and transform_attach_to give false and
       warn once. Unreal: USceneComponent::Mobility. */
    uint32_t (*light_mobility)(void*, NosEntity of);

    /* The time of day in hours, 0 to 24 (more or less goes round), until play
       stops: the sky, sun or moon, ambient light, fog and clouds of that time.
       Baked light stays as baked (per vertex, and per pixel in lightmaps).
       False if the level has no Sky
       or it isn't a number. How fast time goes by is the game's. Unreal: the
       directional light's SetActorRotation with the sky following it. */
    bool (*sky_set_time_of_day)(void*, float hours);
    /* -1 if the sky has none, or there's no Sky. */
    float (*sky_time_of_day)(void*);
    /* How hard the wind blows, 0 (still air) to 10, until play stops (Level
       Settings > Wind strength): 1 is an ordinary wind, 3 a storm. What's set to
       sway leans and swings as much more. Unreal: SetStrength on a wind
       directional source. */
    void (*sky_set_wind_strength)(void*, float strength);
    float (*sky_wind_strength)(void*);
    /* Where it blows to, in the world, until play stops; only its way along the
       ground counts. False, and nothing changes, if it has none (zero, straight
       up) or isn't numbers. Unreal: SetActorRotation of the wind directional
       source. */
    bool (*sky_set_wind_direction)(void*, NosVec3 towards);
    /* A unit vector along the ground. */
    NosVec3 (*sky_wind_direction)(void*);

    /* How surfaces are drawn (0 lit, 1 unlit, 2 wireframe, 3 lit wireframe,
       4 lighting only, 5 light complexity, 6 collision, 7 vertex colours,
       8 baked lighting, 9 lightmap texels), until play stops; an unknown one is
       left alone. */
    void (*screen_set_draw_mode)(void*, uint32_t mode);
    uint32_t (*screen_draw_mode)(void*);
    /* Whether 0 fog, 1 the sky or 2 particles are drawn and 3 things sway in
       the wind, until play stops. */
    void (*screen_set_show_flag)(void*, uint32_t flag, bool on);
    bool (*screen_show_flag)(void*, uint32_t flag);
    /* A shader file in the game's assets run over a camera's picture (the
       player's view or a placed Camera), mixed in by weight 0 to 1. */
    bool (*screen_add_effect)(void*, NosEntity camera, const char* shader, float weight);
    bool (*screen_remove_effect)(void*, NosEntity camera, const char* shader);
    /* An f32 in the shader's Settings struct. */
    bool (*screen_set_effect_value)(void*, NosEntity camera, const char* shader, const char* name, float value);
    float (*screen_effect_value)(void*, NosEntity camera, const char* shader, const char* name);
    /* A vec2<f32> to vec4<f32> in the shader's Settings struct (as many numbers
       as it has); one marked // colour takes r, g, b, a as a colour picker
       shows them (sRGB). */
    bool (*screen_set_effect_vector)(void*, NosEntity camera, const char* shader, const char* name, NosVec4 value);
    NosVec4 (*screen_effect_vector)(void*, NosEntity camera, const char* shader, const char* name);
    /* How a camera's picture is made of its light, over the Effect Volumes'
       until reset or play stops (counts lit per pixel):
       0 exposure (stops, -8 to 8), 1 toe and 2 shoulder of the tone curve
       (0 to 1), 3 bloom (0 to 4), 4 the brightness bloom starts from (0 to 8),
       5 ambient occlusion (0 to 4), 6 its radius (metres, 0.05 to 5),
       7 volumetric fog (the share of light lost in a metre, 0 to 1), 8 its
       brightness (0 to 1), 9 its scattering (-0.9 to 0.9), 10 how far from the
       eye it's worked out (metres, 1 to 500), 11 how much of the baked light
       (the light probes') it shows (0 to 8).
       False for an unknown setting, not a camera, or not a number. Unreal: a
       camera's PostProcessSettings. */
    bool (*screen_set_picture_value)(void*, NosEntity camera, uint32_t setting, float value);
    bool (*screen_reset_picture_value)(void*, NosEntity camera, uint32_t setting);
    /* As the camera's picture has it where it is now: its own, else the Effect
       Volumes' and the level's (but the level's exposure isn't in a placed
       Camera's picture: the TV showing it gets it); 0 if not a camera. */
    float (*screen_picture_value)(void*, NosEntity camera, uint32_t setting);

    /* 0 info, 1 warning, 2 error; with the actor's name. */
    void (*log_write)(void*, uint32_t level, const char* message);

    /* This frame only: adds `direction` times `scale` to what the pawn walks
       (1 is full speed). Unreal: AddMovementInput. */
    void (*motion_add_input)(void*, NosVec3 direction, float scale);
    /* Where this pawn looks: its yaw, then its pitch; identity if it isn't a
       pawn. Unreal: GetControlRotation. */
    NosQuat (*motion_control_rotation)(void*);
    /* Turns where this pawn looks right (above 0) or left by `radians`.
       Unreal: AddControllerYawInput (degrees there). */
    void (*motion_add_yaw_input)(void*, float radians);
    /* Turns it up (above 0) or down, within the player's view pitch limits.
       Unreal: AddControllerPitchInput. */
    void (*motion_add_pitch_input)(void*, float radians);
    /* Sends this character to a place, until within `within` metres across;
       returns NOS_MOVE_FAILED, NOS_MOVE_AT_GOAL or NOS_MOVE_DONE, and the class's
       on_move_done says how it ended. Unreal: MoveToLocation. */
    uint32_t (*nav_move_to)(void*, NosVec3 place, float within);
    /* The same toward an object, following it. Unreal: MoveToActor. */
    uint32_t (*nav_move_to_object)(void*, NosEntity goal, float within);
    /* Ends the move under way (on_move_done with NOS_MOVE_STOPPED). Unreal: StopMovement. */
    void (*nav_stop)(void*);
    /* The shortest way from `from` to `to` across the level's navigation mesh:
       where it starts on it, each corner, where it ends, put in `out` if they fit
       in `max` (else none are); returns how many there are, 0 if there's no mesh
       (or it's still being built), either is off it, or there's no way. Unreal:
       FindPathToLocationSynchronously. */
    uint32_t (*nav_find_path)(void*, NosVec3 from, NosVec3 to, NosVec3* out, uint32_t max);
    /* The nearest place on the mesh to `point` within `extent` each way (half a
       box's size; 0 for 0.5, 2.5, 0.5 m); fills `out` (may be NULL), false if
       there's none. Unreal: ProjectPointToNavigation. */
    bool (*nav_project_point)(void*, NosVec3 point, NosVec3 extent, NosVec3* out);
    /* A random place on the mesh that can be walked to from `origin`, at most
       `radius` from it across; fills `out` (may be NULL), false if there's none.
       Unreal: GetRandomReachablePointInRadius. */
    bool (*nav_random_point)(void*, NosVec3 origin, float radius, NosVec3* out);
    /* Whether the level has Navigation Bounds whose mesh isn't built yet. Unreal:
       IsNavigationBeingBuilt. */
    bool (*nav_is_building)(void*);
    /* Sets whether the navigation mesh is built round `of` (an object or a
       component, and what's on it); while playing a change has it built again.
       False if `of` is gone. Unreal: SetCanEverAffectNavigation. */
    bool (*nav_set_affects_navigation)(void*, NosEntity of, bool on);
    /* Whether its own setting has the mesh built round `of`; false if it's gone.
       Unreal: CanEverAffectNavigation. */
    bool (*nav_affects_navigation)(void*, NosEntity of);
    /* Pauses this character's move under way: it stands (not counted as blocked)
       until nav_resume, nav_stop or a new move. False if there's none. Unreal:
       PauseMove. */
    bool (*nav_pause)(void*);
    /* Goes on with the move nav_pause paused; false if there's none. Unreal: ResumeMove. */
    bool (*nav_resume)(void*);
    /* NOS_MOVE_IDLE (no move), _WAITING (for the mesh to be built), _PAUSED or
       _MOVING. Unreal: GetMoveStatus. */
    uint32_t (*nav_move_status)(void*);
    /* Sets whether `of` is a Navigation Link: moves that come to it tell their
       class (on_move_reached_link). False if `of` is gone. Unreal: a Nav Link
       Proxy's smart link, a door's nav area. */
    bool (*nav_set_navigation_link)(void*, NosEntity of, bool on);
    /* Whether `of` is a Navigation Link; false if it's gone. */
    bool (*nav_is_navigation_link)(void*, NosEntity of);
    /* The Navigation Links the way from `from` to `to` goes through, in order, put
       in `out` if they fit in `max` (else none are); returns how many there are.
       Along nav_find_path's way, straight without Navigation Bounds. Unreal: a
       path's custom links (FNavPathPoint::CustomNavLinkId). */
    uint32_t (*nav_links_on_path)(void*, NosVec3 from, NosVec3 to, NosEntity* out, uint32_t max);
    /* A character's walking speed, metres per second; 0 if `of` isn't one.
       Unreal: GetCharacterMovement()->MaxWalkSpeed. */
    float (*movement_max_walk_speed_of)(void*, NosEntity of);
    /* Returns false if `of` isn't a character. */
    bool (*movement_set_max_walk_speed_of)(void*, NosEntity of, float speed);
    /* How fast and which way a character went in its last movement, m/s, as far
       as it got; zero if `of` isn't one. Unreal: AActor::GetVelocity. */
    NosVec3 (*movement_velocity_of)(void*, NosEntity of);
    /* Jumps in this frame's movement if it stands on something. Unreal: ACharacter::Jump. */
    void (*movement_jump)(void*);
    /* Takes back a jump not made yet. Unreal: ACharacter::StopJumping. */
    void (*movement_stop_jumping)(void*);
    /* Turns to face the way it walks, or else the way it looks. Unreal:
       bOrientRotationToMovement (bUseControllerRotationYaw when off). */
    void (*movement_set_orient_to_movement)(void*, bool on);
    bool (*movement_orient_to_movement)(void*);
    /* Nothing solid between this pawn's eyes and `target` (its eyes, or else its
       middle), leaving out the two; false if it's gone. Unreal: LineOfSightTo. */
    bool (*sight_has_line_to)(void*, NosEntity target);
    /* The same from `from`, such as a camera. Unreal: LineOfSightTo's ViewPoint. */
    bool (*sight_has_line_from)(void*, NosVec3 from, NosEntity target);
    /* A 3D camera drew the object in the last `within` seconds; false if it's
       gone. Unreal: WasRecentlyRendered(Tolerance). */
    bool (*rendering_was_drawn_of)(void*, NosEntity of, float within);
    /* Whether the object stops lights' light, leaving a shadow (its meshes and
       what's attached to it), until play stops; every object does but the
       Player's stand-in body unless set. False if it's gone. Unreal:
       UPrimitiveComponent::SetCastShadow / CastShadow. */
    bool (*rendering_set_cast_shadows)(void*, NosEntity of, bool on);
    bool (*rendering_casts_shadows)(void*, NosEntity of);
    /* Shown or hidden, also what's attached to it if `with_attached`, until play
       stops; hidden it's still solid, moves and sounds. False if it's gone.
       Unreal: SetActorHiddenInGame / IsHidden. */
    bool (*rendering_set_visible)(void*, NosEntity of, bool visible, bool with_attached);
    bool (*rendering_is_visible)(void*, NosEntity of);
    /* The Light groups the object is in with its parts, 1, 2 and 3 (only 1 until
       set), until play stops: only lights that share one with it light it
       (light_set_groups); the sun and the light from all around always do, and
       lit per vertex the light surfaces near it give back, whatever lit them.
       What's attached to it has its own. False if it's gone. Unreal:
       UPrimitiveComponent::SetLightingChannels. */
    bool (*rendering_set_light_groups)(void*, NosEntity of, bool one, bool two, bool three);
    /* In group 1, 2 or 3; false for any other number. Unreal: LightingChannels. */
    bool (*rendering_in_light_group)(void*, NosEntity of, int32_t group);
    /* Shows the material file `material` (.material.ron in assets/; "" its own
       again) in a slot of the object (a part stands for its object), until play
       stops: `slot` the name of a material its model has from Blender, "Material"
       for a shape's, "" every slot it has (before its model is there: each as it
       comes). False if it's gone or `material` isn't a material's file. Unreal:
       UPrimitiveComponent::SetMaterialByName. */
    bool (*rendering_set_material)(void*, NosEntity of, const char* slot, const char* material);
    /* Copies the material file shown in a slot ("" for its own) into `out` (`size`
       bytes with the NUL), cut if it doesn't fit; returns its whole length without
       the NUL. Unreal: GetMaterialByName. */
    uint32_t (*rendering_material_of)(void*, NosEntity of, const char* slot, char* out, uint32_t size);
    /* Copies the name of slot `index` (in the order of its parts) into `out` as
       above; 0 past the last, or until its model is there. Unreal:
       GetMaterialSlotNames. */
    uint32_t (*rendering_material_slot_at)(void*, NosEntity of, uint32_t index, char* out, uint32_t size);
    /* Sets the number parameter `name` (Glow, Roughness, Metal) of the material file
       a slot of the object shows, for that object alone (its own copy; the others
       untouched) until play stops or the slot is given another material: `slot` ""
       for every slot whose material has it. A Glow of 0 is no glow. False if it's
       gone, the slot shows its own material, or the material has no such
       parameter for a number. Unreal:
       UMaterialInstanceDynamic::SetScalarParameterValue. */
    bool (*rendering_set_material_number)(void*, NosEntity of, const char* slot, const char* name, float value);
    /* The number as it is for that object; 0 if it has none. Unreal:
       GetScalarParameterValue. */
    float (*rendering_material_number)(void*, NosEntity of, const char* slot, const char* name);
    /* A colour parameter (Colour; Tiling and Moves take r and g) as above.
       Unreal: SetVectorParameterValue. */
    bool (*rendering_set_material_colour)(void*, NosEntity of, const char* slot, const char* name, NosColour colour);
    /* All 0 if it has none. Unreal: GetVectorParameterValue. */
    NosColour (*rendering_material_colour)(void*, NosEntity of, const char* slot, const char* name);
    /* A texture parameter: an image in assets/, "" for none. Unreal:
       SetTextureParameterValue. */
    bool (*rendering_set_material_texture)(void*, NosEntity of, const char* slot, const char* name, const char* texture);
    /* Copies the texture parameter's path ("" for none) into `out` as
       rendering_material_of does. Unreal: GetTextureParameterValue. */
    uint32_t (*rendering_material_texture)(void*, NosEntity of, const char* slot, const char* name, char* out, uint32_t size);

    /* A timer of this actor: the class's on_timer gets the handle returned here
       once, `seconds` from now (0 or less: next frame). 0 if none was set.
       Unreal: FTimerManager::SetTimer. */
    uint64_t (*timers_after)(void*, float seconds);
    /* The same every `seconds` until cancelled; 0 for 0 seconds or less. */
    uint64_t (*timers_every)(void*, float seconds);
    /* Unreal: ClearTimer. */
    void (*timers_cancel)(void*, uint64_t timer);
    /* It will still be called. Unreal: IsTimerActive. */
    bool (*timers_is_active)(void*, uint64_t timer);
    /* Seconds until it's called; -1 if it isn't active. Unreal: GetTimerRemaining. */
    float (*timers_remaining)(void*, uint64_t timer);
    /* Steps run one after another with waits between them: the class's
       on_routine_step gets the handle returned here (0: no steps, or a kind
       there's none of) with a step's number. Unreal: a latent action (Delay);
       Unity: StartCoroutine. */
    uint64_t (*routines_start)(void*, const NosRoutineStep* steps, uint32_t count);
    /* Unity: StopCoroutine. */
    void (*routines_cancel)(void*, uint64_t routine);
    /* Every routine of this actor. Unreal: RemoveActionsForObject; Unity: StopAllCoroutines. */
    void (*routines_cancel_all)(void*);
    /* Its last step isn't done yet. Unreal: FindExistingAction. */
    bool (*routines_is_active)(void*, uint64_t routine);

    /* The player's screen settings (Unreal: UGameUserSettings). The setters
       choose; nothing is used until settings_apply, which also saves them in the
       player's file. The getters give what's chosen. */
    /* Pixels: a window's inside, or the monitor's mode in full screen.
       Unreal: SetScreenResolution. */
    void (*settings_set_screen_resolution)(void*, NosUVec2 size);
    NosUVec2 (*settings_screen_resolution)(void*);
    /* The main monitor's own; 0 x 0 if there's no screen. Unreal: GetDesktopResolution. */
    NosUVec2 (*settings_desktop_resolution)(void*);
    /* Puts up to `max` sizes the main monitor can be switched to in `out`,
       smallest first; returns how many there are in all. Unreal:
       GetSupportedFullscreenResolutions. */
    uint32_t (*settings_supported_resolutions)(void*, NosUVec2* out, uint32_t max);
    /* NOS_WINDOWED, NOS_BORDERLESS or NOS_FULLSCREEN; another is left alone.
       Unreal: SetFullscreenMode. */
    void (*settings_set_window_mode)(void*, uint32_t mode);
    uint32_t (*settings_window_mode)(void*);
    /* Frames a second at most; 0 for no limit. Unreal: SetFrameRateLimit. */
    void (*settings_set_frame_rate_limit)(void*, float fps);
    float (*settings_frame_rate_limit)(void*);
    /* Unreal: SetVSyncEnabled. */
    void (*settings_set_vsync_enabled)(void*, bool on);
    bool (*settings_vsync_enabled)(void*);
    /* The 3D picture's share of the screen's size, 0.1 to 1. Unreal:
       SetResolutionScaleNormalized. */
    void (*settings_set_render_scale)(void*, float scale);
    float (*settings_render_scale)(void*);
    /* Lit per pixel: light brighter than the screen fitted in, or cut off.
       Unreal: the Tonemapper show flag. */
    void (*settings_set_tone_mapping_enabled)(void*, bool on);
    bool (*settings_tone_mapping_enabled)(void*);
    /* Lit per pixel: the glow around bright things, NOS_QUALITY_OFF to
       NOS_QUALITY_HIGH; another is left alone. Unreal: SetPostProcessingQuality. */
    void (*settings_set_bloom_quality)(void*, uint32_t quality);
    uint32_t (*settings_bloom_quality)(void*);
    /* Lit per pixel: the darkening of corners and of places where things touch,
       as settings_set_bloom_quality. Unreal: SetPostProcessingQuality
       (r.AmbientOcclusionLevels). */
    void (*settings_set_ambient_occlusion_quality)(void*, uint32_t quality);
    uint32_t (*settings_ambient_occlusion_quality)(void*);
    /* Lit per pixel: how finely volumetric fog is worked out, in levels that have
       some, as settings_set_bloom_quality. Unreal: SetShadowQuality
       (r.VolumetricFog). */
    void (*settings_set_volumetric_fog_quality)(void*, uint32_t quality);
    uint32_t (*settings_volumetric_fog_quality)(void*);
    /* How finely materials are drawn, either lighting method, NOS_MATERIAL_LOW to
       NOS_MATERIAL_HIGH: what their By Quality blocks choose by; another is left
       alone. Unreal: SetShadingQuality (r.MaterialQualityLevel). */
    void (*settings_set_material_quality)(void*, uint32_t quality);
    uint32_t (*settings_material_quality)(void*);
    /* Uses what's chosen and saves it. Unreal: ApplySettings. */
    void (*settings_apply)(void*);
    /* Saves what's chosen without using it; false if it couldn't be written.
       Unreal: SaveSettings. */
    bool (*settings_save)(void*);
    /* Chooses the project's screen settings and full volumes again; the game's
       values stay. Unreal: SetToDefaults. */
    void (*settings_reset_to_defaults)(void*);
    /* The volume of every sound, 0 to 1, chosen (heard once applied). */
    void (*settings_set_master_volume)(void*, float volume);
    float (*settings_master_volume)(void*);
    /* A sound group's volume by its name (empty, or text that isn't UTF-8: the
       Default Group), 0 to 1, chosen (heard once applied). */
    void (*settings_set_sound_group_volume)(void*, const char* group, float volume);
    float (*settings_sound_group_volume)(void*, const char* group);
    /* The game's values kept for the player by name (text that isn't UTF-8 is no
       name: nothing kept), saved with settings_save or settings_apply; each getter
       gives `fallback` when none is kept. Unity: PlayerPrefs. */
    void (*settings_set_number)(void*, const char* name, float value);
    float (*settings_number)(void*, const char* name, float fallback);
    void (*settings_set_flag)(void*, const char* name, bool on);
    bool (*settings_flag)(void*, const char* name, bool fallback);
    void (*settings_set_text)(void*, const char* name, const char* value);
    /* The text into `out` (cut to `size`, ended with a 0), giving its whole length. */
    uint32_t (*settings_text)(void*, const char* name, const char* fallback, char* out, uint32_t size);

    /* The data asset of the kind with the table `kind` called `name`: its path in
       assets/ ("Items/Tape.data.ron") or its file's name ("Tape"). Its values, an
       object of the kind's struct, in `data`, alive until play stops (NULL for
       none); its path in `path`, `size` bytes, cut short if need be; gives the
       path's whole length, 0 for none (the log says so). Unreal:
       UAssetManager::GetPrimaryAssetObject. */
    uint32_t (*data_get)(void*, const struct NosClass* kind, const char* name, const void** data, char* path, uint32_t size);
    /* How many data assets of that kind there are, and the one at `index`, by
       path, as data_get gives one. Unreal: GetPrimaryAssetIdList. */
    uint32_t (*data_count)(void*, const struct NosClass* kind);
    uint32_t (*data_at)(void*, const struct NosClass* kind, uint32_t index, const void** data, char* path, uint32_t size);

    /* The C++ object of the class on the level object `of`, and that class's
       table in `its_class`: NULL if it has none, or its class isn't of the same
       library as the asking one. Good until the event that asks ends. Unreal:
       FindComponentByClass, Cast. */
    const void* (*components_get)(void*, NosEntity of, const struct NosClass** its_class);
    /* An object's own components (its Properties' Components list: a light, a
       sound, a model, a collision volume...): the one called `name` (NUL-ended
       UTF-8; 0 for none), up to `max` of them in `out` in the list's order (gives
       how many there are), the object a component is of (0 for what isn't one),
       and a component's name into `out` (gives its whole length; 0 for what isn't
       one). Unreal: GetComponentByClass, GetComponents,
       UActorComponent::GetOwner, GetName. */
    NosEntity (*components_find)(void*, NosEntity of, const char* name);
    uint32_t (*components_list)(void*, NosEntity of, NosEntity* out, uint32_t max);
    NosEntity (*components_owner_of)(void*, NosEntity component);
    uint32_t (*components_name_of)(void*, NosEntity component, char* out, uint32_t size);
    /* Adds a component to the object `of` until play stops, `at` its place from
       it: of `kind`, one of + Add's ("Point Light", "Spot Light", "Sound",
       "Particles", "Collision Volume", "Model") or the name of one of the game's
       component classes (base "Component"), which begins next frame; called
       `name` (NUL-ended UTF-8; empty: the kind's), made apart from its others.
       0 if `of` isn't an object, there's no such kind or class, or `at` has a
       number that isn't one. Removes one
       until play stops: its class ends, its object is told what was in its volume
       next frame, and the components on it go on what it was on, where they are;
       false if it isn't a component or is gone. Unreal:
       AActor::AddComponentByClass, UActorComponent::DestroyComponent
       (bPromoteChildren). */
    NosEntity (*components_add)(void*, NosEntity of, const char* kind, const char* name, NosTransform at);
    bool (*components_remove)(void*, NosEntity component);
    /* Puts `component` on `parent`, another component of its object or the object
       itself, at `point` of its model (NUL-ended UTF-8; "" for none), `offset` from
       it or keeping its place, turn or size as `rules` say, until detached or play
       stops; false if either is gone, they aren't of one object, `parent` is on
       `component` or there's no such point. Takes one off what it's on, back onto
       its object where it is. What one is on: another component, or the object; 0
       for what isn't one. Unreal: USceneComponent::AttachToComponent,
       DetachFromComponent, GetAttachParent. */
    bool (*components_attach_to)(void*, NosEntity component, NosEntity parent, const char* point, NosTransform offset,
                                 NosAttachRules rules);
    void (*components_detach)(void*, NosEntity component);
    NosEntity (*components_attach_parent)(void*, NosEntity component);

    /* The game's flags and counts by name, NUL-ended UTF-8 (other text is no
       name: nothing is set, and it's off or 0), kept across levels until play
       stops. A flag is off and a count 0 unless set. Unreal: a UGameInstance's
       variables, Gameplay Tags for flags. */
    void (*game_set_flag)(void*, const char* name, bool on);
    bool (*game_flag)(void*, const char* name);
    void (*game_set_count)(void*, const char* name, int32_t value);
    int32_t (*game_count)(void*, const char* name);
    /* Adds `amount` (less than 0 takes away), kept within an int32; gives the count now. */
    int32_t (*game_add_to_count)(void*, const char* name, int32_t amount);
    /* Every flag off, every count and number 0, every text "". */
    void (*game_clear)(void*);
    /* A number of the game by name (0 unless set; what isn't a number is left out),
       and a text (NUL-ended UTF-8; "" unless set, "" takes it away), its value into
       `out`, giving its whole length. Saved with the flags and counts. Unreal: a
       float and an FString of the UGameInstance; Unity: PlayerPrefs. */
    void (*game_set_number)(void*, const char* name, float value);
    float (*game_number)(void*, const char* name);
    void (*game_set_text)(void*, const char* name, const char* value);
    uint32_t (*game_text)(void*, const char* name, char* out, uint32_t size);
    /* The game's values (flags, counts, numbers, texts) saved in a slot of the player's save folder, a name of
       1 to 64 English letters, digits, spaces, _ and -; each gives whether it was done.
       Save writes the slot whole or not at all; load puts the slot's in place of
       the game's now. Unreal: UGameplayStatics::SaveGameToSlot, LoadGameFromSlot,
       DoesSaveGameExist, DeleteGameInSlot. */
    bool (*saves_save)(void*, const char* slot);
    bool (*saves_load)(void*, const char* slot);
    bool (*saves_exists)(void*, const char* slot);
    bool (*saves_remove)(void*, const char* slot);

    /* A model's animation states (a .states.ron file of assets/): `model` is the
       model (an object or a model component), or an object whose first model
       component it is. set_states plays the file's (NUL-ended UTF-8; "" takes them
       off) in place of its clip, until play stops; false if there's no animated
       model, or the file can't be read or has no states. The file it plays and the
       state it's in into `out` (each gives its whole length; 0 for none), seconds in
       that state, and its values by name: a number, or a flag (on for any number but
       0); none of that name is 0 and off. Unreal: SetAnimInstanceClass,
       GetAnimClass, UAnimInstance::GetCurrentStateName,
       GetInstanceCurrentStateElapsedTime, the anim instance's variables. */
    bool (*animation_set_states)(void*, NosEntity model, const char* file);
    uint32_t (*animation_states)(void*, NosEntity model, char* out, uint32_t size);
    uint32_t (*animation_state)(void*, NosEntity model, char* out, uint32_t size);
    float (*animation_time_in_state)(void*, NosEntity model);
    void (*animation_set_number)(void*, NosEntity model, const char* name, float value);
    float (*animation_number)(void*, NosEntity model, const char* name);
    void (*animation_set_flag)(void*, NosEntity model, const char* name, bool on);
    bool (*animation_flag)(void*, NosEntity model, const char* name);
    /* Makes a noise at `at` for the objects that listen, made by `maker` (0: this
       actor), who doesn't hear it: heard within a listener's range times
       `loudness` (0 or less: by none) and, if `max_range` is more than 0, no
       further than that; `tag` says what kind (may be empty). Told after this
       frame's movement, waiting while paused. Unreal: AActor::MakeNoise,
       UAISense_Hearing::ReportNoiseEvent. */
    void (*hearing_emit)(void*, NosEntity maker, NosVec3 at, float loudness, float max_range, const char* tag);
    /* Has `of` (an object or a component with a class) hear a noise of loudness
       1 within `range` metres with nothing solid between, until play stops; 0 or
       less hears nothing. False if it's gone. Unreal: a UPawnSensingComponent's
       LOSHearingThreshold, AI Perception's hearing range. */
    bool (*hearing_set_range)(void*, NosEntity of, float range);
    /* Its range; 0 if it doesn't listen or is gone. */
    float (*hearing_range)(void*, NosEntity of);
    /* How much of its range it still hears with something solid between, 0 to 1
       (1 as it starts: walls make no difference); false if it's gone. Unreal:
       HearingThreshold against LOSHearingThreshold. */
    bool (*hearing_set_through_walls)(void*, NosEntity of, float amount);
    /* That share; 1 if never set or it's gone. */
    float (*hearing_through_walls)(void*, NosEntity of);

    /* As sound_play_with, from `seconds` into its file (looping: as far round).
       Unreal: UAudioComponent::Play(StartTime). */
    NosEntity (*sound_play_from)(void*, const NosSoundSource* sound, NosSoundPlace place, float seconds);
    /* Brings a voice's volume, or everything's an object plays, to `volume` (0 or
       more, times the sound's own) over `seconds`; at 0 it's silent but plays on.
       Unreal: UAudioComponent::AdjustVolume. */
    void (*sound_set_volume)(void*, NosEntity what, float volume, float seconds);
    /* A voice still plays (fading, waiting for its file or a repeat too), or
       anything from an object. Unreal: UAudioComponent::IsPlaying. */
    bool (*sound_is_playing)(void*, NosEntity what);
    /* Seconds into its file (round its loop); 0 if none plays. */
    float (*sound_time)(void*, NosEntity what);
    /* Brings a sound group (by name; "" or NULL the Default Group) to `volume`, 0
       to 1, over `seconds`, until play stops. Unreal:
       UGameplayStatics::SetSoundMixClassOverride. */
    void (*sound_set_group_volume)(void*, const char* group, float volume, float seconds);
    /* What game code set it to, where it has got to; 1 if nothing. */
    float (*sound_group_volume)(void*, const char* group);

    /* What this actor senses now by `sense` (NOS_SENSE_*), up to `max` in `out`;
       gives how many in all. Unreal: UAIPerceptionComponent::GetCurrentlyPerceivedActors. */
    uint32_t (*perception_perceived)(void*, uint32_t sense, NosEntity* out, uint32_t max);
    /* What it last knew of `what` by `sense`, into `out` (its tag NULL), the tag
       into `tag` of `size` bytes: 0 if it never sensed it (or forgot), else the
       tag's whole length + 1. Unreal: UAIPerceptionComponent::GetActorsPerception. */
    uint32_t (*perception_stimulus_of)(void*, NosEntity what, uint32_t sense, NosStimulus* out, char* tag, uint32_t size);
    /* Turns one of its senses on or off until play stops; off forgets what it
       sensed by it, untold. False if it's gone. Unreal: SetSenseEnabled. */
    bool (*perception_set_sense_enabled)(void*, uint32_t sense, bool on);
    bool (*perception_is_sense_enabled)(void*, uint32_t sense);
    /* How it sees, until play stops (out of range brought in); false if it's
       gone. Unreal: UAIPerceptionComponent::ConfigureSense. */
    bool (*perception_set_sight)(void*, NosSightSense sight);
    NosSightSense (*perception_sight)(void*);
    /* How it hears, until play stops: range and share go into its hearing while
       the sense is on. False if it's gone. */
    bool (*perception_set_hearing)(void*, NosHearingSense hearing);
    NosHearingSense (*perception_hearing)(void*);
    /* Forgets all it sensed, untold. Unreal: UAIPerceptionComponent::ForgetAll. */
    void (*perception_forget_all)(void*);
    /* How much light reaches `at` now, 0 in the dark (lamps, spot lights, the
       Directional Light and Ambient Light, stopped by what blocks Sight but
       characters). Unreal: none; Unity: LightProbes.GetInterpolatedProbe. */
    float (*light_brightness_at)(void*, NosVec3 at);

    /* Has the player see through `object` (0: their own view again), blending from
       what they see over `seconds` (0: a cut) with `ease` (NOS_EASE_*): a placed
       Camera with its field of view and, if it holds its aspect ratio, black bars.
       Unreal: APlayerController::SetViewTargetWithBlend. */
    void (*camera_see_through)(void*, NosEntity object, float seconds, uint32_t ease);
    /* The object the player sees through; 0 for their own view. */
    NosEntity (*camera_seen_through)(void*);
    /* Plays the sequence of a file of assets/ from its start: its player, 0 if the
       file can't be read; this actor gets on_sequence_finished as it ends. Unreal:
       ULevelSequencePlayer::CreateLevelSequencePlayer, Play. */
    NosEntity (*sequences_play)(void*, const char* file);
    /* Holds it where it is / has it go on. Unreal: Pause, Play. */
    void (*sequences_pause)(void*, NosEntity player);
    void (*sequences_resume)(void*, NosEntity player);
    /* Ends it where it got to, untold. Unreal: Stop. */
    void (*sequences_stop)(void*, NosEntity player);
    /* Puts all as at its end at once and ends it, told. Unreal: GoToEndAndStop. */
    void (*sequences_skip_to_end)(void*, NosEntity player);
    /* Jumps to `seconds` from its start. Unreal: SetPlaybackPosition (Jump). */
    void (*sequences_set_time)(void*, NosEntity player, float seconds);
    /* Where it is and how long it is, in seconds; 0 once it ended. */
    float (*sequences_time)(void*, NosEntity player);
    float (*sequences_length)(void*, NosEntity player);
    bool (*sequences_is_playing)(void*, NosEntity player);
    bool (*sequences_is_paused)(void*, NosEntity player);
    /* Adds a console command of this actor's, typed in any case until it ends; when
       typed, its class's on_console_command gets the name and the words after it.
       False if the name isn't one word (letters, digits, _ . -) or another's command
       has it (the log says); one of its own by that name is replaced. Unreal:
       IConsoleManager::RegisterConsoleCommand. */
    bool (*console_add_command)(void*, const char* name, const char* help);
    /* Takes away its own command; false if it has none by that name. Unreal:
       IConsoleManager::UnregisterConsoleObject. */
    bool (*console_remove_command)(void*, const char* name);
    /* Runs the line as if typed in the console, later this frame. Unreal:
       APlayerController::ConsoleCommand. */
    void (*console_run)(void*, const char* line);

    /* A text file of assets/ by its path there, into `out` (cut to `size`, ended with
       a 0): 0 if it can't be read (no such file, not UTF-8 text, or a path that leaves
       assets/), else its whole length + 1. Unreal:
       FFileHelper::LoadFileToString. */
    uint32_t (*files_load_text)(void*, const char* path, char* out, uint32_t size);
    /* The files of a folder of assets/ ("" for all of it) called `name` (any case, *
       and ? wildcards), and in its folders too if `subfolders`: their paths from
       assets/, one a line ("\n" between them), into `out` (cut to `size`, ended with
       a 0), giving the whole length. Unreal: IFileManager::FindFilesRecursive. */
    uint32_t (*files_find)(void*, const char* folder, const char* name, bool subfolders, char* out, uint32_t size);

    /* Plays the particle system `system` (a .particles.ron of assets/) at `at`, gone
       once it's done: 0 (said in the log) if the file can't be read or has no
       emitters. Unreal: UNiagaraFunctionLibrary::SpawnSystemAtLocation. */
    NosEntity (*particles_spawn_at)(void*, const char* system, NosTransform at);
    /* The same, attached to `to` at `point` ("" for the object), `offset` from
       there: 0 also if `to` isn't there or has no such point. Unreal:
       UNiagaraFunctionLibrary::SpawnSystemAttached. */
    NosEntity (*particles_spawn_attached)(void*, const char* system, NosEntity to, const char* point, NosTransform offset);
    /* Starts particles (a Particles object or component, or a system spawned) again
       from its beginning if it was off or done, or with `reset` in any case, its
       particles out then gone. Unreal: UNiagaraComponent::Activate. */
    void (*particles_activate)(void*, NosEntity particles, bool reset);
    /* No new particles; those out live on. Unreal: UNiagaraComponent::Deactivate. */
    void (*particles_deactivate)(void*, NosEntity particles);
    /* On: giving off particles or waiting for its delay. Unreal: IsActive. */
    bool (*particles_is_active)(void*, NosEntity particles);
    /* particles_spawn_at as `auto_destroy` and `auto_activate` say: without auto
       destroy it stays once done, to be activated again; without auto activate it
       gives off nothing until activated. Unreal: SpawnSystemAtLocation's bAutoDestroy
       and bAutoActivate. */
    NosEntity (*particles_spawn_at_with)(void*, const char* system, NosTransform at, bool auto_destroy, bool auto_activate);
    /* particles_spawn_attached, as particles_spawn_at_with. Unreal:
       SpawnSystemAttached's bAutoDestroy and bAutoActivate. */
    NosEntity (*particles_spawn_attached_with)(void*, const char* system, NosEntity to, const char* point, NosTransform offset, bool auto_destroy, bool auto_activate);
    /* Sets the number `name`, a user parameter of the particle system `particles`
       plays, to `value` there until play stops: nothing (said in the log) if it has no
       number of that name. Unreal: UNiagaraComponent::SetVariableFloat. */
    void (*particles_set_number)(void*, NosEntity particles, const char* name, float value);
    /* The same for a colour (sRGB). Unreal: UNiagaraComponent::SetVariableLinearColor. */
    void (*particles_set_colour)(void*, NosEntity particles, const char* name, NosColour colour);

    /* The row called `row` (in any case) of the data table `table` (a .table.ron of
       assets/: its path there, or only its name), its rows of the kind of data with
       the table `kind`: its values, an object of the kind's struct, alive until play
       stops; NULL (said in the log) if there's no such table or row, or its rows are of
       another kind. Unreal: UDataTable::FindRow. */
    const void* (*tables_row)(void*, const char* table, const struct NosClass* kind, const char* row);
    /* Whether the table has a row called `row`, in any case: nothing said if it
       hasn't. Unreal: UDataTableFunctionLibrary::DoesDataTableRowExist. */
    bool (*tables_has_row)(void*, const char* table, const char* row);
    /* The names of the table's rows in its order, one a line ("\n" between them),
       into `out` (cut to `size`, ended with a 0), giving the whole length. Unreal:
       UDataTable::GetRowNames. */
    uint32_t (*tables_row_names)(void*, const char* table, char* out, uint32_t size);

    /* The value at `time` of the number curve `curve` (a .curve.ron of assets/: its
       path there, or only its name), as its keys say, and before the first and after
       the last as it says (held, straight on, repeated), into `out` (if not NULL);
       false, and a warning in the log, if there's no such curve or it isn't a number
       curve. Unreal: UCurveFloat::GetFloatValue. */
    bool (*curves_value)(void*, const char* curve, float time, float* out);
    /* The same for a colour curve, its R, G, B and A each its own keys (sRGB, A 1
       where it has none). Unreal: UCurveLinearColor::GetLinearColorValue. */
    bool (*curves_colour)(void*, const char* curve, float time, NosColour* out);
    /* The same for a vector curve, its X, Y and Z each its own keys. Unreal:
       UCurveVector::GetVectorValue. */
    bool (*curves_vector)(void*, const char* curve, float time, NosVec3* out);
    /* The time of the curve's first key and of its last, of all its parts, into
       `first` and `last` (each if not NULL); false if it has no keys, and with a
       warning if there's no such curve. Unreal: UCurveBase::GetTimeRange. */
    bool (*curves_time_range)(void*, const char* curve, float* first, float* last);

    /* The path in assets/ of the physics material numbered `number` (a NosHit's
       physics_material) into `out` (cut to `size`, ended with a 0), "" for 0 or
       none of that number, giving the whole length. Unreal: FHitResult::PhysMaterial. */
    uint32_t (*physics_material_path)(void*, uint32_t number, char* out, uint32_t size);
    /* The same for its surface type (Wood, Metal...), "Default" for 0 or one that
       names none. Unreal: UGameplayStatics::GetSurfaceType. */
    uint32_t (*physics_material_surface)(void*, uint32_t number, char* out, uint32_t size);

    /* The floor the character `of` stands on, with what it's made of, into `out`
       (if not NULL): as its last movement found it. False if it's in the air (or
       hasn't moved yet) or isn't a character. Unreal:
       UCharacterMovementComponent::CurrentFloor (FFindFloorResult's HitResult). */
    bool (*movement_floor_of)(void*, NosEntity of, NosHit* out);
};

/* An event a class answers: its name, as on_event gets it, and what it does (NULL
   for nothing said). Unreal: a UFUNCTION(BlueprintCallable). */
typedef struct NosEvent {
    const char* name;
    const char* tooltip;
} NosEvent;

/* A class, or (data) a kind of data: a struct of values, whose events are never
   called. */
typedef struct NosClass {
    const char* name;
    const NosField* fields;
    uint32_t field_count;
    bool ticks;
    /* on_tick also runs while the game is paused (world_set_paused). */
    bool ticks_when_paused;
    /* A kind of data (NOS_DATA), not a class of objects. */
    bool data;
    /* What the class is built on: "Pawn", "Character" (walks, collides, climbs
       steps), "Component" (it goes on an object's components, not on an object:
       nos::Component), or NULL for a plain actor. */
    const char* base;
    /* A new object of the class; NULL if its constructor threw (the engine
       leaves the class, or the object, out). */
    void* (*create)(void);
    void (*destroy)(void* object);
    void (*get_field)(void* object, uint32_t index, NosValue* out);
    void (*set_field)(void* object, uint32_t index, const NosValue* value);
    void (*on_begin)(void* object, NosContext* ctx);
    void (*on_tick)(void* object, NosContext* ctx, float dt);
    void (*on_event)(void* object, NosContext* ctx, const char* name, NosEntity from);
    void (*on_end)(void* object, NosContext* ctx);
    /* A move from nav_move_to ended: NOS_MOVE_ARRIVED, _BLOCKED or _STOPPED. */
    void (*on_move_done)(void* object, NosContext* ctx, uint32_t how);
    /* One of its timers ran out: the handle timers_after or timers_every gave. */
    void (*on_timer)(void* object, NosContext* ctx, uint64_t timer);
    /* Something came into its object's collision volume, or left it. */
    void (*on_overlap_begin)(void* object, NosContext* ctx, NosEntity other);
    void (*on_overlap_end)(void* object, NosContext* ctx, NosEntity other);
    /* Something came into one of its object's collision volumes, or left it (or
       that component was removed): which (a component, or the object for its
       own), and what. Before on_overlap_begin / _end. */
    void (*on_component_overlap_begin)(void* object, NosContext* ctx, NosEntity component, NosEntity other);
    void (*on_component_overlap_end)(void* object, NosContext* ctx, NosEntity component, NosEntity other);
    /* A button it called widgets_on_clicked for was clicked. */
    void (*on_clicked)(void* object, NosContext* ctx, NosEntity button);
    /* The player changed a control it called widgets_on_changed for: what
       (NOS_CHANGED_* or NOS_COMMITTED_TEXT), the number (1 or 0 for ticked, a
       slider's value), the writing (empty for the first two) and, for
       NOS_COMMITTED_TEXT, how (NOS_TEXT_COMMIT_*; else 0). */
    void (*on_changed)(void* object, NosContext* ctx, NosEntity control, uint32_t what, float number,
                       const char* text, uint32_t how);
    /* A routine it started is at a step of NOS_ROUTINE_CALL (do it, return
       true) or NOS_ROUTINE_WAIT_UNTIL (return true to go on): the handle
       routines_start gave and the step's number, from 0. */
    bool (*on_routine_step)(void* object, NosContext* ctx, uint64_t routine, uint32_t step);
    /* Its object and a solid thing started touching (both are told, once per
       contact): that object, the hit on it (where in the world, the way it pushed
       this one, away from its surface, length 1; distance 0; the physics material
       of its part that was touched; alive through the call) and how hard, in
       newton-seconds (0 when a character's walking was stopped: it's moved, not
       pushed). Unreal: UPrimitiveComponent::OnComponentHit. */
    void (*on_hit)(void* object, NosContext* ctx, NosEntity other, const NosHit* hit, float impulse);
    /* Its object fell below the level's kill height (Level Settings > World):
       once as it falls below, again only after it was above it. actor.hpp's
       own removes it (world_despawn). */
    void (*on_fell_out_of_level)(void* object, NosContext* ctx);
    /* It listens (hearing_set_range) and heard a noise made with hearing_emit:
       once per noise, never its own, after the frame's movement. Unreal:
       UPawnSensingComponent::OnHearNoise. */
    void (*on_noise_heard)(void* object, NosContext* ctx, const NosNoise* noise);
    /* Something it perceives (Properties > Perception, perception_*) was sensed
       or lost: sight as a pawn comes into view and leaves it, hearing each noise
       and its maker lost after a while without one. After the frame's movement.
       Unreal: UAIPerceptionComponent::OnTargetPerceptionUpdated. */
    void (*on_perception_changed)(void* object, NosContext* ctx, const NosStimulus* stimulus);
    /* Its move (nav_move_to) came to an object set as a Navigation Link, as a door
       across the way: once per link each move, a little before touching it. The
       move goes on unless this pauses it (nav_pause). Unreal:
       ANavLinkProxy::OnSmartLinkReached. */
    void (*on_move_reached_link)(void* object, NosContext* ctx, NosEntity link);
    /* A sequence it started (sequences_play) came to its end, or was skipped to it;
       not one stopped. `player` is gone by now. Unreal: OnFinished. */
    void (*on_sequence_finished)(void* object, NosContext* ctx, NosEntity player);
    /* A line of subtitles to show, told to every class: a voice line's as it gets
       to it, or a sequence's own. Unreal: UAudioComponent::OnQueueSubtitles. */
    void (*on_subtitle)(void* object, NosContext* ctx, const NosSubtitle* subtitle);
    /* A console command it added (console_add_command) was typed: its name, and the
       `count` words typed after it (alive through the call). */
    void (*on_console_command)(void* object, NosContext* ctx, const char* name, const char* const* words, uint32_t count);
    /* The events its on_event answers, event_count of them (NULL for none), offered
       in an event call's dropdown in Properties. */
    const struct NosEvent* events;
    uint32_t event_count;
} NosClass;

/* What a game's library (Binaries/<Name>.dll) gives the engine, by these names;
   NOS_GAME_CLASSES in actor.hpp makes them all:
     const NosClass* const* nos_game_classes(uint32_t* count)
         its classes and kinds of data, `count` of them; NULL if making them threw (nos_game_error)
     uint32_t nos_game_api_version(void)
         the NOS_API_VERSION it was built with: the engine calls nothing else of
         a library built for another (so the version goes up with any change to
         what this file shares, not only NosApi). Its own name and signature
         never change: they're how a library of any version is told apart
     uint32_t nos_game_build(void)
         NOS_GAME_BUILD_DEBUG or NOS_GAME_BUILD_RELEASE
     const char* nos_game_error(void)
         what nos_game_classes caught, "" if nothing */
#define NOS_GAME_BUILD_RELEASE 0
#define NOS_GAME_BUILD_DEBUG 1

#ifdef __cplusplus
}
#endif

#endif
