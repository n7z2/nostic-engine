// A class only for tests/classes.rs, not one of the Apartment's: perception from
// C++, until the Stalker uses it. Placed with Sight (View Angle 45 in its Properties >
// Perception), it tags itself with what read back right: "Begun" if as it begins its
// sight is on as placed, set_sight brings an angle in, and hearing set and turned on
// from code is its hearing's; "Lit" if light.brightness_at under `lamp` (by name) is
// more than far from it; "Saw" as it's told it sees a pawn (stimulus_of and perceived
// agree); "Lost" as it's told it lost it, then makes a noise tagged "knock" for it
// where it was last seen (hearing.emit_by); "Heard" as it hears that (stimulus_of
// keeping the tag).
#include <nos/actor.hpp>

class PerceptionProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;
    std::string lamp;

    static void fields(nos::Fields<PerceptionProbe>& f) { f.add("lamp", &PerceptionProbe::lamp); }

    void on_begin() override {
        nos::SightSense placed = perception.sight();
        bool ok = perception.is_sense_enabled(nos::Sense::Sight) && !perception.is_sense_enabled(nos::Sense::Hearing) &&
                  placed.angle == 45.0f && placed.distance == 15.0f;
        nos::SightSense odd = placed;
        odd.angle = 400.0f;
        ok = ok && perception.set_sight(odd) && perception.sight().angle == 180.0f && perception.set_sight(placed);
        ok = ok && perception.set_hearing(nos::HearingSense{8.0f, 0.5f, 2.0f}) &&
             perception.set_sense_enabled(nos::Sense::Hearing, true) && hearing.range(self) == 8.0f &&
             hearing.through_walls(self) == 0.5f && perception.hearing().remember_for == 2.0f;
        if (ok) tags.add(self, "Begun");
        auto bulb = transform.location_of(world.find(lamp));
        if (bulb && light.brightness_at(*bulb - nos::Vec3{0.0f, 1.0f, 0.0f}) > light.brightness_at(nos::Vec3{100.0f, 1.0f, 100.0f})) {
            tags.add(self, "Lit");
        }
    }

    void on_perception_changed(const nos::Stimulus& told) override {
        auto known = perception.stimulus_of(told.what, told.sense);
        if (!known || known->sensed != told.sensed || known->what != told.what) return;
        if (told.sense == nos::Sense::Sight) {
            std::vector<nos::Entity> seen = perception.perceived(nos::Sense::Sight);
            if (told.sensed && seen.size() == 1 && seen[0] == told.what && told.strength == 1.0f) tags.add(self, "Saw");
            if (!told.sensed && seen.empty()) {
                tags.add(self, "Lost");
                hearing.emit_by(told.what, told.at, 1.0f, 0.0f, "knock");
            }
        } else if (told.sensed && told.tag == "knock" && known->tag == "knock" && told.strength == 1.0f) {
            tags.add(self, "Heard");
        }
    }
};

extern "C" const NosClass* const* perception_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(PerceptionProbe)};
    *count = 1;
    return list;
}
