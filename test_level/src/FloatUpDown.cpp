#include "FloatUpDown.h"

#include <cmath>

void FloatUpDown::on_begin() { moved = moves_object ? components.owner_of(self) : self; }

void FloatUpDown::on_tick(float dt) {
    if (seconds <= 0.0f) return;
    time = std::fmod(time + dt, seconds);
    float now = height * std::sin(time / seconds * 6.2831853f);
    // Its transform is from what it's on, so up is that one's up.
    auto place = transform.get_of(moved);
    if (!place) return;
    place->translation += nos::Vec3::unit_y() * (now - up);
    up = now;
    transform.set_of(moved, *place);
}
