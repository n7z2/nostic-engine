#include "Flashlight.h"

void Flashlight::on_begin() {
    light.add_spot_light(self);
    light.set_intensity(self, intensity);
    light.set_colour(self, nos::Colour(red, green, blue));
    light.set_range(self, range);
    light.set_cone_angle(self, cone_angle);
    light.set_fades_evenly(self, fades_evenly);
    light.set_fog_glow(self, fog_glow);
    // Only asked once: a curve that isn't there is said in the log once.
    follows_curve = !switch_on.empty() && curves.time_range(switch_on).has_value();
    set_on(starts_on);
    hold();
}

void Flashlight::on_tick(float dt) {
    if (input.action_started("Flashlight")) {
        set_on(!on);
    } else if (on && follows_curve) {
        since_on += dt;
        shine();
    }
    // There was no player yet as it began.
    if (!arm) hold();
}

void Flashlight::set_on(bool now) {
    on = now;
    since_on = 0.0f;
    if (on && follows_curve) shine();
    light.set_visible(self, on);
}

void Flashlight::shine() {
    light.set_intensity(self, intensity * curves.value(switch_on, since_on).value_or(1.0f));
}

void Flashlight::hold() {
    // The root of the view's arm: at the eyes and turned where the player
    // looks, in first and third person alike.
    arm = camera.arm_object();
    if (!arm) return;
    nos::Transform offset;
    offset.translation = nos::Vec3(hand_right, -hand_below, 0.0f);
    transform.attach(self, arm, offset);
    // It keeps up with the eyes at once, but turns after the view.
    transform.set_attach_lag(self, 0.0f, follow_speed);
}
