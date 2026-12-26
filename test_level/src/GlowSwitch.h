#pragma once
#include <nos/actor.hpp>

/// Turns the glow of its object's material off and on, as a lamp's shade or a neon
/// tube goes dark when its light is switched off: on the events "turn_off", "turn_on"
/// and "toggle" (from a zone's Tell, or events.send). Its material is a file whose
/// Parameters name a Glow (and a Colour, to dim it too): only this object's copy is
/// changed (rendering.set_material_number, set_material_colour), so every other object
/// showing the file keeps glowing; turned on, its slot is given its file again
/// (set_material), which drops its own values, and all is as placed again at Stop. Put a light
/// beside it and send that the same event. Unreal: a lamp Blueprint setting a scalar
/// parameter on its mesh's dynamic material instance.
class GlowSwitch : public nos::Actor {
public:
    /// The material slot it changes; "" for every one whose material has the parameters.
    std::string slot;
    /// The name of its material's Glow parameter.
    std::string glow_parameter = "Glow";
    /// The name of its material's Colour parameter, to dim it when dark; "" leaves its
    /// colour as it is.
    std::string colour_parameter = "Colour";
    /// Its colour when dark, as a share of its colour when lit: 0 black, 1 the same.
    float dark_shade = 0.6f;
    /// Dark as play starts.
    bool start_off = false;

    static void fields(nos::Fields<GlowSwitch>& f) {
        f.add("slot", &GlowSwitch::slot);
        f.add("glow_parameter", &GlowSwitch::glow_parameter);
        f.add("colour_parameter", &GlowSwitch::colour_parameter);
        f.add("dark_shade", &GlowSwitch::dark_shade).clamp_min(0).clamp_max(1);
        f.add("start_off", &GlowSwitch::start_off);
    }

    /// What its on_event answers (events.answered_by), each with what it does.
    static void answers(nos::EventList& e) {
        e.add("turn_on", "Its material glows again, as its file has it");
        e.add("turn_off", "Its material's glow goes off and its colour dims, for this object alone");
        e.add("toggle", "Off if it glows, else on");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;

    /// Glowing.
    bool is_on() const { return on; }

private:
    /// Glows (true) or goes dark.
    void set_on(bool glows);
    /// Goes dark for start_off once its material file is read (its colour known, to dim),
    /// looking again every tenth of a second, `tries` more times.
    void start_dark(int tries);

    bool on = true;
    /// start_off still waiting for its material: an event first wins.
    bool waiting = false;
};
