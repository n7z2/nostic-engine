// A class only for tests/classes.rs, not one of the Apartment's: an object that
// isn't a character asks the level's navigation mesh for a way to `to_x`, `to_z`,
// a place on it and a random place, once it's built, and tags itself with what it
// was told ("Building", "Path", "Round"...), so the test sees nav's queries reach C++.
#include <nos/actor.hpp>

#include <cmath>

class NavProbe : public nos::Actor {
public:
    float to_x = 0.0f;
    float to_z = 0.0f;

    static void fields(nos::Fields<NavProbe>& f) {
        f.add("to_x", &NavProbe::to_x);
        f.add("to_z", &NavProbe::to_z);
    }

    void on_begin() override {
        if (nav.is_building()) tags.add(self, "Building");
    }

    void on_tick(float) override {
        if (asked || nav.is_building()) return;
        asked = true;
        nos::Vec3 at = transform.location();
        std::vector<nos::Vec3> path = nav.find_path(at, {to_x, 0.0f, to_z});
        if (path.size() >= 3) tags.add(self, "Path");
        for (const nos::Vec3& corner : path) {
            if (corner.x > 2.0f) {
                tags.add(self, "Round");
                break;
            }
        }
        std::optional<nos::Vec3> on = nav.project_point({1.0f, 1.0f, 1.0f});
        if (on && std::fabs(on->x - 1.0f) < 0.01f && std::fabs(on->y) < 0.2f) tags.add(self, "Projected");
        if (!nav.project_point({50.0f, 0.0f, 0.0f}, {1.0f, 1.0f, 1.0f})) tags.add(self, "OffMesh");
        std::optional<nos::Vec3> random = nav.random_point(at, 2.0f);
        if (random && std::hypot(random->x - at.x, random->z - at.z) <= 2.001f) tags.add(self, "Random");
    }

private:
    bool asked = false;
};

extern "C" const NosClass* const* nav_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(NavProbe)};
    *count = 1;
    return list;
}
