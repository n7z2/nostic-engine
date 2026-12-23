#include "Spin.h"

void Spin::on_tick(float dt) {
    nos::Entity moved = moves_object ? components.owner_of(self) : self;
    // Its place is from what it's on: turned round its own up, where it is.
    auto place = transform.get_of(moved);
    if (!place) return;
    place->rotation = place->rotation * nos::Quat::from_rotation_y(nos::radians(speed * dt));
    transform.set_of(moved, *place);
}
