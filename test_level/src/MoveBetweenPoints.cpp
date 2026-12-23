#include "MoveBetweenPoints.h"

void MoveBetweenPoints::on_begin() {
    moved = moves_object ? components.owner_of(self) : self;
    here = transform.get_of(moved).value_or(nos::Transform{}).translation;
    stops = {here};
    // The points are in the world; a component's place is from its object.
    nos::Entity owner = components.owner_of(self);
    nos::Transform from = !moves_object ? transform.get_of(owner).value_or(nos::Transform{}) : nos::Transform{};
    auto per = [](float a, float b) { return b != 0.0f ? a / b : 0.0f; };
    for (nos::Entity point : points) {
        std::optional<nos::Vec3> at = transform.location_of(point);
        if (!at) {
            log.warning("one of its points isn't in the level: left out");
            continue;
        }
        nos::Vec3 local = from.rotation.inverse() * (*at - from.translation);
        stops.push_back(nos::Vec3(per(local.x, from.scale.x), per(local.y, from.scale.y), per(local.z, from.scale.z)));
    }
    going_to = 1;
    moving = start_moving;
    done = stops.size() < 2;
}

void MoveBetweenPoints::on_event(const std::string& name, nos::Entity /*from*/) {
    if (name == "start") moving = true;
    else if (name == "stop") moving = false;
}

bool MoveBetweenPoints::next_stop() {
    size_t last = stops.size() - 1;
    if (ping_pong) {
        if (!back && going_to == last) back = true;
        else if (back && going_to == 0) {
            if (!loop) return false;
            back = false;
        }
        going_to = back ? going_to - 1 : going_to + 1;
        return true;
    }
    if (going_to == last && !loop) return false;
    going_to = going_to == last ? 0 : going_to + 1;
    return true;
}

void MoveBetweenPoints::on_tick(float dt) {
    if (!is_moving()) return;
    if (waiting > 0.0f) {
        waiting -= dt;
        return;
    }
    nos::Vec3 was = here;
    // On past a point in the same frame, so it goes as fast through them; at most
    // round once a frame, should its points all be where it is.
    float step = speed * dt;
    for (size_t n = 0; n <= stops.size() && step > 0.0f && waiting <= 0.0f && !done; ++n) {
        nos::Vec3 way = stops[going_to] - here;
        float length = way.length();
        if (length > step) {
            here += way.normalized() * step;
            break;
        }
        here = stops[going_to];
        step -= length;
        waiting = wait;
        done = !next_stop();
    }
    // By how far it went, so what else moves it (a FloatUpDown) goes on doing so.
    auto place = transform.get_of(moved);
    if (!place) return;
    place->translation += here - was;
    transform.set_of(moved, *place);
}
