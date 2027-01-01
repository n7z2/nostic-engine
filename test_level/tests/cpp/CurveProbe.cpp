// Only for tests/classes.rs, not the Apartment's: reads curves from C++ as it
// begins (curves.value, colour, vector, time_range) and tags itself with what it
// read, a number to two places.
#include <nos/actor.hpp>

#include <cstdio>

class CurveProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;
    /// A number curve.
    std::string curve;

    static void fields(nos::Fields<CurveProbe>& f) { f.add("curve", &CurveProbe::curve).asset(nos::AssetKind::Curve); }

    void on_begin() override {
        if (auto value = curves.value(curve, 0.5f)) tag("Value", *value);
        if (auto range = curves.time_range(curve)) {
            tag("From", range->first);
            tag("To", range->second);
        }
        if (auto colour = curves.colour("Tint", 2.0f)) {
            tag("Red", colour->r);
            tag("Alpha", colour->a);
        }
        if (auto point = curves.vector("Data/Path.curve.ron", 1.0f)) tag("Z", point->z);
        if (!curves.value("Tint", 0.0f) && !curves.colour(curve, 0.0f) && !curves.value("Nowhere", 0.0f)) tags.add(self, "None of another kind");
    }

private:
    void tag(const char* what, float value) {
        char text[64];
        std::snprintf(text, sizeof text, "%s=%.2f", what, value);
        tags.add(self, text);
    }
};

extern "C" const NosClass* const* curve_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(CurveProbe)};
    *count = 1;
    return list;
}
