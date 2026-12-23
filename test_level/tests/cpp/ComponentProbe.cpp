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

// A component's class (nos::Component), on ComponentAdder's "Gate" (a Collision
// Volume, glow 2) and added by it from code; it tags its object:
// - "BeaconBegan" when it begins, "BeaconGlow2" if its glow is 2 from the level;
// - "BeaconSaw" when something comes into its own volume, "BeaconEnded" as it ends.
class Beacon : public nos::Component {
public:
    static constexpr bool ticks = false;
    float glow = 1.0f;

    static void fields(nos::Fields<Beacon>& f) { f.add("glow", &Beacon::glow); }

    void on_begin() override {
        tags.add(components.owner_of(self), "BeaconBegan");
        if (glow == 2.0f) tags.add(components.owner_of(self), "BeaconGlow2");
    }
    void on_overlap_begin(nos::Entity) override { tags.add(components.owner_of(self), "BeaconSaw"); }
    void on_end() override { tags.add(components.owner_of(self), "BeaconEnded"); }
};

// An object that adds and removes components from code and hears which of its
// volumes something came into. It has a component "Gate" (a Collision Volume with a
// Beacon), and a crate falls into it.
// - When it begins: "AddedLamp" if it added a Point Light named Lamp, "AddedBeacon"
//   for a Beacon, "NotAnObjectClass" if it can't add itself as a component, "Three"
//   if it then has three components.
// - "InGate" / "OutGate" when the crate comes into Gate and leaves it (also as Gate
//   is removed), "InObject" / "OutObject" for the object as a whole.
// - "Removed" once it removed Gate (after the crate came in).
class ComponentAdder : public nos::Actor {
public:
    void on_begin() override {
        nos::Transform above;
        above.translation = nos::Vec3{0.0f, 1.0f, 0.0f};
        nos::Entity lamp = components.add(self, "Point Light", "Lamp", above);
        if (lamp && components.name_of(lamp) == "Lamp" && components.owner_of(lamp) == self) tags.add(self, "AddedLamp");
        if (components.add(self, "Beacon")) tags.add(self, "AddedBeacon");
        if (!components.add(self, "ComponentAdder")) tags.add(self, "NotAnObjectClass");
        if (components.list(self).size() == 3) tags.add(self, "Three");
    }

    void on_tick(float) override {
        if (removed || !tags.has(self, "InGate")) return;
        removed = components.remove(components.find(self, "Gate"));
        if (removed) tags.add(self, "Removed");
    }

    void on_component_overlap_begin(nos::Entity component, nos::Entity) override {
        tags.add(self, "In" + components.name_of(component));
    }
    void on_component_overlap_end(nos::Entity component, nos::Entity) override {
        tags.add(self, "Out" + components.name_of(component));
    }
    void on_overlap_begin(nos::Entity) override { tags.add(self, "InObject"); }
    void on_overlap_end(nos::Entity) override { tags.add(self, "OutObject"); }

private:
    bool removed = false;
};

// An object that puts its components on one another from code. It has "Arm" (a
// Point Light) and "Bell" (a Sound) on itself, and "Clapper" (a Sound) on Arm in the
// level; "Other" is another object.
// - "BellOnObject" if Bell is on itself, "ClapperOnArm" if Clapper is on Arm;
// - "OnArm" once it put Bell on Arm, half a metre up;
// - "NoLoop" if Arm can't go on Bell, "NotOther" if Bell can't go on Other, "NoPoint" if
//   not at a point Arm hasn't got;
// - "Back" once Bell is let go of, on itself again;
// - "ClapperOnObject" once it removed Arm and Clapper went on itself, "ClapperStays" if
//   Clapper is still one of its components then (Clapper's Beacon goes on too).
class ComponentMover : public nos::Actor {
public:
    static constexpr bool ticks = false;

    void on_begin() override {
        nos::Entity arm = components.find(self, "Arm");
        nos::Entity bell = components.find(self, "Bell");
        if (components.attach_parent(bell) == self) tags.add(self, "BellOnObject");
        if (components.attach_parent(components.find(self, "Clapper")) == arm) tags.add(self, "ClapperOnArm");
        nos::Transform up;
        up.translation = nos::Vec3{0.0f, 0.5f, 0.0f};
        if (components.attach_to(bell, arm, "", up) && components.attach_parent(bell) == arm) tags.add(self, "OnArm");
        if (!components.attach_to(arm, bell)) tags.add(self, "NoLoop");
        if (!components.attach_to(bell, world.find("Other"))) tags.add(self, "NotOther");
        if (!components.attach_to(bell, arm, "Tip")) tags.add(self, "NoPoint");
        components.detach(bell);
        if (components.attach_parent(bell) == self) tags.add(self, "Back");
        nos::Entity clapper = components.find(self, "Clapper");
        if (components.remove(arm) && components.attach_parent(clapper) == self) tags.add(self, "ClapperOnObject");
        if (components.find(self, "Clapper") == clapper && components.list(self).size() == 2) tags.add(self, "ClapperStays");
    }
};

extern "C" const NosClass* const* component_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(ComponentProbe), NOS_CLASS(Beacon), NOS_CLASS(ComponentAdder), NOS_CLASS(ComponentMover)};
    *count = 4;
    return list;
}
