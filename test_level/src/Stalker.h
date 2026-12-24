#pragma once
#include <nos/actor.hpp>

/// Follows the player, but only while they aren't looking, round what's in the
/// way (the level's navigation mesh, if it has Navigation Bounds). Sends them back
/// to the start when it reaches them, even if they're looking at it then. Waits
/// for the event "wake" if `asleep`. Tells its model's Animation States how fast
/// it goes, as their number "speed" (metres per second across the floor), for a
/// blend of its clips by speed.
class Stalker : public nos::Character {
public:
    /// How fast it walks.
    float speed = 3.0f;
    /// Notices the player within this distance.
    float notice_distance = 15.0f;
    /// Sends the player back to the start this close.
    float catch_distance = 1.0f;
    /// How far from the middle of the player's view it counts as seen, either way.
    float view_angle = 50.0f;
    /// Waits for the event "wake".
    bool asleep = false;
    /// A screen showing a security camera: seen on it only while the player looks at it.
    nos::Entity watched_on;
    /// That security camera: it has to have a clear line to the Stalker too.
    nos::Entity watched_by;

    static void fields(nos::Fields<Stalker>& f) {
        f.add("speed", &Stalker::speed).units(nos::Unit::MetresPerSecond).clamp_min(0);
        f.add("notice_distance", &Stalker::notice_distance).units(nos::Unit::Metres).clamp_min(0);
        f.add("catch_distance", &Stalker::catch_distance).units(nos::Unit::Metres).clamp_min(0);
        f.add("view_angle", &Stalker::view_angle).units(nos::Unit::Degrees).clamp_min(0);
        f.add("asleep", &Stalker::asleep);
        f.add("watched_on", &Stalker::watched_on);
        f.add("watched_by", &Stalker::watched_by);
    }

    /// What its on_event answers.
    static void answers(nos::EventList& e) {
        e.add("wake", "Starts following the player");
        e.add("sleep", "Stands still until it's woken");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_tick(float dt) override;
    void on_move_done(nos::MoveEnd how) override;

private:
    /// Sets its Animation States' "speed" to how fast it went across the floor.
    void tell_animation_its_speed();
    /// The player sees it: in their view, or on the screen they look at.
    bool seen_by(nos::Entity player);
    /// A point within view_angle of the middle of the player's view.
    bool in_view(nos::Vec3 at) const;
    /// The player looks at `watched_on` and `watched_by` has a clear line to it.
    bool on_watched_screen(nos::Entity player);

    std::optional<nos::Vec3> player_start;
    /// A move toward the player is under way.
    bool chasing = false;
};
