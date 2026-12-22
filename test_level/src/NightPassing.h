#pragma once
#include <nos/actor.hpp>

/// Lets the night go by, slowly: moves the time of day on from the Sky's own
/// (its Time of day, set in Properties) until a given hour, where it stays. The
/// light shining in at a window goes round the window as the moon crosses the
/// sky, and gets a little weaker as the moon sinks. Put it on an Empty.
///
/// Its light source is Dynamic or Both (Properties > Light > Mobility): a Baked
/// light's light is baked into the level, so it can't be changed or moved while
/// playing. A Both light's baked light stays in the walls and floor as it was
/// baked: the sky, the moon and things that move follow.
///
/// Written from general engine functions (sky.time_of_day,
/// sky.set_time_of_day, light.set_intensity, transform.set_of): the engine has
/// no clock.
class NightPassing : public nos::Actor {
public:
    /// How many minutes of the night go by in a minute of play: 1 is real time,
    /// 0 lets time stand still.
    float minutes_per_minute = 6.0f;
    /// The hour time stops at, 0 to 24 (4.5 is half past four): before dawn, to
    /// keep it night. The hour it starts at lets none go by; from 0 to 24 is a
    /// whole day.
    float until = 4.5f;
    /// A lamp shining in at the window (a Spot Light, Dynamic or Both). None where the sky's own moon
    /// does, as in the Apartment (Level Settings > Sun intensity): it moves by itself.
    nos::Entity light_source;
    /// What the light goes round: an object in the middle of the window.
    nos::Entity window;
    /// How far round the window the light goes in an hour of the night,
    /// clockwise seen from above, as the moon does (15: once round in a day).
    float turn_per_hour = 15.0f;
    /// How bright the light still is at `until`, as a share of how bright it was.
    float light_at_end = 0.75f;

    static void fields(nos::Fields<NightPassing>& f) {
        f.add("minutes_per_minute", &NightPassing::minutes_per_minute).clamp_min(0);
        f.add("until", &NightPassing::until).clamp_min(0).clamp_max(24);
        f.add("light_source", &NightPassing::light_source);
        f.add("window", &NightPassing::window);
        f.add("turn_per_hour", &NightPassing::turn_per_hour).units(nos::Unit::Degrees);
        f.add("light_at_end", &NightPassing::light_at_end).clamp_min(0);
    }

    void on_begin() override;
    void on_tick(float dt) override;

private:
    /// Turns and dims the light for `passed`.
    void move_light();

    /// The hour it was as play started, how many go by until `until`, and how
    /// many have.
    float start = 0.0f;
    float length = 0.0f;
    float passed = 0.0f;
    /// The light as it was placed.
    std::optional<nos::Transform> placed;
    float brightness = 0.0f;
};
