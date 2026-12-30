#include "Music.h"

#include <cmath>

void Music::on_begin() {
    const std::string* layer_files[] = {&calm_layer, &tense_layer, &chase_layer};
    for (int i = 0; i < 3; ++i) {
        nos::SoundSource layer;
        layer.sound = *layer_files[i];
        layer.looping = true;
        layer.volume = volume;
        layer.group = group;
        layer.attenuation.reset();  // heard the same everywhere
        // Started in the same frame, they go round in step; only calm is heard yet.
        layers[i] = sound.play_with(layer, nos::SoundPlace::everywhere());
    }
    send_volumes(0.0f);
}

bool Music::tagged(const std::string& tag) {
    return !tag.empty() && world.first_with_tag(tag);
}

Music::Layer Music::wanted(float dt) {
    since_chased = tagged(chase_tag) ? 0.0f : since_chased + dt;
    if (since_chased <= chase_hold) return Chase;
    return tagged(tense_tag) ? Tense : Calm;
}

bool Music::on_beat() {
    if (beat <= 0.0f) return true;
    // The first layer that plays keeps the time; they all go round together.
    for (nos::Entity layer : layers) {
        if (!sound.is_playing(layer)) continue;
        long now = static_cast<long>(std::floor(sound.time(layer) / beat));
        bool crossed = last_beat >= 0 && now != last_beat;  // (round the loop too)
        last_beat = now;
        return crossed;
    }
    return true;
}

void Music::on_tick(float dt) {
    bool tense = tagged(tense_tag);
    if (tense && !was_tense && started && !stinger.empty()) {
        nos::SoundSource hit;
        hit.sound = stinger;
        hit.volume = stinger_volume;
        hit.group = stinger_group;
        hit.attenuation.reset();
        stinger_voice = sound.play_with(hit, nos::SoundPlace::everywhere());
        ducked = static_cast<bool>(stinger_voice);
        send_volumes(0.05f);
    }
    was_tense = tense;
    started = true;

    Layer want = wanted(dt);
    bool beat_now = on_beat();
    if (want != heard && beat_now) {
        heard = want;
        send_volumes(heard == Chase ? chase_crossfade : crossfade);
    }
    if (ducked && !sound.is_playing(stinger_voice)) {
        ducked = false;
        send_volumes(duck_fade_out);
    }
}

void Music::send_volumes(float seconds) {
    for (int i = 0; i < 3; ++i) {
        float target = (i == heard ? 1.0f : 0.0f) * (ducked ? stinger_ducks_to : 1.0f);
        // Asked once for each change: asked again each frame it would never get there.
        if (target == sent[i]) continue;
        sound.set_volume(layers[i], target, seconds);
        sent[i] = target;
    }
}
