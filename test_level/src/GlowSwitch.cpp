#include "GlowSwitch.h"

void GlowSwitch::on_begin() {
    if (start_off) {
        waiting = true;
        start_dark(30);
    }
}

void GlowSwitch::start_dark(int tries) {
    // A stopgap until play begins once the level's files are read (roadmap item 48):
    // then on_begin can go dark at once, and this goes.
    if (!waiting) return;
    // Read when it gives its glow or colour; a material neither glowing nor with a
    // colour parameter goes dark after the last try all the same.
    bool known = rendering.material_number(self, slot, glow_parameter) > 0.0f
        || rendering.material_colour(self, slot, colour_parameter).a > 0.0f;
    if (known || tries <= 0) {
        waiting = false;
        set_on(false);
        return;
    }
    timers.after(0.1f, [this, tries] { start_dark(tries - 1); });
}

void GlowSwitch::on_event(const std::string& name, nos::Entity /*from*/) {
    if (name == "turn_on" || name == "turn_off" || name == "toggle") waiting = false;
    if (name == "turn_on") set_on(true);
    else if (name == "turn_off") set_on(false);
    else if (name == "toggle") set_on(!on);
}

void GlowSwitch::set_on(bool glows) {
    if (glows == on) return;
    on = glows;
    if (glows) {
        // Its slots given their files again: its own values dropped, the files' shared
        // (Unreal: SetMaterial over the dynamic instance).
        std::vector<std::string> slots = slot.empty() ? rendering.material_slots(self) : std::vector<std::string>{slot};
        for (const std::string& s : slots) {
            std::string file = rendering.material_of(self, s);
            if (!file.empty()) rendering.set_material(self, s, file);
        }
        return;
    }
    // Its colour as it glows now, before the glow goes (none while its file is being
    // read: then only the glow goes, the colour as it is).
    nos::Colour lit = rendering.material_colour(self, slot, colour_parameter);
    if (!rendering.set_material_number(self, slot, glow_parameter, 0.0f)) {
        log.warning("GlowSwitch: its material has no number parameter \"" + glow_parameter + "\"");
    }
    if (colour_parameter.empty() || lit.a <= 0.0f) return;
    nos::Colour colour{lit.r * dark_shade, lit.g * dark_shade, lit.b * dark_shade, lit.a};
    rendering.set_material_colour(self, slot, colour_parameter, colour);
}
