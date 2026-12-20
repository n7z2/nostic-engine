#pragma once
#include <nos/actor.hpp>

/// A clock that's heard as it goes. Its model says when: two events in the clip its
/// pendulum swings in (the Model tab), so each is on the frame it's seen at, however fast
/// it goes.
class Clock : public nos::Actor {
public:
    static constexpr bool ticks = false;

    /// The event of its model's clip the tick is heard on.
    std::string tick_event = "tick";
    /// Heard from the clock on its tick event.
    std::string tick_sound;
    /// The event the tock is heard on.
    std::string tock_event = "tock";
    /// Heard from the clock on its tock event.
    std::string tock_sound;
    /// How loud; 1 is as recorded.
    float volume = 0.35f;

    static void fields(nos::Fields<Clock>& f) {
        f.add("tick_event", &Clock::tick_event);
        f.add("tick_sound", &Clock::tick_sound).asset(nos::AssetKind::Sound);
        f.add("tock_event", &Clock::tock_event);
        f.add("tock_sound", &Clock::tock_sound).asset(nos::AssetKind::Sound);
        f.add("volume", &Clock::volume).clamp_min(0).clamp_max(1);
    }

    void on_event(const std::string& name, nos::Entity from) override;
};
