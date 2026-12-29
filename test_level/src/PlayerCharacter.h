#pragma once
#include <string>
#include <vector>
#include <nos/actor.hpp>

/// The player's controls: looking, walking, running, jumping and the first /
/// third person view. The Apartment's player class (Level Settings > Game), so the
/// level's Player is one; it can also be put on a Player in Properties. It reads
/// these input actions, whose
/// keys are the project's (Project Settings > Input, `project.ron`: the mapping
/// context "Player"), so they can change without this code changing:
///
/// - "Look" (the mouse's movement, MouseXY): turns the view, `look_sensitivity`
///   radians a pixel, up and down within `pitch_min` and `pitch_max`; with
///   `invert_look`, pushing the mouse away looks down. The player's own settings
///   (`settings`, kept between runs, set from the options menu's MOUSE: SPEED
///   and INVERT) multiply it and turn it the other way.
/// - "Move" (W, S, D, A, giving 0 1 0, 0 -1 0, 1 0 0, -1 0 0): walks the way the
///   view faces, kept level.
/// - "Run" (Shift): walks at `run_speed` while held, else `walk_speed`.
/// - "Jump" (Space): jumps when standing.
/// - "SwitchView" (V): first person, or the view `arm_length` behind the eyes,
///   turning to face the way it walks.
/// - "FreeMouse" (Escape): frees the mouse, to get out of the window; "TakeMouse"
///   (the left button): takes it back. (In the editor's Play, Esc is the
///   editor's Stop and Shift+F1 frees the mouse, as in Unreal.)
///
/// Its steps make noise for those that listen (hearing.emit, tagged "steps"): one
/// each `noise_stride` metres walked, as loud as `step_noise`, or `run_noise` while
/// faster than it walks.
///
/// Its console command `walk_speed` (typed in the editor's Console or the game's
/// console, Project Settings > Input > Console Key) says how fast it walks, or with a
/// number sets it: `walk_speed 6`, metres a second, as the walk_speed field.
///
/// Falling below the level's kill height (Level Settings > World), it's put back
/// where it began this play, standing still, instead of being removed.
///
/// The event "hold" takes its controls away and turns its view to who sent it
/// (`hold_turn_speed`), as the Stalker does when it catches the player; "release"
/// gives them back.
///
/// Written from general engine functions (input actions, motion.add_yaw_input,
/// motion.add_pitch_input, camera.set_view_pitch_limits, motion.add_input,
/// motion.control_rotation, movement.set_max_walk_speed, movement.jump,
/// movement.set_orient_to_movement, camera.set_arm_length,
/// input.set_mouse_captured, transform.teleport, on_fell_out_of_level,
/// movement.velocity, hearing.emit, console.add_command, settings.number,
/// settings.flag): the
/// engine reads none of these keys, nor the mouse, itself.
class PlayerCharacter : public nos::Character {
public:
    /// Walking.
    float walk_speed = 4.0f;
    /// Running, with the action "Run" held.
    float run_speed = 8.0f;
    /// How far behind the eyes the third person view is.
    float arm_length = 4.5f;
    /// Starts in third person.
    bool third_person = false;
    /// Radians the view turns for each pixel the mouse moves.
    float look_sensitivity = 0.0025f;
    /// Pushing the mouse away looks down.
    bool invert_look = false;
    /// The player's setting (settings.number, kept between runs: the options
    /// menu's mouse SPEED) `look_sensitivity` is multiplied by; 1 while there's none.
    std::string mouse_speed_setting = "mouse_speed";
    /// The player's setting (settings.flag: the options menu's mouse INVERT)
    /// that, on, turns the view up and down the other way from `invert_look`.
    std::string invert_mouse_setting = "invert_mouse";
    /// How far down the view turns.
    float pitch_min = -1.45f;
    /// How far up the view turns.
    float pitch_max = 1.45f;
    /// How loud a step is to those that listen, walking (1: as far as their hearing range).
    float step_noise = 0.3f;
    /// How loud a step is running.
    float run_noise = 1.0f;
    /// Metres walked between two steps' noises.
    float noise_stride = 1.5f;
    /// How fast its view turns to who holds it: the share of the way left, each second.
    float hold_turn_speed = 6.0f;

    static void fields(nos::Fields<PlayerCharacter>& f) {
        f.add("walk_speed", &PlayerCharacter::walk_speed).units(nos::Unit::MetresPerSecond).clamp_min(0);
        f.add("run_speed", &PlayerCharacter::run_speed).units(nos::Unit::MetresPerSecond).clamp_min(0);
        f.add("arm_length", &PlayerCharacter::arm_length).units(nos::Unit::Metres).clamp_min(0);
        f.add("third_person", &PlayerCharacter::third_person);
        f.add("look_sensitivity", &PlayerCharacter::look_sensitivity).clamp_min(0);
        f.add("invert_look", &PlayerCharacter::invert_look);
        f.add("mouse_speed_setting", &PlayerCharacter::mouse_speed_setting);
        f.add("invert_mouse_setting", &PlayerCharacter::invert_mouse_setting);
        f.add("pitch_min", &PlayerCharacter::pitch_min).units(nos::Unit::Radians);
        f.add("pitch_max", &PlayerCharacter::pitch_max).units(nos::Unit::Radians);
        f.add("step_noise", &PlayerCharacter::step_noise).clamp_min(0);
        f.add("run_noise", &PlayerCharacter::run_noise).clamp_min(0);
        f.add("noise_stride", &PlayerCharacter::noise_stride).units(nos::Unit::Metres).clamp_min(0.1);
        f.add("hold_turn_speed", &PlayerCharacter::hold_turn_speed).clamp_min(0);
    }

    /// What its on_event answers.
    static void answers(nos::EventList& e) {
        e.add("hold", "Takes the player's controls and turns their view to who sent it");
        e.add("release", "Gives the player's controls back");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_tick(float dt) override;
    void on_fell_out_of_level() override;

private:
    /// Puts the view and the way the body turns as `third_person` says.
    void use_view();
    /// A step's noise each noise_stride metres walked across the floor.
    void make_step_noise(float dt);
    /// Turns the view a step toward `held_by_`'s head.
    void turn_to_holder(float dt);
    /// The console command walk_speed: says the walking speed, or sets it to the number typed.
    void walk_speed_command(const std::vector<std::string>& words);
    /// Who holds it, if anyone.
    nos::Entity held_by_;
    /// Metres walked since the last step's noise.
    float walked_ = 0.0f;
    /// Where it began this play.
    nos::Transform start_;
};
