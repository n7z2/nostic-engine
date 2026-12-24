#include "Door.h"

#include <algorithm>

#include "Inventory.h"

void Door::on_begin() {
    if (key && !key->kept) log.warning(key.name() + " can't be its key: an item that isn't kept is never in the inventory");
    closed = transform.get();
    auto bounds = transform.bounds_of(self);
    if (!bounds) return;
    // Its size in its own directions (doors are set square to the world).
    nos::Vec3 middle = closed.rotation.inverse() * (bounds->center - closed.translation);
    nos::Vec3 half = closed.rotation.inverse() * bounds->half_size;
    half = nos::Vec3(std::abs(half.x), std::abs(half.y), std::abs(half.z));
    // From 30% to 95% of the way from the hinge, not at the top or bottom: what
    // it would hit as it swings. Half as thick as it is, so someone only
    // touching it (leaning on it, standing where it shuts) isn't in the way.
    float away = hinge >= 0.0f ? -1.0f : 1.0f;
    float width = half.x * 2.0f;
    nos::Vec3 sweep_middle(middle.x + away * width * 0.125f, middle.y, middle.z);
    nos::Vec3 sweep_half_size(width * 0.325f, half.y * 0.85f, half.z * 0.5f);
    // A volume on the door, which swings with it, notices them. Its size is
    // before the door's scale.
    auto unscaled = [&](nos::Vec3 v) {
        nos::Vec3 s = closed.scale;
        return nos::Vec3(s.x != 0.0f ? v.x / s.x : 0.0f, s.y != 0.0f ? v.y / s.y : 0.0f, s.z != 0.0f ? v.z / s.z : 0.0f);
    };
    auto sweep = nos::CollisionVolume::cuboid(unscaled(sweep_half_size)).at(unscaled(sweep_middle));
    // People and things that can be pushed, not other moving parts (another
    // door swinging into this one would leave both waiting): the game's filter
    // in Project Settings > Collision.
    sweep.filter = "Door Sweep";
    physics.set_volume(self, sweep);
}

nos::Transform Door::at_angle(float degrees) const {
    // Turn around the hinge instead of the middle.
    nos::Vec3 hinge_at = nos::Vec3::unit_x() * hinge;
    nos::Quat swing = nos::Quat::from_rotation_y(nos::radians(degrees));
    nos::Transform at = closed;
    at.rotation = closed.rotation * swing;
    at.translation += closed.rotation * (hinge_at - swing * hinge_at);
    return at;
}


bool Door::opens_with(const Inventory* inventory) const {
    return inventory && inventory->has(key);
}

void Door::use(nos::Entity by) {
    if (locked) {
        if (!opens_with(components.get<Inventory>(world.first_with_tag("Inventory")))) {
            tried = true;
            sound.play(locked_sound);
            make_noise();
            return;
        }
        locked = false;
        sound.play(unlock_sound);
    }
    if (open) open = false;
    else open_away_from(by);
}

void Door::open_away_from(nos::Entity by) {
    if (open) return;
    open = true;
    if (auto user = transform.location_of(by)) {
        nos::Vec3 offset = closed.rotation.inverse() * (*user - closed.translation);
        backwards = offset.z > 0.0f;
    }
}

bool Door::is_fully_open() const {
    return open && current == (backwards ? -angle : angle);
}

void Door::make_noise() {
    // Not a sound (that's played too): what a monster or a guard can hear.
    if (noise_loudness > 0.0f) hearing.emit(transform.location(), noise_loudness, 0.0f, "door");
}

void Door::on_event(const std::string& name, nos::Entity from) {
    if (name == "use") use(from);
    else if (name == "open") open_away_from(from);
    else if (name == "close") open = false;
    else if (name == "lock") locked = true;
    else if (name == "unlock") locked = false;
}

void Door::on_tick(float dt) {
    // So others can tell from its tags: Hands shows "Close" instead of "Open".
    if (open != tagged_open) {
        tagged_open = open;
        if (open) tags.add(self, "Open");
        else tags.remove(self, "Open");
    }
    // Hands says it's locked once the player knows.
    if (!locked) tried = false;
    if (tried != tagged_locked) {
        tagged_locked = tried;
        if (tried) tags.add(self, "Locked");
        else tags.remove(self, "Locked");
    }
    float target = !open ? 0.0f : backwards ? -angle : angle;
    if (current == target) {
        return;
    }
    if (!physics.overlapping().empty()) {
        return;  // someone in its way: waits until they move
    }
    float step = speed * dt;
    float next = current + std::clamp(target - current, -step, step);
    nos::Transform at = at_angle(next);
    if (current == 0.0f) {
        sound.play(open_sound);
        make_noise();
    }
    current = next;
    if (current == 0.0f) {
        sound.play(close_sound);
        make_noise();
    }
    transform.set(at);
}
