#include "Stalker.h"

#include <cmath>

#include "Door.h"

namespace {
/// Heights above its feet that count when the player looks: feet, middle, head.
constexpr float body_heights[] = {0.2f, 0.9f, 1.6f};
constexpr float degrees = 3.14159265f / 180.0f;
/// How close to a place it goes before it counts as there.
constexpr float near_enough = 0.5f;
}  // namespace

void Stalker::on_begin() {
    movement.set_max_walk_speed(speed);
}

void Stalker::on_event(const std::string& name, nos::Entity from) {
    // (Sent by the level's events, not by its own model's clips.)
    if (from == self) return;
    // Catching, it finishes first: the player is put back and given their controls.
    if (mode == Mode::Catching) return;
    if (name == "wake" && asleep) wake();
    else if (name == "sleep") {
        asleep = true;
        mode = Mode::Standing;
    }
}

void Stalker::wake() {
    asleep = false;
    if (sees_player()) chase();
    else if (auto at = transform.location_of(world.player_pawn())) go_to(*at);
}

bool Stalker::sees_player() {
    nos::Entity player = world.player_pawn();
    for (nos::Entity seen : perception.perceived(nos::Sense::Sight)) {
        if (seen == player) return true;
    }
    return false;
}

void Stalker::chase() {
    if (mode != Mode::Chasing) moving = false; // the chase replaces the move under way
    mode = Mode::Chasing;
}

void Stalker::on_perception_changed(const nos::Stimulus& stimulus) {
    if (mode == Mode::Catching) return;
    if (stimulus.sense == nos::Sense::Hearing) {
        if (!stimulus.sensed) return;
        // The door it opens itself: not something to go and see.
        if (door_opening && stimulus.what == door_opening) return;
        if (asleep) {
            if (!woken_by_noise) return;
            asleep = false;
            // What it sees as it wakes comes first.
            if (sees_player()) {
                chase();
                return;
            }
        }
        // A new place to go replaces the old; chasing, it keeps after what it sees.
        if (mode != Mode::Chasing) go_to(stimulus.at);
        return;
    }
    // Sight: only the player matters to it. Seen while asleep, it's asked as it wakes.
    if (stimulus.what != world.player_pawn() || asleep) return;
    if (stimulus.sensed) {
        chase();
    } else if (mode == Mode::Chasing) {
        go_to(stimulus.at); // where it saw them last
    }
}

void Stalker::go_to(nos::Vec3 place) {
    mode = Mode::GoingTo;
    goal = place;
    moving = false; // the next move replaces the one under way
}

void Stalker::search(nos::Vec3 place) {
    mode = Mode::Searching;
    goal = place;
    searching_left = search_time;
    moving = false;
}

void Stalker::on_tick(float dt) {
    tell_animation_its_speed();
    tag_its_state();
    if (!home) home = transform.get();
    nos::Entity player = world.player_pawn();
    // (Before the player is asked for: a catch ends even if the player's gone.)
    if (mode == Mode::Catching) {
        go_on_catching(dt, player);
        return;
    }
    auto target = transform.location_of(player);
    if (!target) {
        return;
    }
    if (!player_start) player_start = *target;

    if (asleep) {
        if (moving) nav.stop();
        return;
    }
    // Caught: asked first, so walking into it while looking at it counts too.
    if (transform.distance_to(player) < catch_distance) {
        catch_player(player);
        return;
    }
    frozen = moves_only_unseen && seen_by(player);
    if (frozen) {
        if (moving) nav.stop(); // on_move_done(Stopped): the move starts again once unseen
        return;
    }
    if (door_opening) {
        wait_for_door(dt);
        return;
    }
    if (mode == Mode::Searching) {
        searching_left -= dt;
        if (searching_left <= 0.0f) {
            mode = Mode::GoingBack;
            moving = false;
        }
    }
    move_on();
}

void Stalker::move_on() {
    if (moving) return;
    door_opening = nos::Entity(); // a new move: no door waited for
    nos::MoveResult result = nos::MoveResult::Failed;
    switch (mode) {
    case Mode::Standing:
    case Mode::Catching:
        return;
    case Mode::Chasing:
        // Once on its way it follows the player by itself, until the move ends.
        result = nav.move_to_object(world.player_pawn(), near_enough);
        break;
    case Mode::GoingTo:
        result = nav.move_to(goal, near_enough);
        // No way there: it searches where it is.
        if (result == nos::MoveResult::Failed) search(transform.location());
        break;
    case Mode::Searching:
        // Somewhere round where it searches; none (no navigation mesh), it stands and looks.
        if (auto place = nav.random_point(goal, search_radius)) result = nav.move_to(*place, near_enough);
        break;
    case Mode::GoingBack:
        result = nav.move_to(home->translation, 0.3f);
        if (result == nos::MoveResult::Failed) mode = Mode::Standing;
        break;
    }
    // Already there (AtGoal) still ends with on_move_done(Arrived).
    moving = result != nos::MoveResult::Failed;
}

void Stalker::on_move_done(nos::MoveEnd how) {
    moving = false;
    door_opening = nos::Entity();
    // Stopped: seen, or replaced by a new move: the next on_tick decides again.
    if (how == nos::MoveEnd::Stopped) return;
    if (mode == Mode::GoingTo) search(goal);
    else if (mode == Mode::GoingBack) mode = Mode::Standing;
    // Chasing or searching: the next on_tick starts the next move.
}

