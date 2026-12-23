// A class only for tests/clips.rs, not one of the Apartment's: it plays the animation
// states of its `states` file on its own model, and tags itself with what the
// animation functions say:
// - as it begins: "NoFile" (a file that isn't there is refused), "Set", "File" (the
//   file it plays), "In Idle", "Values" (a number and a flag set and read back) and
//   "Unknown 0" (a value the file hasn't got);
// - 10 frames on: "Then Moving" (Speed was set above the file's 0.1), "Timed" (in it
//   for a while); then turns Hurt on, and 2 frames on: "Hurt Flinch";
// - takes them off, and a frame on: "Off" (no file, no state).
// Its `states` field picks an Animation States file in Properties.
#include <nos/actor.hpp>

#include <string>

class StatesProbe : public nos::Actor {
public:
    /// The Animation States file to play.
    std::string states;

    static void fields(nos::Fields<StatesProbe>& f) {
        f.add("states", &StatesProbe::states).asset(nos::AssetKind::AnimationStates);
    }

    void on_begin() override {
        if (!animation.set_states(self, "Nowhere.states.ron")) tags.add(self, "NoFile");
        if (animation.set_states(self, states)) tags.add(self, "Set");
        if (animation.states(self) == states) tags.add(self, "File");
        tags.add(self, "In " + animation.state(self));
        animation.set_number(self, "Speed", 2.0f);
        animation.set_flag(self, "Hurt", false);
        if (animation.number(self, "Speed") == 2.0f && !animation.flag(self, "Hurt")) tags.add(self, "Values");
        tags.add(self, "Unknown " + std::to_string(static_cast<int>(animation.number(self, "Nothing"))));
    }

    void on_tick(float) override {
        ++frames;
        if (frames == 10) {
            tags.add(self, "Then " + animation.state(self));
            if (animation.time_in_state(self) > 0.1f) tags.add(self, "Timed");
            animation.set_flag(self, "Hurt");
        } else if (frames == 12) {
            tags.add(self, "Hurt " + animation.state(self));
            animation.set_states(self, "");
        } else if (frames == 13 && animation.state(self).empty() && animation.states(self).empty()) {
            tags.add(self, "Off");
        }
    }

private:
    int frames = 0;
};

extern "C" const NosClass* const* states_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(StatesProbe)};
    *count = 1;
    return list;
}
