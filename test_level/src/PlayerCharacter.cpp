#include "PlayerCharacter.h"

void PlayerCharacter::on_begin() {
    // The keys of its actions are the project's ("Player" in Project Settings >
    // Input); the engine has turned that context on as play started.
    camera.set_view_pitch_limits(pitch_min, pitch_max);
    movement.set_max_walk_speed(walk_speed);
    use_view();
    start_ = transform.get();
}

void PlayerCharacter::on_fell_out_of_level() {
    // Back where play began, standing still, rather than removed (the engine's own).
    transform.teleport(self, start_);
}

void PlayerCharacter::on_tick(float dt) {
    // The view turns first, so walking goes where it faces now.
    // Look's value is how far the mouse moved, y up; inverted, y down.
    nos::Vec3 turn = input.action_value("Look") * look_sensitivity;
    motion.add_yaw_input(turn.x);
    motion.add_pitch_input(invert_look ? -turn.y : turn.y);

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

void PlayerCharacter::use_view() {
    camera.set_arm_length(third_person ? arm_length : 0.0f);
    movement.set_orient_to_movement(third_person);
}
