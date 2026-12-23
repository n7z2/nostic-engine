#include "OpenClose.h"

#include <algorithm>

void OpenClose::on_begin() {
    moved = moves_object ? components.owner_of(self) : self;
    shut = transform.get_of(moved).value_or(nos::Transform{});
    open = start_open;
    share = start_open ? 1.0f : 0.0f;
    if (start_open) transform.set_of(moved, at(share));
}

void OpenClose::on_event(const std::string& name, nos::Entity /*from*/) {
    if (name == "open") go(true);
    else if (name == "close") go(false);
    else if (name == "toggle") go(!open);
}

void OpenClose::go(bool to_open) {
    if (to_open == open) return;
    open = to_open;
    sound.play(open ? open_sound : close_sound);
}

nos::Transform OpenClose::at(float amount) const {
    // Softly: slow at both ends (smoothstep).
    float eased = amount * amount * (3.0f - 2.0f * amount);
    nos::Transform place = shut;
    place.translation += shut.rotation * (nos::Vec3(slide_x, slide_y, slide_z) * eased);
    place.rotation = shut.rotation * nos::Quat::from_rotation_y(nos::radians(angle * eased));
    return place;
}

void OpenClose::on_tick(float dt) {
    float target = open ? 1.0f : 0.0f;
    if (share == target) return;
    float step = seconds > 0.0f ? dt / seconds : 1.0f;
    share = std::clamp(share + (open ? step : -step), 0.0f, 1.0f);
    transform.set_of(moved, at(share));
}
