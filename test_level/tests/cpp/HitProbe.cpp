// A class only for tests/classes.rs, not one of the Apartment's: hits from
// C++. On a ball dropped onto the floor and on the floor, each naming the other
// in `expected`. Each on_hit tags it: "Hit" the first time, "HitAgain" after;
// "Expected" if `other` is `expected`; "Up" or "Down", the way it was pushed;
// "AtGround" if they touched at the floor's height (0); "Hard" if the impulse
// is from `min_impulse` to `max_impulse` newton-seconds; "OnOther" if the hit is
// on `other` with no distance; "OtherSurface" if what was touched of it is of the
// surface type `surface`, "OtherMaterial" if of the physics material `material`.
#include <cmath>
#include <string>

#include <nos/actor.hpp>

class HitProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;

    nos::Entity expected;
    float min_impulse = 0.0f;
    float max_impulse = 0.0f;
    std::string surface;
    std::string material;

    static void fields(nos::Fields<HitProbe>& f) {
        f.add("expected", &HitProbe::expected);
        f.add("min_impulse", &HitProbe::min_impulse);
        f.add("max_impulse", &HitProbe::max_impulse);
        f.add("surface", &HitProbe::surface);
        f.add("material", &HitProbe::material);
    }

    void on_hit(nos::Entity other, const nos::Hit& hit, float impulse) override {
        tags.add(self, hits++ == 0 ? "Hit" : "HitAgain");
        if (other == expected) tags.add(self, "Expected");
        if (hit.normal.y > 0.99f) tags.add(self, "Up");
        if (hit.normal.y < -0.99f) tags.add(self, "Down");
        if (std::fabs(hit.point.y) < 0.05f) tags.add(self, "AtGround");
        if (impulse >= min_impulse && impulse <= max_impulse) tags.add(self, "Hard");
        if (hit.object == other && hit.distance == 0.0f) tags.add(self, "OnOther");
        if (hit.surface == surface) tags.add(self, "OtherSurface");
        if (hit.physics_material == material) tags.add(self, "OtherMaterial");
    }

private:
    int hits = 0;
};

extern "C" const NosClass* const* hit_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(HitProbe)};
    *count = 1;
    return list;
}
