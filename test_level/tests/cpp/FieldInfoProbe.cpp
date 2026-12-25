// A class only for tests/classes.rs, not one of the Apartment's: fields that say
// more about themselves for Details, as Unreal's UPROPERTY meta (ToolTip, Units,
// ClampMin / ClampMax, EditCondition / EditConditionHides, an asset kind: a sound,
// pictures, a sequence).
#include <cstddef>

#include <nos/actor.hpp>

class FieldInfoProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;
    bool lit = false;
    float range = 5.0f;
    int steps = 2;
    std::string hum_sound;
    std::vector<std::string> pictures;
    std::vector<float> delays;
    std::string note;
    std::string cutscene;

    static void fields(nos::Fields<FieldInfoProbe>& f) {
        f.add("lit", &FieldInfoProbe::lit).tooltip("On as play starts.");
        f.add("range", &FieldInfoProbe::range)
            .tooltip("How far it lights.")
            .units(nos::Unit::Metres)
            .clamp_min(0)
            .clamp_max(20)
            .edit_condition("lit");
        f.add("steps", &FieldInfoProbe::steps).edit_condition("!lit").edit_condition_hides();
        f.add("hum_sound", &FieldInfoProbe::hum_sound).asset(nos::AssetKind::Sound);
        f.add("pictures", &FieldInfoProbe::pictures).asset(nos::AssetKind::Texture);
        f.add("delays", &FieldInfoProbe::delays).units(nos::Unit::Seconds).clamp_min(0.1);
        f.add("note", &FieldInfoProbe::note);
        f.add("cutscene", &FieldInfoProbe::cutscene).asset(nos::AssetKind::Sequence);
    }
};

extern "C" const NosClass* const* field_info_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(FieldInfoProbe)};
    *count = 1;
    return list;
}

// NosField as the C++ compiler lays it out: its size, then where each member
// starts, for the test to compare with the engine's #[repr(C)] struct.
extern "C" uint32_t field_info_probe_layout(uint32_t* out) {
    const uint32_t layout[] = {
        sizeof(NosField),
        offsetof(NosField, name),
        offsetof(NosField, kind),
        offsetof(NosField, object_class),
        offsetof(NosField, data_kind),
        offsetof(NosField, tooltip),
        offsetof(NosField, units),
        offsetof(NosField, asset),
        offsetof(NosField, flags),
        offsetof(NosField, clamp_min),
        offsetof(NosField, clamp_max),
        offsetof(NosField, edit_condition),
        offsetof(NosField, display_name),
    };
    const uint32_t count = sizeof(layout) / sizeof(layout[0]);
    for (uint32_t n = 0; n < count; ++n) out[n] = layout[n];
    return count;
}
