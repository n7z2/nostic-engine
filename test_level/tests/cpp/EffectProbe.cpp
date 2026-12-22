// A class only for tests/classes.rs, not one of the Apartment's: a screen
// effect's vector and colour settings from C++, on the Camera it's on. As it
// begins it puts `shader` on its camera and tags itself with what worked:
// "Set" (a colour set), "ReadBack" (read back as set), "Unset" (one not set
// reads 0 while the shader isn't loaded), "NotOn" (refused for a shader not on),
// "Picture" (its picture's bloom set, read back and given back to the level).
#include <nos/actor.hpp>

class EffectProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;
    std::string shader;

    static void fields(nos::Fields<EffectProbe>& f) { f.add("shader", &EffectProbe::shader); }

    void on_begin() override {
        if (!screen.add_effect(self, shader)) {
            return;
        }
        if (screen.set_effect_vector(self, shader, "edge_colour", {0.1f, 0.2f, 0.9f})) tags.add(self, "Set");
        if (screen.effect_vector(self, shader, "edge_colour") == nos::Vec4(0.1f, 0.2f, 0.9f, 0.0f)) tags.add(self, "ReadBack");
        if (screen.effect_vector(self, shader, "centre") == nos::Vec4()) tags.add(self, "Unset");
        if (!screen.set_effect_vector(self, "Shaders/Other.wgsl", "edge_colour", {1.0f, 0.0f})) tags.add(self, "NotOn");
        float level = screen.picture_value(self, nos::PictureSetting::Bloom);
        bool set = screen.set_picture_value(self, nos::PictureSetting::Bloom, 2.5f);
        bool read = screen.picture_value(self, nos::PictureSetting::Bloom) == 2.5f;
        bool reset = screen.reset_picture_value(self, nos::PictureSetting::Bloom);
        if (level != 2.5f && set && read && reset && screen.picture_value(self, nos::PictureSetting::Bloom) == level) {
            tags.add(self, "Picture");
        }
        screen.set_picture_value(self, nos::PictureSetting::Exposure, -1.0f);
        screen.set_picture_value(self, nos::PictureSetting::AmbientOcclusion, 2.0f);
        screen.set_picture_value(self, nos::PictureSetting::OcclusionRadius, 0.75f);
        screen.set_picture_value(self, nos::PictureSetting::VolumetricFog, 0.05f);
        screen.set_picture_value(self, nos::PictureSetting::FogBrightness, 0.5f);
        screen.set_picture_value(self, nos::PictureSetting::FogScattering, -0.25f);
        screen.set_picture_value(self, nos::PictureSetting::FogDistance, 30.0f);
        screen.set_picture_value(self, nos::PictureSetting::FogBakedLight, 2.0f);
    }
};

extern "C" const NosClass* const* effect_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(EffectProbe)};
    *count = 1;
    return list;
}
