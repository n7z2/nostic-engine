// A class only for tests/classes.rs, not one of the Apartment's: when it begins
// it goes through the settings group and tags itself with what worked:
// - "Desktop" if desktop_resolution is the test's monitor (2560 x 1440),
//   "Supported" if supported_resolutions gives its 3 sizes, smallest first;
// - "Chosen" if the getters give what the setters chose, "Saved" if save()
//   wrote the file; then it applies them (1920 x 1080, borderless, 60 fps, no
//   vsync, render scale 0.4, no tone mapping, high bloom, low ambient
//   occlusion, no volumetric fog); "Kept" if the volumes (half, Music at a
//   quarter) and the game's values (mouse_speed 1.5, invert_mouse, language
//   "Deutsch") are given back, and a default for one not kept;
// - "Clamped" if a render scale of 0.05 is kept to 0.1, "Reset" if
//   reset_to_defaults chooses the project's again and full volumes, the values
//   staying.
#include <nos/actor.hpp>

class SettingsProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;

    void on_begin() override {
        if (settings.desktop_resolution() == nos::UVec2(2560, 1440)) tags.add(self, "Desktop");
        auto sizes = settings.supported_resolutions();
        if (sizes.size() == 3 && sizes.front() == nos::UVec2(1280, 720)) tags.add(self, "Supported");

        settings.set_screen_resolution({1920, 1080});
        settings.set_window_mode(nos::WindowMode::Borderless);
        settings.set_frame_rate_limit(60.0f);
        settings.set_vsync_enabled(false);
        settings.set_render_scale(0.4f);
        settings.set_tone_mapping_enabled(false);
        settings.set_bloom_quality(nos::EffectQuality::High);
        settings.set_ambient_occlusion_quality(nos::EffectQuality::Low);
        settings.set_volumetric_fog_quality(nos::EffectQuality::Off);
        if (settings.screen_resolution() == nos::UVec2(1920, 1080) &&
            settings.window_mode() == nos::WindowMode::Borderless && settings.frame_rate_limit() == 60.0f &&
            !settings.vsync_enabled() && settings.render_scale() == 0.4f &&
            !settings.tone_mapping_enabled() && settings.bloom_quality() == nos::EffectQuality::High &&
            settings.ambient_occlusion_quality() == nos::EffectQuality::Low &&
            settings.volumetric_fog_quality() == nos::EffectQuality::Off) {
            tags.add(self, "Chosen");
        }
        settings.set_master_volume(0.5f);
        settings.set_sound_group_volume("Music", 0.25f);
        settings.set_number("mouse_speed", 1.5f);
        settings.set_flag("invert_mouse");
        settings.set_text("language", "Deutsch");
        if (settings.master_volume() == 0.5f && settings.sound_group_volume("Music") == 0.25f &&
            settings.sound_group_volume("Voice") == 1.0f && settings.number("mouse_speed") == 1.5f &&
            settings.flag("invert_mouse") && !settings.flag("none") && settings.text("language") == "Deutsch" &&
            settings.number("none", 2.0f) == 2.0f && settings.text("none", "English") == "English") {
            tags.add(self, "Kept");
        }
        if (settings.save()) tags.add(self, "Saved");
        settings.apply();

        settings.set_render_scale(0.05f);
        if (settings.render_scale() == 0.1f) tags.add(self, "Clamped");
        settings.reset_to_defaults();
        if (settings.window_mode() == nos::WindowMode::Windowed && settings.render_scale() == 1.0f &&
            settings.master_volume() == 1.0f && settings.sound_group_volume("Music") == 1.0f &&
            settings.number("mouse_speed") == 1.5f) {
            tags.add(self, "Reset");
        }
    }
};

extern "C" const NosClass* const* settings_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(SettingsProbe)};
    *count = 1;
    return list;
}
