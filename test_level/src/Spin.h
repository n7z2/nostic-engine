#pragma once
#include <nos/actor.hpp>

/// Turns its component, and what's on it, round the component's own up (its Y) at a
/// steady speed: a fan, a wheel, a sign. Turn the component in Properties to turn
/// round another way. A component's class (Properties > Components > + Add > Spin),
/// so an object can have it beside a class of its own; put it on a Movable object, as
/// a Static one's baked light stays where it was baked. Unreal:
/// URotatingMovementComponent.
class Spin : public nos::Component {
public:
    /// How fast it turns; less than 0 the other way.
    float speed = 90.0f;
    /// Turns its whole object round the object's own up instead of only this
    /// component (Unreal's movement components move their actor's root).
    bool moves_object = false;

    static void fields(nos::Fields<Spin>& f) {
        f.add("speed", &Spin::speed).units(nos::Unit::DegreesPerSecond);
        f.add("moves_object", &Spin::moves_object);
    }

    void on_tick(float dt) override;
};
