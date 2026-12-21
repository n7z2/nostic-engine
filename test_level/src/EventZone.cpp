#include "EventZone.h"

#include <algorithm>
#include <cmath>

namespace {

/// Part of the way from `a` to `b` (0 to 1): place and size along a line, the
/// turn along the shorter way round.
nos::Transform blend(const nos::Transform& a, const nos::Transform& b, float t) {
    auto mix = [t](nos::Vec3 x, nos::Vec3 y) { return x + (y - x) * t; };
    nos::Quat to = b.rotation;
    float dot = a.rotation.x * to.x + a.rotation.y * to.y + a.rotation.z * to.z + a.rotation.w * to.w;
    if (dot < 0.0f) to = {-to.x, -to.y, -to.z, -to.w};
    nos::Quat q{a.rotation.x + (to.x - a.rotation.x) * t, a.rotation.y + (to.y - a.rotation.y) * t,
                a.rotation.z + (to.z - a.rotation.z) * t, a.rotation.w + (to.w - a.rotation.w) * t};
    float length = std::sqrt(q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w);
    if (length > 0.0f) q = {q.x / length, q.y / length, q.z / length, q.w / length};
    return {mix(a.translation, b.translation), q, mix(a.scale, b.scale)};
}

}  // namespace

void EventZone::on_overlap_begin(nos::Entity other) {
    if (other != world.player_pawn() || (once && done)) {
        return;
    }
    done = true;
    // Waits, then does it: a routine of its own, gone if the zone is removed.
    routines.start(nos::Routine().wait(delay).then([this] { fire(); }));
}

void EventZone::on_end() {
    if (text_screen) widgets.remove(text_screen);
}

void EventZone::fire() {
    // An object the level doesn't have is none (the engine warns as play starts).
    for (const nos::EventCall& call : tell) {
        if (call.object && !call.event.empty()) events.send(call.object, call.event);
    }
    if (!tag.empty()) {
        std::vector<nos::Entity> tagged = world.all_with_tag(tag);
        for (nos::Entity found : tagged) {
            events.send(found, tag_event);
        }
        if (tagged.empty()) {
            log.warning("there is no object tagged \"" + tag + "\"");
        }
    }
    if (!text.empty()) {
        show_text();
    }
    if (move) {
        start_move();
    }
    if (!prefab.empty()) {
        std::optional<nos::Transform> at = transform.get_of(prefab_at ? prefab_at : self);
        if (at) {
            at->scale = nos::Vec3::one();
            if (!prefab_at) {
                // The zone's place is the middle of its volume: down to the floor under it.
                nos::Vec3 below = at->translation - nos::Vec3::unit_y() * 20.0f;
                if (std::optional<nos::Hit> floor = physics.cast_ray(at->translation, below, {world.player_pawn()})) {
                    at->translation = floor->point;
                }
            }
            world.spawn_prefab(prefab, *at);
        }
    }
    if (push) {
        throw_at_player();
    }
}

void EventZone::show_text() {
    // A screen of its own: another zone's line goes on showing under it. The
    // one before goes with its screen, which leaves nothing behind.
    if (text_screen) widgets.remove(text_screen);
    text_screen = widgets.create_on_screen(1);
    nos::Entity line = widgets.add(text_screen, nos::WidgetType::Text, "Zone Text");
    widgets.set_anchor(line, nos::Anchor::Bottom);
    widgets.set_position(line, 0.0f, -110.0f);
    widgets.set_font(line, "", 26.0f);
    widgets.set_colour(line, {0.86f, 0.84f, 0.78f});
    widgets.set_shadow(line, 2.0f, 2.0f);
    widgets.set_text_alignment(line, nos::Align::Centre);
    widgets.set_text(line, text);
    nos::Entity this_line = text_screen;
    routines.start(nos::Routine().wait(text_seconds).then([this, this_line] {
        if (text_screen == this_line) {
            widgets.remove(text_screen);
            text_screen = nos::Entity();
        }
    }));
}

void EventZone::start_move() {
    std::optional<nos::Transform> from = transform.get_of(move);
    std::optional<nos::Transform> to = move_to ? transform.get_of(move_to) : std::nullopt;
    if (!from || !to) {
        log.warning("EventZone: move needs a thing and a place to move it to (move_to)");
        return;
    }
    nos::Transform end = *to;
    end.scale = from->scale;
    if (move_seconds <= 0.0f) {
        transform.set_of(move, end);
        return;
    }
    const float started = world.time_seconds();
    const nos::Transform start = *from;
    const nos::Entity what = move;
    const float seconds = move_seconds;
    routines.start(nos::Routine().wait_until([this, start, end, started, what, seconds] {
        float t = std::clamp((world.time_seconds() - started) / seconds, 0.0f, 1.0f);
        // Starting and stopping softly.
        transform.set_of(what, blend(start, end, t * t * (3.0f - 2.0f * t)));
        return t >= 1.0f;
    }));
}

void EventZone::throw_at_player() {
    std::optional<nos::Vec3> from = transform.location_of(push);
    std::optional<nos::Vec3> to = transform.location_of(world.player_pawn());
    if (!from || !to) {
        return;
    }
    nos::Vec3 toward = *to - *from;
    toward.y = 0.0f;
    // A little up, so it leaves what it stands on rather than scraping it.
    nos::Vec3 throw_velocity = (toward.normalized() + nos::Vec3::unit_y() * 0.3f) * push_speed;
    // A change of speed, so a heavy crate flies as far as a light one; warns
    // by itself if `push` doesn't simulate physics.
    physics.add_impulse(push, throw_velocity, true);
}
