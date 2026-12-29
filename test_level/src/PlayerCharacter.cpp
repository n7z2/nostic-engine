#include "PlayerCharacter.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>

void PlayerCharacter::on_begin() {
    // The keys of its actions are the project's ("Player" in Project Settings >
    // Input); the engine has turned that context on as play started.
    camera.set_view_pitch_limits(pitch_min, pitch_max);
    movement.set_max_walk_speed(walk_speed);
    use_view();
    start_ = transform.get();
    console.add_command("walk_speed", "Says how fast the player walks, or sets it: walk_speed 6 (metres a second)",
                        [this](const std::vector<std::string>& words) { walk_speed_command(words); });
}

namespace {
/// "walks at 4.5 m/s": the speed as few digits as it needs.
std::string walks_at(float speed) {
    char text[32];
    std::snprintf(text, sizeof text, "walks at %g m/s", speed);
    return text;
}
}  // namespace

void PlayerCharacter::walk_speed_command(const std::vector<std::string>& words) {
    if (words.empty()) {
        log.info(walks_at(walk_speed));
        return;
    }
    char* end = nullptr;
    float speed = std::strtof(words[0].c_str(), &end);
    if (end == words[0].c_str() || *end != '\0' || !std::isfinite(speed) || speed < 0.0f) {
        log.warning("walk_speed and a number of metres a second, 0 or more: walk_speed 6");
        return;
    }
    walk_speed = speed;
    // Running, it's used as Run is let go of.
    if (!input.is_action_down("Run")) movement.set_max_walk_speed(walk_speed);
    log.info(walks_at(walk_speed));
}

void PlayerCharacter::on_fell_out_of_level() {
    // Back where play began, standing still, rather than removed (the engine's own).
    transform.teleport(self, start_);
}

void PlayerCharacter::on_event(const std::string& name, nos::Entity from) {
    if (name == "hold") held_by_ = from;
    else if (name == "release") held_by_ = nos::Entity();
}

void PlayerCharacter::on_tick(float dt) {
    if (held_by_) {
        turn_to_holder(dt);
        return;
    }
    // The view turns first, so walking goes where it faces now.
    // Look's value is how far the mouse moved, y up; inverted, y down. The
    // player's mouse speed and inverting are theirs, kept between runs.
    float speed = std::max(0.0f, settings.number(mouse_speed_setting, 1.0f));
    bool inverted = invert_look != settings.flag(invert_mouse_setting, false);
    nos::Vec3 turn = input.action_value("Look") * (look_sensitivity * speed);
    motion.add_yaw_input(turn.x);
    motion.add_pitch_input(inverted ? -turn.y : turn.y);

    // Ahead and right of where the player looks, kept level.
    nos::Quat look = motion.control_rotation();
    nos::Vec3 ahead = look * nos::Vec3(0.0f, 0.0f, -1.0f);
    nos::Vec3 right = look * nos::Vec3::unit_x();
    ahead = nos::Vec3(ahead.x, 0.0f, ahead.z).normalized();
    right = nos::Vec3(right.x, 0.0f, right.z).normalized();
    nos::Vec3 move = input.action_value("Move");
    if (move != nos::Vec3::zero()) {
        motion.add_input(ahead, move.y);
        motion.add_input(right, move.x);
    }

    // Only as Run goes down and up, so other code can still slow the player.
    if (input.action_started("Run")) movement.set_max_walk_speed(run_speed);
    if (input.action_completed("Run")) movement.set_max_walk_speed(walk_speed);
    if (input.action_started("Jump")) movement.jump();
    // The mouse is taken as play starts; the engine frees it for no key itself.
    if (input.action_started("FreeMouse")) input.set_mouse_captured(false);
    if (input.action_started("TakeMouse")) input.set_mouse_captured(true);
    if (input.action_started("SwitchView")) {
        third_person = !third_person;
        use_view();
    }
    make_step_noise(dt);
}

void PlayerCharacter::make_step_noise(float dt) {
    nos::Vec3 going = movement.velocity();
    going.y = 0.0f; // across the floor: not falling or jumping
    float speed = going.length();
    if (speed < 0.5f) {
        walked_ = 0.0f;
        return;
    }
    walked_ += speed * dt;
    if (walked_ < noise_stride) {
        return;
    }
    walked_ = 0.0f;
    float loudness = speed > walk_speed + 0.5f ? run_noise : step_noise;
    if (loudness > 0.0f) hearing.emit(transform.location(), loudness, 0.0f, "steps");
}

void PlayerCharacter::turn_to_holder(float dt) {
    auto holder = transform.location_of(held_by_);
    if (!holder) {
        held_by_ = nos::Entity(); // gone: the controls come back
        return;
    }
    // Toward its head, from where the view is now.
    nos::Transform view = camera.view_point();
    nos::Vec3 to = *holder + nos::Vec3(0.0f, 1.5f, 0.0f) - view.translation;
    nos::Vec3 ahead = view.forward();
    auto yaw_of = [](nos::Vec3 v) { return std::atan2(-v.x, -v.z); };
    auto pitch_of = [](nos::Vec3 v) { return std::atan2(v.y, std::sqrt(v.x * v.x + v.z * v.z)); };
    float yaw = yaw_of(to) - yaw_of(ahead);
    const float pi = 3.14159265f;
    while (yaw > pi) yaw -= 2.0f * pi;
    while (yaw < -pi) yaw += 2.0f * pi;
    float share = std::fmin(1.0f, hold_turn_speed * dt);
    // (Turning right is a positive yaw input, a smaller yaw.)
    motion.add_yaw_input(-yaw * share);
    motion.add_pitch_input((pitch_of(to) - pitch_of(ahead)) * share);
}

void PlayerCharacter::use_view() {
    camera.set_arm_length(third_person ? arm_length : 0.0f);
    movement.set_orient_to_movement(third_person);
}
