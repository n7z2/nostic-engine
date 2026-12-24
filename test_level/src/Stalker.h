#pragma once
#include <nos/actor.hpp>

/// Hunts the player by what it sees and hears: its Perception, set in Properties
/// (Sight: its view cone, how far, the dark hiding the player with Needs Light;
/// Hearing: how far it hears a door or a running step, through walls too).
///
/// - Asleep (`asleep`), it waits for the event "wake", or a noise it hears if
///   `woken_by_noise`. Woken, it goes for the player if it sees them, else to
///   where they are as it wakes.
/// - Seeing the player, it chases them, round what's in the way (the level's
///   navigation mesh, if it has Navigation Bounds), until it loses sight of them:
///   then it goes to where it saw them last.
/// - Hearing a noise while it isn't chasing, it goes to where it heard it.
/// - Come to where it saw or heard something, it searches round there for
///   `search_time` seconds (places it can walk to, `search_radius` around), then
///   goes back to where it began and stands there.
/// - Close enough to catch the player: holds their view on it (the event "hold"
///   to the player's class), fades the screen out, puts them back where they
///   began this play and itself back in its place, and fades in again.
/// - Coming to a shut door on its way (a Door set as a Navigation Link in
///   Properties > Collision), it stops, sends it "open" and goes on once it's open
///   (or, after `door_wait` seconds, searches this side); a locked one it doesn't
///   open: it searches this side of it instead.
/// - With `moves_only_unseen`, it stands still while the player sees it (in their
///   view, or on the screen they look at), as it always did; it still catches.
///
/// Tells its model's Animation States how fast it goes, as their number "speed"
/// (metres per second across the floor). Tags itself "Awake" while it isn't
/// asleep and "Chasing" while it goes for the player it sees, for others to go by
/// (the Music).
///
/// Written from general engine functions (perception, on_perception_changed,
/// nav.move_to / move_to_object / random_point, on_move_reached_link, nav.pause /
/// resume, rendering.was_drawn,
/// camera.view_point, widgets, events.send, transform.teleport): the engine knows
/// nothing of hunting.
class Stalker : public nos::Character {
public:
    /// How fast it walks.
    float speed = 3.0f;
    /// Catches the player this close.
    float catch_distance = 1.0f;
    /// Stands still while the player sees it.
    bool moves_only_unseen = true;
    /// How far from the middle of the player's view it counts as seen by them, either way.
    float view_angle = 50.0f;
    /// Waits for the event "wake".
    bool asleep = false;
    /// A noise it hears wakes it.
    bool woken_by_noise = true;
    /// How long it searches where it lost the player or heard something, seconds.
    float search_time = 15.0f;
    /// How far round that place it searches.
    float search_radius = 4.0f;
    /// Seconds the player's view is held on it once caught, before the screen fades.
    float caught_hold = 1.0f;
    /// Seconds the screen takes to fade out, and in again.
    float caught_fade = 0.75f;
    /// Seconds it waits for a door it opens on its way (someone in its way holds
    /// it), before it searches this side.
    float door_wait = 3.0f;
    /// A screen showing a security camera: seen on it only while the player looks at it.
    nos::Entity watched_on;
    /// That security camera: it has to have a clear line to the Stalker too.
    nos::Entity watched_by;

    static void fields(nos::Fields<Stalker>& f) {
        f.add("speed", &Stalker::speed).units(nos::Unit::MetresPerSecond).clamp_min(0);
        f.add("catch_distance", &Stalker::catch_distance).units(nos::Unit::Metres).clamp_min(0);
        f.add("moves_only_unseen", &Stalker::moves_only_unseen);
        f.add("view_angle", &Stalker::view_angle).units(nos::Unit::Degrees).clamp_min(0);
        f.add("asleep", &Stalker::asleep);
        f.add("woken_by_noise", &Stalker::woken_by_noise);
        f.add("search_time", &Stalker::search_time).units(nos::Unit::Seconds).clamp_min(0);
        f.add("search_radius", &Stalker::search_radius).units(nos::Unit::Metres).clamp_min(0);
        f.add("caught_hold", &Stalker::caught_hold).units(nos::Unit::Seconds).clamp_min(0);
        f.add("caught_fade", &Stalker::caught_fade).units(nos::Unit::Seconds).clamp_min(0);
        f.add("door_wait", &Stalker::door_wait).units(nos::Unit::Seconds).clamp_min(0);
        f.add("watched_on", &Stalker::watched_on);
        f.add("watched_by", &Stalker::watched_by);
    }

    /// What its on_event answers.
    static void answers(nos::EventList& e) {
        e.add("wake", "Starts hunting the player");
        e.add("sleep", "Stands still until it's woken");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_tick(float dt) override;
    void on_move_done(nos::MoveEnd how) override;
    void on_move_reached_link(nos::Entity link) override;
    void on_perception_changed(const nos::Stimulus& stimulus) override;
    void on_end() override;

private:
    /// What it's doing while awake.
    enum class Mode { Standing, Chasing, GoingTo, Searching, GoingBack, Catching };

    /// No longer asleep: goes for the player if it sees them, else to where they are.
    void wake();
    /// The player is among what it sees.
    bool sees_player();
    /// Goes for the player it sees.
    void chase();
    /// Goes to `place`, to search round it once there.
    void go_to(nos::Vec3 place);
    /// Searches round `place` for search_time.
    void search(nos::Vec3 place);
    /// Starts the move its mode asks for, if none is under way.
    void move_on();
    /// Goes on once the door it waits for is open, or gives up after door_wait.
    void wait_for_door(float dt);
    /// Can't go on this way (a locked door): searches here, or stands if it was
    /// going back.
    void give_up_this_way();
    /// Caught: holds the player's view and starts the fade.
    void catch_player(nos::Entity player);
    /// The fade out, both put back, and the fade in, `dt` on.
    void go_on_catching(float dt, nos::Entity player);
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

    Mode mode = Mode::Standing;
    /// A move of its own is under way.
    bool moving = false;
    /// Stands still this frame, seen by the player.
    bool frozen = false;
    /// Where it goes or searches round.
    nos::Vec3 goal;
    /// Seconds of searching left.
    float searching_left = 0.0f;
    /// The door it opened and waits for on its way (none: none), and for how long.
    nos::Entity door_opening;
    float door_waited = 0.0f;
    /// Where the player and it began.
    std::optional<nos::Vec3> player_start;
    std::optional<nos::Transform> home;
    /// Seconds since it caught the player, and the screen's black cover then.
    float caught_for = 0.0f;
    nos::Entity cover_root;
    nos::Entity cover;
    bool faded_out = false;
    bool put_back = false;
    /// What its tags said last.
    bool tagged_awake = false;
    bool tagged_chasing = false;
};
