// A class only for tests/classes.rs, not one of the Apartment's: tags itself "On" and
// the surface type of the floor it stands on (movement.floor), so a test can tell what
// the Apartment's floors are made of.
#include <nos/actor.hpp>

class SurfaceProbe : public nos::Character {
public:
    void on_tick(float) override {
        if (auto floor = movement.floor()) tags.add(self, "On" + floor->surface);
    }
};

extern "C" const NosClass* const* surface_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(SurfaceProbe)};
    *count = 1;
    return list;
}
