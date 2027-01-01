#pragma once
#include <nos/actor.hpp>

/// The player's flashlight: a beam held low and to the right of the eyes that
/// follows where the player looks, turning after the view a little as if
/// carried, switched on and off with F. Put it on an object of its own (the
/// Apartment's "Flashlight", an Empty next to the Player): its object becomes
/// the light and is attached to the root of the player's view arm (the eyes),
/// so it shines from the player in third person too.
///
/// F is the action "Flashlight", its key the project's (Project Settings >
/// Input, the mapping context "Flashlight").
///
/// Switched on, it can flicker before it shines steadily, as a cheap flashlight
/// does: its Switch On curve says how bright it is, a share of its intensity,
/// over the seconds since it was switched on.
///
/// Written from general engine functions (input actions, light.add_spot_light,
/// light.set_intensity / set_colour / set_range / set_cone_angle /
/// set_fades_evenly / set_fog_glow / set_visible, camera.arm_object,
/// transform.attach, transform.set_attach_lag, curves.value / time_range): the
/// engine has no flashlight and reads no F itself.
class Flashlight : public nos::Actor {
public:
    /// On as play starts.
    bool starts_on = false;
    /// How bright the beam is.
    float intensity = 1.8f;
    /// The beam's colour, 0 to 1, as a colour picker.
    float red = 1.0f;
    /// The beam's colour, 0 to 1, as a colour picker.
    float green = 0.95f;
    /// The beam's colour, 0 to 1, as a colour picker.
    float blue = 0.82f;
    /// How far the beam reaches.
    float range = 14.0f;
    /// From the beam's middle to its edge.
    float cone_angle = 24.0f;
    /// Lit per pixel, the beam fades evenly over its range, as it does per vertex.
    /// Off, it fades as a real lamp's: a wall right in front of it turns white.
    bool fades_evenly = true;
    /// Lit per pixel, how much the beam shows in volumetric fog: 1 as much as any
    /// light, less keeps the air right in front of the eyes dark.
    float fog_glow = 0.5f;
    /// How quickly the beam turns after the view (0: at once). Lower feels heavier.
    float follow_speed = 14.0f;
    /// How far right of the eyes it's held.
    float hand_right = 0.2f;
    /// How far below the eyes it's held.
    float hand_below = 0.25f;
    /// How bright it is as it's switched on, as a share of its intensity (1 as
    /// bright), over the seconds since: a number curve. After the curve's last key,
    /// as the curve says (held, or repeated for one that never stops flickering).
    /// None shines steadily at once.
    std::string switch_on;

    static void fields(nos::Fields<Flashlight>& f) {
        f.add("starts_on", &Flashlight::starts_on);
        f.add("intensity", &Flashlight::intensity).clamp_min(0);
        f.add("red", &Flashlight::red).clamp_min(0).clamp_max(1);
        f.add("green", &Flashlight::green).clamp_min(0).clamp_max(1);
        f.add("blue", &Flashlight::blue).clamp_min(0).clamp_max(1);
        f.add("range", &Flashlight::range).units(nos::Unit::Metres).clamp_min(0);
        f.add("cone_angle", &Flashlight::cone_angle).units(nos::Unit::Degrees).clamp_min(1).clamp_max(89);
        f.add("fades_evenly", &Flashlight::fades_evenly);
        f.add("fog_glow", &Flashlight::fog_glow).clamp_min(0);
        f.add("follow_speed", &Flashlight::follow_speed).clamp_min(0);
        f.add("hand_right", &Flashlight::hand_right).units(nos::Unit::Metres);
        f.add("hand_below", &Flashlight::hand_below).units(nos::Unit::Metres);
        f.add("switch_on", &Flashlight::switch_on).asset(nos::AssetKind::Curve);
    }

    void on_begin() override;
    void on_tick(float dt) override;

private:
    bool on = false;
    /// The root of the view's arm it's attached to.
    nos::Entity arm;
    /// Seconds since it was switched on, and whether its switch_on curve is there
    /// to follow.
    float since_on = 0.0f;
    bool follows_curve = false;

    /// Attaches it to the root of the player's view arm, at the eyes.
    void hold();
    /// Switches it on or off, from the start of its switch_on curve.
    void set_on(bool now);
    /// How bright it is now, from its switch_on curve.
    void shine();
};
