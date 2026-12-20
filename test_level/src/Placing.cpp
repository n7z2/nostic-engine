#include "Placing.h"

#include <algorithm>

namespace placing {

namespace {
/// How far ahead of the eyes a thing is put down, the first that has room.
constexpr float ahead_by[] = {0.9f, 0.7f, 0.5f};
/// How far below that something to stand on is looked for: the floor, from anyone's eyes.
constexpr float down_to = 2.2f;
/// How far below the eyes a thing is let go of where there's nothing under it.
constexpr float let_go_below = 0.4f;
/// A little smaller than it is, so it can touch what's next to it.
constexpr float snug = 0.9f;

/// `direction` along the ground, length 1; nothing if it's straight up or down.
std::optional<nos::Vec3> level(nos::Vec3 direction) {
    nos::Vec3 flat(direction.x, 0.0f, direction.z);
    if (flat.length() < 0.01f) return std::nullopt;
    return flat.normalized();
}
}  // namespace

Lying lying_now(const nos::TransformGroup& transform, nos::Entity thing) {
    Lying lying;
    auto at = transform.get_of(thing);
    if (!at) return lying;
    lying.rotation = at->rotation;
    if (auto bounds = transform.bounds_of(thing)) {
        lying.middle = bounds->center - at->translation;
        lying.half_size = bounds->half_size;
    }
    return lying;
}

ViewLine view_line(const nos::CameraGroup& camera, const nos::TransformGroup& transform, nos::Entity player) {
    nos::Transform view = camera.view_point();
    nos::Vec3 ahead = view.forward();
    nos::Vec3 start = view.translation;
    float flat = ahead.x * ahead.x + ahead.z * ahead.z;
    if (auto at = transform.location_of(player); at && flat > 1e-4f) {
        nos::Vec3 away = *at - view.translation;
        start += ahead * std::max(0.0f, (away.x * ahead.x + away.z * ahead.z) / flat);
    }
    return {start, ahead};
}

std::optional<nos::Vec3> room_on(nos::PhysicsGroup& physics, const nos::Hit& on, const Lying& lying, nos::Entity thing,
                                 float lift) {
    if (on.normal.y <= 0.7f) return std::nullopt;
    nos::Vec3 middle = on.point + nos::Vec3(0.0f, lift + lying.half_size.y, 0.0f);
    if (!physics.overlap_box(middle, lying.half_size * snug, nos::Quat(), {thing}).empty()) return std::nullopt;
    return middle - lying.middle;
}

std::optional<Place> in_front(nos::PhysicsGroup& physics, const ViewLine& view, nos::Entity player, const Lying& lying,
                              nos::Entity thing, float lift) {
    auto ahead = level(view.ahead);
    if (!ahead) return std::nullopt;
    // Nothing between the player and there, so nothing goes through a wall.
    auto reaches = [&](nos::Vec3 to) { return !physics.cast_ray(view.start, to, {player, thing}); };
    for (float far : ahead_by) {
        nos::Vec3 over = view.start + *ahead * far;
        if (!reaches(over)) continue;
        auto under = physics.cast_ray(over, over - nos::Vec3::unit_y() * down_to, {player, thing});
        if (!under) continue;
        if (auto at = room_on(physics, *under, lying, thing, lift)) return Place{*at, true};
    }
    for (float far : ahead_by) {
        nos::Vec3 middle = view.start + *ahead * far - nos::Vec3::unit_y() * let_go_below;
        if (reaches(middle) && physics.overlap_box(middle, lying.half_size, nos::Quat(), {thing}).empty()) {
            return Place{middle - lying.middle, false};
        }
    }
    return std::nullopt;
}

}  // namespace placing
