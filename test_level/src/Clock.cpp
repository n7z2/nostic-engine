#include "Clock.h"

void Clock::on_event(const std::string& name, nos::Entity from) {
    if (from != self) return;  // its own clip's, not what another object sends
    const std::string& heard = name == tick_event ? tick_sound : name == tock_event ? tock_sound : std::string();
    if (heard.empty()) return;
    nos::SoundSource source = nos::SoundSource::once(heard);
    source.volume = volume;
    sound.play_with(source, nos::SoundPlace::on(self));
}
