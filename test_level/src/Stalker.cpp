#include "Stalker.h"

#include <cmath>

namespace {
/// Heights above its feet that count when the player looks: feet, middle, head.
constexpr float body_heights[] = {0.2f, 0.9f, 1.6f};
constexpr float degrees = 3.14159265f / 180.0f;
}  // namespace

void Stalker::on_begin() {
    movement.set_max_walk_speed(speed);
}

void Stalker::on_event(const std::string& name, nos::Entity from) {
    // (Sent by the level's events, not by its own model's clips.)
    if (from == self) return;
    if (name == "wake") asleep = false;
    else if (name == "sleep") asleep = true;
}

void Stalker::on_tick(float) {
    tell_animation_its_speed();
    nos::Entity player = world.player_pawn();
    auto target = transform.location_of(player);
    if (!target) {
        return;
    }
    if (!player_start) {
        player_start = *target;
    }

    float distance = transform.distance_to(player);
    // Caught: asked first, so walking into it while looking at it counts too.
    if (!asleep && distance < catch_distance) {
        if (auto at = transform.get_of(player)) {
            at->translation = *player_start;
            transform.teleport(player, *at); // standing still there
        }
        nav.stop();
        return;
    }
    if (asleep || distance > notice_distance || seen_by(player)) {
        nav.stop(); // on_move_done(Stopped) clears `chasing`
        return;
    }
    // Once on its way it follows the player by itself, until the move ends.
    if (!chasing) {
        chasing = nav.move_to_object(player, 0.5f) == nos::MoveResult::Done;
    }
}

void Stalker::on_move_done(nos::MoveEnd) {
    // Arrived, blocked or stopped: the next on_tick decides again.
    chasing = false;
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