void Stalker::on_move_reached_link(nos::Entity link) {
    const Door* door = components.get<Door>(link);
    // Not a door, or one open already: it goes on.
    if (!door || door->is_fully_open()) return;
    if (door->locked) {
        nav.stop();
        give_up_this_way();
        return;
    }
    // It stops at the door, opens it away from itself and waits.
    nav.pause();
    events.send(link, "open");
    door_opening = link;
    door_waited = 0.0f;
}

void Stalker::wait_for_door(float dt) {
    door_waited += dt;
    const Door* door = components.get<Door>(door_opening);
    if (!door || door->is_fully_open()) {
        door_opening = nos::Entity();
        nav.resume();
    } else if (door_waited >= door_wait) {
        door_opening = nos::Entity();
        nav.stop();
        give_up_this_way();
    }
}

void Stalker::give_up_this_way() {
    // Searching, it picks another place round there next (this side, maybe).
    if (mode == Mode::Chasing || mode == Mode::GoingTo) search(transform.location());
    else if (mode == Mode::GoingBack) mode = Mode::Standing;
}

void Stalker::catch_player(nos::Entity player) {
    mode = Mode::Catching;
    caught_for = 0.0f;
    faded_out = false;
    put_back = false;
    nav.stop();
    // The player's class turns their view to it and stops their controls.
    events.send(player, "hold");
    // A black cover over everything, clear until the hold is over.
    cover_root = widgets.create_on_screen(1000);
    cover = widgets.add(cover_root, nos::WidgetType::Box, "CaughtFade");
    widgets.set_anchor(cover, nos::Anchor::Stretch);
    widgets.set_colour(cover, {0.0f, 0.0f, 0.0f, 1.0f});
    widgets.set_opacity(cover, 0.0f);
}

void Stalker::go_on_catching(float dt, nos::Entity player) {
    caught_for += dt;
    if (!faded_out && caught_for >= caught_hold) {
        faded_out = true;
        widgets.play_fade(cover, 0.0f, 1.0f, caught_fade);
    }
    if (!put_back && caught_for >= caught_hold + caught_fade) {
        put_back = true;
        if (auto at = transform.get_of(player)) {
            at->translation = *player_start;
            transform.teleport(player, *at); // standing still there
        }
        transform.teleport(self, *home);
        events.send(player, "release");
        perception.forget_all(); // what it sees from its place is seen anew
        widgets.play_fade(cover, 1.0f, 0.0f, caught_fade);
    }
    if (put_back && caught_for >= caught_hold + 2.0f * caught_fade) {
        widgets.remove(cover_root);
        mode = Mode::Standing;
    }
}

void Stalker::on_end() {
    // Removed while it catches: the player isn't left behind a black screen, nor held.
    if (mode != Mode::Catching) return;
    widgets.remove(cover_root);
    events.send(world.player_pawn(), "release");
}

void Stalker::tag_its_state() {
    bool chasing = !asleep && mode == Mode::Chasing && !frozen;
    if (!asleep != tagged_awake) {
        if (asleep) tags.remove(self, "Awake");
        else tags.add(self, "Awake");
        tagged_awake = !asleep;
    }
    if (chasing != tagged_chasing) {
        if (chasing) tags.add(self, "Chasing");
        else tags.remove(self, "Chasing");
        tagged_chasing = chasing;
    }
}

void Stalker::tell_animation_its_speed() {
    // Only to a model with Animation States (Properties > Animation): a stand-in has none.
    if (animation.states(self).empty()) {
        return;
    }
    nos::Vec3 going = movement.velocity();
    going.y = 0.0f; // across the floor, not up a step or falling
    animation.set_number(self, "speed", going.length());
}

bool Stalker::seen_by(nos::Entity player) {
    // Drawn lately by some camera: not hidden, and not out of every view.
    if (!rendering.was_drawn(0.2f)) {
        return false;
    }
    // Any camera's picture counts for that, a security camera's too, which is
    // drawn whenever a screen shows it. So the player's own view is asked here.
    nos::Vec3 feet = transform.location();
    bool in_front = false;
    for (float height : body_heights) {
        in_front = in_front || in_view(feet + nos::Vec3{0.0f, height, 0.0f});
    }
    if (in_front && sight.has_line_to(player)) {
        return true;
    }
    return on_watched_screen(player);
}

bool Stalker::in_view(nos::Vec3 at) const {
    nos::Transform view = camera.view_point();
    nos::Vec3 to = at - view.translation;
    float length = to.length();
    if (length < 0.001f) {
        return true;
    }
    return to.dot(view.forward()) / length >= std::cos(view_angle * degrees);
}

bool Stalker::on_watched_screen(nos::Entity player) {
    if (!watched_on || !watched_by) {
        return false;
    }
    auto monitor = transform.location_of(watched_on);
    auto lens = transform.location_of(watched_by);
    if (!monitor || !lens || !rendering.was_drawn_of(watched_on, 0.2f) || !in_view(*monitor)) {
        return false;
    }
    // Nothing between the player's view and the screen (the player's own body left out).
    nos::Transform view = camera.view_point();
    if (physics.cast_ray(view.translation, *monitor, {player, watched_on})) {
        return false;
    }
    return sight.has_line_from(*lens, self);
}
