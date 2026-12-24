#pragma once
#include <nos/actor.hpp>

#include "Item.h"

class Inventory;

/// Swings open and shut on the event "use" (sent by Hands when the player
/// presses E on it), away from whoever sent it; also on "open" (away from
/// whoever sent it too, locked or not: a character opening it on its way), "close",
/// "lock" and "unlock". Tagged "Open" while open, and "Locked" once someone found it locked,
/// until it's unlocked. With its `key` in the player's Inventory, "use" unlocks and
/// opens it, and it stays unlocked. Waits while someone or something
/// that can be pushed is in its way, instead of swinging through them: a
/// collision volume it gives itself where it sweeps tells it (with the game's
/// "Door Sweep" collision filter: characters and physics objects, not other
/// moving parts). As it starts to open, shuts, or rattles locked it makes a noise
/// for those that listen (hearing.emit, tagged "door"), as loud as
/// `noise_loudness`. Attach it to a door-shaped object tagged "Door".
class Door : public nos::Actor {
public:
    /// Degrees it opens.
    float angle = 95.0f;
    /// Degrees per second.
    float speed = 140.0f;
    /// Where the hinge is, in metres to the side of the object's position.
    float hinge = 0.5f;
    /// Doesn't open for the player until it gets the event "unlock" or they have its key.
    bool locked = false;
    /// The item that unlocks it (a file of assets/Items/ that's kept). None: only the
    /// event does.
    nos::DataRef<Item> key;
    /// Played as it opens: a sound file or folder.
    std::string open_sound;
    /// Played as it shuts: a sound file or folder.
    std::string close_sound;
    /// Played when the player tries it while it's locked: a sound file or folder.
    std::string locked_sound;
    /// Played when its key unlocks it: a sound file or folder.
    std::string unlock_sound;
    /// How loud it is to those that listen as it opens, shuts or rattles locked
    /// (1: as far as their hearing range, as a running step); 0 makes no noise.
    float noise_loudness = 0.5f;

    static void fields(nos::Fields<Door>& f) {
        f.add("angle", &Door::angle).units(nos::Unit::Degrees).clamp_min(0).clamp_max(180);
        f.add("speed", &Door::speed).units(nos::Unit::DegreesPerSecond).clamp_min(1);
        // Shown "Hinge Offset", not "Hinge" (Unreal's DisplayName).
        f.add("hinge", &Door::hinge).display_name("Hinge Offset").units(nos::Unit::Metres);
        f.add("locked", &Door::locked);
        f.add("key", &Door::key);
        f.add("open_sound", &Door::open_sound).asset(nos::AssetKind::Sound);
        f.add("close_sound", &Door::close_sound).asset(nos::AssetKind::Sound);
        f.add("locked_sound", &Door::locked_sound).asset(nos::AssetKind::Sound);
        f.add("unlock_sound", &Door::unlock_sound).asset(nos::AssetKind::Sound);
        f.add("noise_loudness", &Door::noise_loudness).clamp_min(0);
    }

    /// What its on_event answers, offered where a zone or a keypad tells it something.
    static void answers(nos::EventList& e) {
        e.add("open", "Swings open away from whoever sent it, locked or not");
        e.add("close", "Swings shut");
        e.add("lock", "Doesn't open for the player any more (but for its key)");
        e.add("unlock", "Opens for the player again");
        e.add("use", "As the player pressing E on it: opens or shuts, away from whoever sent it, unless it's locked");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_tick(float dt) override;

    /// The player has its key with them, by `inventory` (none: no).
    bool opens_with(const Inventory* inventory) const;
    /// It's open as far as it opens: a character waiting for it can go through.
    bool is_fully_open() const;

private:
    // Not in `fields`: only used while playing; the editor doesn't show them.
    bool open = false;
    bool backwards = false;
    bool tagged_open = false;
    /// Someone tried it while it was locked.
    bool tried = false;
    bool tagged_locked = false;
    float current = 0.0f;
    nos::Transform closed;

    /// Where it would be `degrees` open.
    nos::Transform at_angle(float degrees) const;

    void use(nos::Entity by);
    /// Opens away from `by` (as it stands now), unless it's open already.
    void open_away_from(nos::Entity by);
    /// A noise where it is, for those that listen.
    void make_noise();
};
