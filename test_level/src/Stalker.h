#pragma once
#include <nos/actor.hpp>

/// Follows the player, but only while they aren't looking, round what's in the
/// way (the level's navigation mesh, if it has Navigation Bounds). Sends them back
/// to the start when it reaches them, even if they're looking at it then. Waits
/// for the event "wake" if `asleep`. Listens (hearing.set_range): a noise it hears
/// wakes it if `woken_by_noise`, and awake, when it hasn't noticed the player, it
/// goes to where it heard the last one, until it gets there, notices the player or
/// hears another. Tells its model's Animation States how fast
/// it goes, as their number "speed" (metres per second across the floor), for a
/// blend of its clips by speed. Tags itself "Awake" while it isn't asleep and
/// "Chasing" while it goes for the player, for others to go by (the Music).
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
    /// Hears a noise of loudness 1 (a door, a running step) this far away, with
    /// nothing solid between; 0 hears nothing.
    float hearing_range = 6.0f;
    /// How much of that is left through a wall or a closed door: 0 none, 1 all.
    float hears_through_walls = 0.25f;
    /// A noise it hears wakes it.
    bool woken_by_noise = true;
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
        f.add("hearing_range", &Stalker::hearing_range).units(nos::Unit::Metres).clamp_min(0);
        f.add("hears_through_walls", &Stalker::hears_through_walls).clamp_min(0).clamp_max(1);
        f.add("woken_by_noise", &Stalker::woken_by_noise);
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
    void on_noise_heard(const nos::Noise& noise) override;

private:
    /// Sets its Animation States' "speed" to how fast it went across the floor.
    void tell_animation_its_speed();
    /// Has its tags say whether it's awake and chasing.
    void tag_its_state();
    /// The player sees it: in their view, or on the screen they look at.
    bool seen_by(nos::Entity player);
    /// A point within view_angle of the middle of the player's view.
    bool in_view(nos::Vec3 at) const;
    /// The player looks at `watched_on` and `watched_by` has a clear line to it.
    bool on_watched_screen(nos::Entity player);

    std::optional<nos::Vec3> player_start;
    /// Where the move under way goes.
    enum class Going { Nowhere, ToPlayer, ToNoise };
    Going moving_to = Going::Nowhere;
    /// What its tags said last.
    bool tagged_awake = false;
    bool tagged_chasing = false;
    /// Where it last heard a noise it hasn't been to yet.
    std::optional<nos::Vec3> heard_at;
};
