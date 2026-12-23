#pragma once
#include <nos/actor.hpp>

/// Turns its component, and what's on it, round the component's own up (its Y) at a
/// steady speed: a fan, a wheel, a sign. Turn the component in Properties to turn
/// round another way. A component's class (Properties > Components > + Add > Spin),
/// so an object can have it beside a class of its own.
class Spin : public nos::Component {
public:
    /// How fast it turns; less than 0 the other way.
    float speed = 90.0f;

    static void fields(nos::Fields<Spin>& f) {
        f.add("speed", &Spin::speed).units(nos::Unit::DegreesPerSecond);
    }

    void on_tick(float dt) override;
};
