// A class only for tests/classes.rs, not one of the Apartment's: it tries an object's
// components from C++ and tags itself with what they did. It has two components:
// "Bulb" (a Point Light) and "Doorway" (a Collision Volume), and a crate falls into
// the Doorway.
// - When it begins: "FoundBulb" if it finds Bulb by name, "NoShade" if it finds no
//   Shade, "Owner" if Bulb's owner is itself, "Two" if it has two, "Named" if the
//   second is called Doorway, "Brighter" after it sets Bulb's intensity to 3.
// - When the crate is in the Doorway: "InCrate", and "Overlapping" if
//   physics.is_overlapping says so too.
#include <nos/actor.hpp>

class ComponentProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;

    void on_begin() override {
        nos::Entity bulb = components.find(self, "Bulb");
        if (bulb) tags.add(self, "FoundBulb");
        if (!components.find(self, "Shade")) tags.add(self, "NoShade");
        if (components.owner_of(bulb) == self) tags.add(self, "Owner");
        std::vector<nos::Entity> all = components.list(self);
        if (all.size() == 2) tags.add(self, "Two");
        if (all.size() == 2 && components.name_of(all[1]) == "Doorway") tags.add(self, "Named");
        light.set_intensity(bulb, 3.0f);
        if (light.intensity(bulb) == 3.0f) tags.add(self, "Brighter");
    }

    void on_overlap_begin(nos::Entity other) override {
        if (other == world.find("Crate")) tags.add(self, "InCrate");
        if (physics.is_overlapping(other)) tags.add(self, "Overlapping");
    }
};

extern "C" const NosClass* const* component_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(ComponentProbe)};
    *count = 1;
    return list;
}
