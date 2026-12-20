#pragma once
#include <optional>
#include <nos/actor.hpp>

/// Where things are taken from and put down, for Hands and the Inventory: plain
/// functions, given the calling class's own groups.
namespace placing {

/// How a thing lay before it was taken: its turn, and the box it filled from its
/// origin.
struct Lying {
    nos::Quat rotation;
    nos::Vec3 middle;
    nos::Vec3 half_size = nos::Vec3(0.05f, 0.05f, 0.05f);
};

/// How `thing` lies now.
Lying lying_now(const nos::TransformGroup& transform, nos::Entity thing);

/// The line the player looks along: from their eyes in first person; in third, where
/// the view is behind them, from where its line passes them.
struct ViewLine {
    nos::Vec3 start;
    nos::Vec3 ahead;
};
ViewLine view_line(const nos::CameraGroup& camera, const nos::TransformGroup& transform, nos::Entity player);

/// Where `thing`, which doesn't collide now, goes to stand on what was hit, `lift`
/// above it: nothing if that doesn't face up or something solid is there.
std::optional<nos::Vec3> room_on(nos::PhysicsGroup& physics, const nos::Hit& on, const Lying& lying, nos::Entity thing,
                                 float lift);

/// Where `thing` goes in front of the player, and whether it stands on something there:
/// else it's in the air, to fall. Nothing if there's no room at all.
struct Place {
    nos::Vec3 at;
    bool stands = false;
};
std::optional<Place> in_front(nos::PhysicsGroup& physics, const ViewLine& view, nos::Entity player, const Lying& lying,
                              nos::Entity thing, float lift);

}  // namespace placing
