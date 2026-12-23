#include "Spin.h"

void Spin::on_tick(float dt) {
    // Its place is from its object: turned round its own up, where it is.
    nos::Transform place = transform.get();
    place.rotation = place.rotation * nos::Quat::from_rotation_y(nos::radians(speed * dt));
    transform.set(place);
}
